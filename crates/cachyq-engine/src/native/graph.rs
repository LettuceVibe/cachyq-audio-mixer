//! The mixing graph and its clock (chapter 70 §2.4).
//!
//! Two halves. [`Engine`] is the control thread's side: it implements the
//! `AudioLink` seam, keeps the driver's endpoints and the open hardware
//! streams, and turns each change of the mixer into a *plan*, a complete
//! description of one block's work. The audio thread is the other half: it
//! wakes at each block's due time on the performance counter, swaps in the
//! newest plan, and runs it.
//!
//! The audio thread takes no lock, allocates and frees nothing, and calls
//! the system only to wait for its timer. Everything it needs is built on
//! the control thread and reaches it through a ring; everything it stops
//! using goes back through another ring and is freed on the control thread.
//! State that must outlive a plan (a strip's current gain, its processing
//! stages, a stream's resampler) sits behind reference counts that the
//! control thread always lets go of last.
//!
//! A processing stage is told on the audio thread when that thread is done
//! with it ([`Stage::retire`]): when it is swapped out of its slot, when
//! its strip or bus is missing from a new plan, and when the thread ends.
//! Only a thread that dies in a panic leaves its stages untold.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cachyq_protocol::{BusId, BusState, Levels, StripKind, StripState, Target};
use cachyq_vad_contract::{
    boundary_qpc, capture_write_start, render_read_start, stream_position, EndpointControl, EndpointKind,
    EndpointLayout, SampleFormat, FRAME_BYTES, PERIOD_FRAMES, SAMPLE_RATE,
};

use crate::meter::{to_dbfs, FLOOR_DB};
use crate::names::{bus_nodes, strip_nodes};
use crate::params::volume_gain;

use super::device::{self, StreamOpener, StreamShared};
use super::priority;
use super::resample::{CaptureFeed, FeedCounters, RenderFeed};
use super::rt::{self, Consumer, Producer, RtCell};
use super::seams::{AudioChange, AudioLink, BlockClock, Mapping};

/// Frames per block: one period.
pub const BLOCK: usize = PERIOD_FRAMES as usize;

/// Changes that may wait for the audio thread.
const CHANGE_QUEUE: usize = 1024;
/// Retired objects that may wait for the control thread.
const RETIRED_QUEUE: usize = 1024;
/// Meter records that may wait for the control thread: with forty strips
/// and buses, two seconds of blocks. When it is full the newest records are
/// lost, which only happens while nobody reads the meters.
const METER_QUEUE: usize = 8192;
/// How long the control thread waits for a hardware stream to open.
const OPEN_PATIENCE: Duration = Duration::from_secs(2);
/// The least time between two log lines about the same thing, and between
/// two tries to reopen a stream.
const QUIET: Duration = Duration::from_secs(1);

// ---------------------------------------------------------------------------
// Processing stages
// ---------------------------------------------------------------------------

/// One processing stage of a strip or bus: it changes a block in place.
/// Built and made ready on the control thread, run on the audio thread,
/// which must find it free of locks, allocation and system calls.
pub trait Stage: Send {
    fn process(&mut self, left: &mut [f32], right: &mut [f32]);

    /// The audio thread has stopped running this stage and is about to
    /// hand it back: a stage it swaps out of its slot, the stages of a
    /// strip or bus that left the mixer, and every stage when the thread
    /// ends. Called on the audio thread, under `process`'s rules. It may
    /// come more than once, and for a stage that never ran a block; a
    /// stage that is run again after it starts afresh.
    fn retire(&mut self) {}
}

/// Where a stage sits. A strip runs gate, compressor and equaliser in that
/// order after its volume; a bus runs its limiter after its volume
/// (chapter 40 §1.1). An empty slot passes audio through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageSlot {
    Gate,
    Compressor,
    Equaliser,
    Limiter,
}

const STAGES: usize = 3;

impl StageSlot {
    /// The slot's place in the channel's run order, if `target` has it.
    fn index(self, target: Target) -> Option<usize> {
        match (target, self) {
            (Target::Strip(_), StageSlot::Gate) => Some(0),
            (Target::Strip(_), StageSlot::Compressor) => Some(1),
            (Target::Strip(_), StageSlot::Equaliser) => Some(2),
            (Target::Bus(_), StageSlot::Limiter) => Some(0),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// What the two threads share
// ---------------------------------------------------------------------------

/// Counters and switches of the audio thread.
#[derive(Debug, Default)]
struct Stats {
    /// Blocks run.
    blocks: AtomicU64,
    /// Wake-ups more than one period late.
    late: AtomicU64,
    /// Blocks never run because the thread was too late for them.
    skipped: AtomicU64,
    /// 1 while a block is being run. The control thread waits for 0 after
    /// it has revoked an endpoint, so it knows the memory is let go of.
    in_block: AtomicU32,
    /// The thread has ended (or never started).
    ended: AtomicBool,
    stop: AtomicBool,
    /// Test only: counter ticks to stand still for at the next wake-up.
    stall: AtomicI64,
}

/// A view of the audio thread for tests and diagnostics.
#[derive(Debug, Clone)]
pub struct Probe(Arc<Stats>);

impl Probe {
    pub fn blocks(&self) -> u64 {
        self.0.blocks.load(Ordering::Acquire)
    }

    pub fn late_blocks(&self) -> u64 {
        self.0.late.load(Ordering::Acquire)
    }

    pub fn skipped_blocks(&self) -> u64 {
        self.0.skipped.load(Ordering::Acquire)
    }

    /// **Test only** (chapter 90 WIN-07): at its next wake-up the audio
    /// thread stands still for `ticks` of the performance counter before it
    /// looks at the time.
    pub fn stall(&self, ticks: i64) {
        self.0.stall.store(ticks, Ordering::Release);
    }
}

/// One strip's or bus's state that outlives a plan.
struct Channel {
    /// The channel's number in meter records.
    cell: u32,
    rt: RtCell<ChannelRt>,
}

struct ChannelRt {
    /// The gain the last block ended on; the next ramps from it.
    gain: f32,
    stages: [Option<Box<dyn Stage>>; STAGES],
    meter: MeterRecord,
    /// Set only while the audio thread changes plans: the channel is in
    /// the new plan too.
    stays: bool,
}

impl ChannelRt {
    /// Tells every stage that the audio thread has run it for the last time.
    fn retire_stages(&mut self) {
        for stage in self.stages.iter_mut().flatten() {
            stage.retire();
        }
    }
}

/// What one channel measured over some blocks (chapter 40 §9.1).
#[derive(Debug, Clone, Copy, Default)]
struct MeterRecord {
    cell: u32,
    count: u32,
    peak: [f32; 2],
    sum: [f64; 2],
}

impl MeterRecord {
    fn add(&mut self, left: &[f32], right: &[f32]) {
        for (c, samples) in [left, right].into_iter().enumerate() {
            let (mut peak, mut sum) = (self.peak[c], 0.0f64);
            for &s in samples {
                peak = peak.max(s.abs());
                sum += f64::from(s) * f64::from(s);
            }
            self.peak[c] = peak;
            self.sum[c] += sum;
        }
        self.count += left.len() as u32;
    }

    fn merge(&mut self, other: &MeterRecord) {
        for c in 0..2 {
            self.peak[c] = self.peak[c].max(other.peak[c]);
            self.sum[c] += other.sum[c];
        }
        self.count += other.count;
    }

    /// Peak and RMS per channel in dBFS (chapter 40 §9.2).
    fn levels(&self) -> Levels {
        let rms = |c: usize| {
            if self.count == 0 {
                FLOOR_DB
            } else {
                to_dbfs((self.sum[c] / f64::from(self.count)).sqrt())
            }
        };
        [to_dbfs(f64::from(self.peak[0])), to_dbfs(f64::from(self.peak[1])), rms(0), rms(1)]
    }
}

// ---------------------------------------------------------------------------
// A driver endpoint's memory (chapter 70 §1.6; contract version 1)
// ---------------------------------------------------------------------------

/// The shortest cyclic buffer the engine works on: the period it reads or
/// writes, the one Windows is in, and one of slack on either side.
const LEAST_BUFFER_FRAMES: u32 = 4 * PERIOD_FRAMES;

/// One endpoint's block as the audio thread sees it: a control page and a
/// cyclic buffer that the Windows audio engine fills (render) or empties
/// (capture) by itself. Nothing is handed over per period. A running
/// stream's position is the performance counter since it started, so the
/// engine knows from a block's own boundary which frames are its to read
/// or write.
struct EndpointPort {
    kind: EndpointKind,
    mapping: Mapping,
    format: SampleFormat,
    /// The mapping holds the contract's whole block; else never touched.
    usable: bool,
    /// Set by the control thread before the endpoint's removal: from the
    /// next block on the audio thread leaves the memory alone.
    revoked: AtomicBool,
    /// Streams whose buffer the engine cannot use (a length the block has
    /// no room for, or too short to work on).
    odd_streams: AtomicU64,
    rt: RtCell<PortRt>,
}

#[derive(Default)]
struct PortRt {
    /// The last run of a stream that was counted as unusable.
    odd_generation: Option<u32>,
}

/// A running stream: when it started and how long its buffer is.
#[derive(Clone, Copy)]
struct Running {
    run_qpc: i64,
    buffer_frames: u32,
}

impl EndpointPort {
    fn new(kind: EndpointKind, mapping: Mapping, format: SampleFormat) -> EndpointPort {
        EndpointPort {
            kind,
            mapping,
            format,
            usable: mapping.len >= EndpointLayout::LEN,
            revoked: AtomicBool::new(false),
            odd_streams: AtomicU64::new(0),
            rt: RtCell::new(PortRt::default()),
        }
    }

    /// The control page, unless the endpoint must not be touched.
    fn control(&self) -> Option<&EndpointControl> {
        if !self.usable || self.revoked.load(Ordering::SeqCst) {
            return None;
        }
        // SAFETY: `usable` says the mapping covers the block; it stays
        // mapped until after `revoked` is set and the block under way has
        // ended; the control page is all atomics.
        Some(unsafe { &*(self.mapping.base.as_ptr() as *const EndpointControl) })
    }

    /// The stream running on the endpoint, if one runs and the engine can
    /// use its buffer. The driver adds one to the generation and writes the
    /// start time and the buffer's length before it turns `running` on, so
    /// the two belong to one run when the generation reads the same before
    /// and after them. Audio thread only.
    fn running(&self, c: &EndpointControl) -> Option<Running> {
        // Twice at most: a stream that starts under the first look is
        // whole at the second, or it waits for the next block.
        for _ in 0..2 {
            let generation = c.run_generation.load(Ordering::Acquire);
            if c.running.load(Ordering::Acquire) == 0 {
                return None;
            }
            let run_qpc = c.stream_run_qpc.load(Ordering::Acquire);
            let buffer_frames = c.buffer_frames.load(Ordering::Acquire);
            if c.run_generation.load(Ordering::Acquire) != generation {
                continue;
            }
            let room = (self.mapping.len - EndpointLayout::BUFFER) / FRAME_BYTES as usize;
            if buffer_frames < LEAST_BUFFER_FRAMES || buffer_frames as usize > room {
                // SAFETY: called on the audio thread, one port at a time.
                let rt = unsafe { self.rt.get() };
                if rt.odd_generation != Some(generation) {
                    rt.odd_generation = Some(generation);
                    self.odd_streams.fetch_add(1, Ordering::Relaxed);
                }
                return None;
            }
            return Some(Running { run_qpc, buffer_frames });
        }
        None
    }

    /// Where one period that starts at stream frame `first` lies in the
    /// block: the offset of its first frame, and how many of its frames
    /// come before the buffer's end. The rest start at the buffer's start.
    fn span(first: u64, buffer_frames: u32) -> (usize, usize) {
        let at = (first % u64::from(buffer_frames)) as usize;
        (EndpointLayout::frame(first, buffer_frames), BLOCK.min(buffer_frames as usize - at))
    }

    /// A render endpoint's audio for block `n`, whose boundary is at
    /// counter value `boundary`: the period a program played just before
    /// it, or silence. Everything behind a stream's position is complete,
    /// as on hardware, and stays in the buffer for some periods more, so a
    /// block that runs `late` periods after its own still finds its frames.
    fn read(&self, boundary: i64, hz: i64, late: u64, scratch: &mut [f32], left: &mut [f32], right: &mut [f32]) {
        left.fill(0.0);
        right.fill(0.0);
        let Some(c) = self.control() else { return };
        let Some(run) = self.running(c) else { return };
        // Windows writes ahead of the position and so comes round to the
        // block's frames again: a period for where the position is now, one
        // that it may be ahead, and one of slack.
        if (late + 4) * u64::from(PERIOD_FRAMES) > u64::from(run.buffer_frames) {
            return;
        }
        let position = stream_position(boundary - run.run_qpc, hz);
        let Some(first) = render_read_start(position) else { return };
        let (offset, head) = Self::span(first, run.buffer_frames);
        // SAFETY: `running` checked that the mapping holds the whole
        // buffer; `span` keeps both pieces inside it. The other side may be
        // writing; any bit pattern is a valid sample.
        unsafe {
            let base = self.mapping.base.as_ptr();
            let dst = scratch.as_mut_ptr() as *mut u8;
            std::ptr::copy_nonoverlapping(base.add(offset), dst, head * 8);
            std::ptr::copy_nonoverlapping(base.add(EndpointLayout::BUFFER), dst.add(head * 8), (BLOCK - head) * 8);
        }
        for (i, pair) in scratch[..BLOCK * 2].chunks_exact(2).enumerate() {
            match self.format {
                SampleFormat::Float32 => {
                    left[i] = pair[0];
                    right[i] = pair[1];
                }
                SampleFormat::Int32 => {
                    left[i] = (f64::from(pair[0].to_bits() as i32) / 2_147_483_648.0) as f32;
                    right[i] = (f64::from(pair[1].to_bits() as i32) / 2_147_483_648.0) as f32;
                }
            }
        }
    }

    /// A capture endpoint's audio from block `n`: what programs will
    /// record. Windows may read everything behind the position, so the
    /// block writes ahead of it (`capture_write_start`). Nothing is written
    /// while no stream runs: a stream starts on a buffer of silence.
    fn write(&self, boundary: i64, hz: i64, late: u64, scratch: &mut [f32], left: &[f32], right: &[f32]) {
        let Some(c) = self.control() else { return };
        let Some(run) = self.running(c) else { return };
        // The position has reached a late block's frames already, and the
        // driver has made them silence.
        if late > 0 {
            return;
        }
        let first = capture_write_start(stream_position(boundary - run.run_qpc, hz));
        let int = |v: f32| {
            let scaled = (f64::from(v) * 2_147_483_648.0).clamp(-2_147_483_648.0, 2_147_483_647.0);
            f32::from_bits(if v.is_nan() { 0 } else { scaled as i32 as u32 })
        };
        for (i, pair) in scratch[..BLOCK * 2].chunks_exact_mut(2).enumerate() {
            match self.format {
                SampleFormat::Float32 => {
                    pair[0] = left[i];
                    pair[1] = right[i];
                }
                SampleFormat::Int32 => {
                    pair[0] = int(left[i]);
                    pair[1] = int(right[i]);
                }
            }
        }
        let (offset, head) = Self::span(first, run.buffer_frames);
        // SAFETY: as in `read`.
        unsafe {
            let base = self.mapping.base.as_ptr();
            let src = scratch.as_ptr() as *const u8;
            std::ptr::copy_nonoverlapping(src, base.add(offset), head * 8);
            std::ptr::copy_nonoverlapping(src.add(head * 8), base.add(EndpointLayout::BUFFER), (BLOCK - head) * 8);
        }
    }

    /// Tells the driver how far the engine has come (chapter 70 §1.6).
    fn publish(&self, frames: u64, now: i64) {
        if let Some(c) = self.control() {
            c.engine_updated_qpc.store(now, Ordering::Release);
            c.engine_frames.store(frames, Ordering::Release);
        }
    }
}

// ---------------------------------------------------------------------------
// Hardware streams
// ---------------------------------------------------------------------------

struct CapturePort {
    device: String,
    feed: RtCell<CaptureFeed>,
    shared: Arc<StreamShared>,
    counters: Arc<FeedCounters>,
}

struct RenderPort {
    device: String,
    feed: RtCell<RenderFeed>,
    shared: Arc<StreamShared>,
    counters: Arc<FeedCounters>,
}

impl Drop for CapturePort {
    fn drop(&mut self) {
        self.shared.close();
    }
}

impl Drop for RenderPort {
    fn drop(&mut self) {
        self.shared.close();
    }
}

// ---------------------------------------------------------------------------
// The plan: one block's work
// ---------------------------------------------------------------------------

enum Source {
    Silence,
    Endpoint(Arc<EndpointPort>),
    Capture(Arc<CapturePort>),
}

enum Sink {
    Nowhere,
    Endpoint(Arc<EndpointPort>),
    Render(Arc<RenderPort>),
}

struct StripPlan {
    channel: Arc<Channel>,
    source: Source,
    /// Volume, or 0 when the strip is muted in effect.
    gain: f32,
    /// The buses it is routed to, as indexes into the plan's buses.
    sends: Vec<usize>,
    left: Vec<f32>,
    right: Vec<f32>,
}

struct BusPlan {
    channel: Arc<Channel>,
    sink: Sink,
    gain: f32,
    left: Vec<f32>,
    right: Vec<f32>,
}

#[derive(Default)]
struct Plan {
    strips: Vec<StripPlan>,
    buses: Vec<BusPlan>,
    /// Every live endpoint, routed or not: each is told the engine's
    /// progress, or the driver would take the engine for stalled.
    endpoints: Vec<Arc<EndpointPort>>,
}

impl Plan {
    fn channels(&self) -> impl Iterator<Item = &Arc<Channel>> {
        self.strips.iter().map(|s| &s.channel).chain(self.buses.iter().map(|b| &b.channel))
    }

    /// Retires the stages of every channel. Audio thread only.
    fn retire_all(&self) {
        for channel in self.channels() {
            // SAFETY: the audio thread; one reference per channel at a time.
            unsafe { channel.rt.get() }.retire_stages();
        }
    }

    /// Retires the stages of the channels that are not in `next`. The
    /// control thread makes a channel once per strip or bus and puts it in
    /// every plan until that strip or bus goes, so a channel missing from
    /// a newer plan is never run again. Audio thread only.
    fn retire_leavers(&self, next: &Plan) {
        // SAFETY (all three): the audio thread; one reference per channel
        // at a time.
        for channel in next.channels() {
            unsafe { channel.rt.get() }.stays = true;
        }
        for channel in self.channels() {
            let rt = unsafe { channel.rt.get() };
            if !rt.stays {
                rt.retire_stages();
            }
        }
        for channel in next.channels() {
            unsafe { channel.rt.get() }.stays = false;
        }
    }
}

enum Change {
    Plan(Box<Plan>),
    Stage { channel: Arc<Channel>, slot: usize, stage: Option<Box<dyn Stage>> },
}

/// What the audio thread hands back for the control thread to free.
enum Retired {
    Plan(#[allow(dead_code)] Box<Plan>),
    Stage(#[allow(dead_code)] Arc<Channel>, #[allow(dead_code)] Option<Box<dyn Stage>>),
}

// ---------------------------------------------------------------------------
// The audio thread
// ---------------------------------------------------------------------------

struct AudioThread {
    clock: Box<dyn BlockClock>,
    frequency: i64,
    epoch: i64,
    changes: Consumer<Change>,
    retired: Producer<Retired>,
    meters: Producer<MeterRecord>,
    stats: Arc<Stats>,
    plan: Box<Plan>,
    /// The next block to run.
    next: u64,
    scratch: Vec<f32>,
}

/// Clears the in-block mark and says the thread is gone, also when a block
/// panics: the control thread must never wait on a dead thread.
struct Leaving(Arc<Stats>);

impl Drop for Leaving {
    fn drop(&mut self) {
        rt::mark_realtime(false);
        self.0.ended.store(true, Ordering::SeqCst);
        self.0.in_block.store(0, Ordering::SeqCst);
    }
}

impl AudioThread {
    /// The counter value at which block `n` is due: the epoch plus `n`
    /// periods exactly, so no rounding ever adds up. The driver reckons
    /// boundaries with the same arithmetic.
    fn due(&self, n: u64) -> i64 {
        boundary_qpc(self.epoch, self.frequency, n)
    }

    /// The period `now` lies in.
    fn period_at(&self, now: i64) -> u64 {
        let since = i128::from(now - self.epoch).max(0);
        (since * i128::from(SAMPLE_RATE) / (i128::from(self.frequency) * i128::from(PERIOD_FRAMES))) as u64
    }

    /// Runs blocks until told to stop. What the thread still holds of the
    /// mixer then, its last plan, goes back to whoever joins it: the plan
    /// may be the last holder of a channel, whose stages must not be freed
    /// on this thread.
    fn run(mut self) -> Box<Plan> {
        let _leaving = Leaving(self.stats.clone());
        let _priority = priority::join_pro_audio(self.clock.sleeps());
        rt::flush_denormals();
        rt::mark_realtime(true);
        let stats = self.stats.clone();
        loop {
            self.clock.wait_until(self.due(self.next), &stats.stop);
            let stall = stats.stall.swap(0, Ordering::AcqRel);
            if stall > 0 {
                let until = self.clock.now().saturating_add(stall);
                self.clock.wait_until(until, &stats.stop);
            }
            if stats.stop.load(Ordering::Acquire) {
                break;
            }
            let current = self.period_at(self.clock.now());
            if current > self.next {
                // More than a period late. Two blocks back to back, the
                // newest ones; the rest are never run.
                stats.late.fetch_add(1, Ordering::Relaxed);
                stats.skipped.fetch_add(current - 1 - self.next, Ordering::Relaxed);
                self.block(current - 1, 1);
                self.block(current, 0);
                self.next = current + 1;
            } else {
                self.block(self.next, 0);
                self.next += 1;
            }
        }
        // No stage runs again. Changes still waiting in the ring carry
        // only stages that never ran.
        self.plan.retire_all();
        rt::mark_realtime(false);
        self.plan
    }

    fn take_changes(&mut self) {
        // Every change retires at most one thing; take one only when there
        // is room to hand that back.
        while self.retired.free() > 0 {
            let Some(change) = self.changes.pop() else { break };
            let old = match change {
                Change::Plan(new) => {
                    let old = std::mem::replace(&mut self.plan, new);
                    old.retire_leavers(&self.plan);
                    Retired::Plan(old)
                }
                Change::Stage { channel, slot, stage } => {
                    // SAFETY: the audio thread, with no other reference to
                    // this channel alive.
                    let mut old = std::mem::replace(&mut unsafe { channel.rt.get() }.stages[slot], stage);
                    if let Some(old) = old.as_mut() {
                        old.retire();
                    }
                    Retired::Stage(channel, old)
                }
            };
            if let Err(lost) = self.retired.push(old) {
                // Cannot happen (room was checked); never free here.
                std::mem::forget(lost);
            }
        }
    }

    /// Runs block `n`, `late` periods after its own.
    fn block(&mut self, n: u64, late: u64) {
        self.stats.in_block.store(1, Ordering::SeqCst);
        self.take_changes();
        let now = self.clock.now();
        let hz = self.frequency;
        let boundary = self.due(n);
        let Plan { strips, buses, endpoints } = &mut *self.plan;
        let scratch = &mut self.scratch[..];

        for bus in buses.iter_mut() {
            bus.left.fill(0.0);
            bus.right.fill(0.0);
        }
        for strip in strips.iter_mut() {
            let StripPlan { channel, source, gain, sends, left, right } = strip;
            match source {
                Source::Silence => {
                    left.fill(0.0);
                    right.fill(0.0);
                }
                Source::Endpoint(port) => port.read(boundary, hz, late, scratch, left, right),
                // SAFETY: the audio thread; a stream belongs to one strip.
                Source::Capture(port) => unsafe { port.feed.get() }.read(now, hz, left, right),
            }
            // SAFETY: the audio thread; one reference per channel at a time.
            let rt = unsafe { channel.rt.get() };
            fade(&mut rt.gain, *gain, left, right);
            for stage in rt.stages.iter_mut().flatten() {
                stage.process(left, right);
            }
            rt.meter.add(left, right);
            for &to in sends.iter() {
                if let Some(bus) = buses.get_mut(to) {
                    for (sum, s) in bus.left.iter_mut().zip(left.iter()) {
                        *sum += *s;
                    }
                    for (sum, s) in bus.right.iter_mut().zip(right.iter()) {
                        *sum += *s;
                    }
                }
            }
        }
        for bus in buses.iter_mut() {
            let BusPlan { channel, sink, gain, left, right } = bus;
            // SAFETY: as for strips.
            let rt = unsafe { channel.rt.get() };
            fade(&mut rt.gain, *gain, left, right);
            for stage in rt.stages.iter_mut().flatten() {
                stage.process(left, right);
            }
            rt.meter.add(left, right);
            match sink {
                Sink::Nowhere => {}
                Sink::Endpoint(port) => port.write(boundary, hz, late, scratch, left, right),
                // SAFETY: the audio thread; a stream belongs to one bus.
                Sink::Render(port) => unsafe { port.feed.get() }.write(now, hz, left, right),
            }
        }

        // Meters: one record per channel, if the control thread has room.
        let channels = strips.iter().map(|s| &s.channel).chain(buses.iter().map(|b| &b.channel));
        for channel in channels {
            // SAFETY: as above.
            let rt = unsafe { channel.rt.get() };
            let _ = self.meters.push(rt.meter);
            rt.meter = MeterRecord { cell: channel.cell, ..MeterRecord::default() };
        }

        let frames = (n + 1) * u64::from(PERIOD_FRAMES);
        let done = self.clock.now();
        for port in endpoints.iter() {
            port.publish(frames, done);
        }
        self.stats.blocks.fetch_add(1, Ordering::Release);
        self.stats.in_block.store(0, Ordering::SeqCst);
    }
}

/// Applies a gain to a block, moving from the gain the last block ended on
/// to `to` across the block, so a fader or mute change never clicks.
fn fade(from: &mut f32, to: f32, left: &mut [f32], right: &mut [f32]) {
    if *from == to {
        if to == 0.0 {
            left.fill(0.0);
            right.fill(0.0);
        } else if to != 1.0 {
            left.iter_mut().chain(right.iter_mut()).for_each(|s| *s *= to);
        }
        return;
    }
    let last = left.len().saturating_sub(1);
    let step = (to - *from) / left.len().max(1) as f32;
    for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
        // The last sample is on the new gain exactly, whatever rounding did.
        let gain = if i == last { to } else { *from + step * (i + 1) as f32 };
        *l *= gain;
        *r *= gain;
    }
    *from = to;
}

// ---------------------------------------------------------------------------
// The control thread's side
// ---------------------------------------------------------------------------

/// Something counted elsewhere and logged here, at most once a second.
#[derive(Default)]
struct Watched {
    seen: u64,
    logged: Option<Instant>,
}

impl Watched {
    /// How much the count grew, if it did and a line is due.
    fn grown(&mut self, now_count: u64) -> Option<u64> {
        if now_count == self.seen || self.logged.is_some_and(|t| t.elapsed() < QUIET) {
            return None;
        }
        let by = now_count.wrapping_sub(self.seen);
        self.seen = now_count;
        self.logged = Some(Instant::now());
        Some(by)
    }
}

struct LiveEndpoint {
    port: Arc<EndpointPort>,
    free_runs: Watched,
    missed: Watched,
    opened: Watched,
    odd: Watched,
}

/// An open (or wanted) hardware stream of one strip or A bus.
struct Hardware<P> {
    device: String,
    port: Option<Arc<P>>,
    tried: Instant,
    underruns: Watched,
    resyncs: Watched,
    device_side: Watched,
}

impl<P> Hardware<P> {
    fn wanted(device: &str) -> Self {
        Hardware {
            device: device.to_owned(),
            port: None,
            tried: Instant::now(),
            underruns: Watched::default(),
            resyncs: Watched::default(),
            device_side: Watched::default(),
        }
    }
}

/// The audio side of the engine, as the control thread holds it.
pub struct Engine {
    clock: Box<dyn BlockClock>,
    opener: Option<Arc<dyn StreamOpener>>,
    stats: Arc<Stats>,
    changes: Producer<Change>,
    /// Changes that did not fit into the ring yet.
    backlog: VecDeque<Change>,
    retired: Consumer<Retired>,
    meter_records: Consumer<MeterRecord>,
    /// Handed to the audio thread when it starts.
    thread_ends: Option<(Consumer<Change>, Producer<Retired>, Producer<MeterRecord>)>,
    thread: Option<JoinHandle<Box<Plan>>>,
    format: SampleFormat,
    endpoints: BTreeMap<String, LiveEndpoint>,
    strips: Vec<StripState>,
    buses: Vec<BusState>,
    strip_channels: BTreeMap<u32, Arc<Channel>>,
    bus_channels: BTreeMap<BusId, Arc<Channel>>,
    captures: BTreeMap<u32, Hardware<CapturePort>>,
    renders: BTreeMap<BusId, Hardware<RenderPort>>,
    next_cell: u32,
    /// Meter records gathered per channel since the last drain.
    measured: BTreeMap<u32, MeterRecord>,
    late: Watched,
}

impl Engine {
    /// The audio side on `clock`. `opener` opens hardware streams; without
    /// one, hardware strips and A buses stay silent.
    pub fn new(clock: Box<dyn BlockClock>, opener: Option<Arc<dyn StreamOpener>>) -> Engine {
        let (changes, change_rx) = rt::ring(CHANGE_QUEUE);
        let (retired_tx, retired) = rt::ring(RETIRED_QUEUE);
        let (meter_tx, meter_records) = rt::ring(METER_QUEUE);
        let stats = Arc::new(Stats::default());
        stats.ended.store(true, Ordering::SeqCst);
        Engine {
            clock,
            opener,
            stats,
            changes,
            backlog: VecDeque::new(),
            retired,
            meter_records,
            thread_ends: Some((change_rx, retired_tx, meter_tx)),
            thread: None,
            format: SampleFormat::Float32,
            endpoints: BTreeMap::new(),
            strips: Vec::new(),
            buses: Vec::new(),
            strip_channels: BTreeMap::new(),
            bus_channels: BTreeMap::new(),
            captures: BTreeMap::new(),
            renders: BTreeMap::new(),
            next_cell: 0,
            measured: BTreeMap::new(),
            late: Watched::default(),
        }
    }

    pub fn probe(&self) -> Probe {
        Probe(self.stats.clone())
    }

    /// Puts a processing stage into a strip's or bus's slot, or empties the
    /// slot with `None`. The stage runs from the next block on; the one it
    /// replaces is retired by the audio thread and freed on this thread
    /// later. False when the strip or bus
    /// does not exist or has no such slot.
    pub fn set_stage(&mut self, target: Target, slot: StageSlot, stage: Option<Box<dyn Stage>>) -> bool {
        let channel = match target {
            Target::Strip(id) => self.strip_channels.get(&id),
            Target::Bus(id) => self.bus_channels.get(&id),
        };
        let (Some(channel), Some(slot)) = (channel.cloned(), slot.index(target)) else { return false };
        self.push(Change::Stage { channel, slot, stage });
        true
    }

    /// The counters of a hardware strip's or A bus's stream, while open.
    pub fn stream_counters(&self, target: Target) -> Option<Arc<FeedCounters>> {
        match target {
            Target::Strip(id) => self.captures.get(&id)?.port.as_ref().map(|p| p.counters.clone()),
            Target::Bus(id) => self.renders.get(&id)?.port.as_ref().map(|p| p.counters.clone()),
        }
    }

    // ---- the rings -----------------------------------------------------------

    fn push(&mut self, change: Change) {
        self.backlog.push_back(change);
        self.flush();
    }

    fn flush(&mut self) {
        self.free_retired();
        while let Some(change) = self.backlog.pop_front() {
            if let Err(back) = self.changes.push(change) {
                self.backlog.push_front(back);
                break;
            }
        }
    }

    fn free_retired(&mut self) {
        while let Some(old) = self.retired.pop() {
            drop(old);
        }
    }

    fn gather_meters(&mut self) {
        while let Some(record) = self.meter_records.pop() {
            self.measured.entry(record.cell).or_default().merge(&record);
        }
    }

    // ---- the thread ------------------------------------------------------------

    fn start(&mut self, epoch: i64, format: SampleFormat) {
        self.format = format;
        let Some((changes, retired, meters)) = self.thread_ends.take() else {
            log::warn!("the audio thread was started twice");
            return;
        };
        let audio = AudioThread {
            clock: self.clock.another(),
            frequency: self.clock.frequency().max(1),
            epoch,
            changes,
            retired,
            meters,
            stats: self.stats.clone(),
            plan: Box::default(),
            next: 0,
            scratch: vec![0.0; BLOCK * 2],
        };
        self.stats.ended.store(false, Ordering::SeqCst);
        match thread::Builder::new().name("cachyq-audio".into()).spawn(move || audio.run()) {
            Ok(handle) => self.thread = Some(handle),
            Err(e) => {
                self.stats.ended.store(true, Ordering::SeqCst);
                log::error!("could not start the audio thread: {e}");
            }
        }
    }

    fn stop(&mut self) {
        self.stats.stop.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            match handle.join() {
                // The thread's last plan, freed here with what it held.
                Ok(plan) => drop(plan),
                Err(_) => log::error!("the audio thread ended with a panic"),
            }
        }
        for live in self.endpoints.values() {
            live.port.revoked.store(true, Ordering::SeqCst);
        }
        self.endpoints.clear();
        self.captures.clear();
        self.renders.clear();
        self.free_retired();
    }

    /// Waits until the audio thread is outside a block. An endpoint revoked
    /// before this returns is not touched after it.
    fn wait_out_of_block(&self) {
        let began = Instant::now();
        while self.stats.in_block.load(Ordering::SeqCst) != 0 && !self.stats.ended.load(Ordering::SeqCst) {
            if began.elapsed() > Duration::from_secs(2) {
                log::error!("the audio thread did not leave its block; going on without it");
                return;
            }
            std::hint::spin_loop();
        }
    }

    // ---- hardware streams ----------------------------------------------------------

    fn open_capture(&self, device: &str) -> Option<Arc<CapturePort>> {
        let opener = self.opener.as_ref()?;
        let opened = device::open_capture(opener, self.clock.another(), device, OPEN_PATIENCE).and_then(|stream| {
            let (shared, counters) = (stream.shared.clone(), Arc::new(FeedCounters::default()));
            let format = stream.format;
            let feed = CaptureFeed::new(stream, counters.clone())?;
            log::info!("capturing from {device}: {format:?}, resampler delay {} frames", feed.delay_frames());
            Ok(CapturePort { device: device.to_owned(), feed: RtCell::new(feed), shared, counters })
        });
        match opened {
            Ok(port) => Some(Arc::new(port)),
            Err(e) => {
                log::warn!("could not open a capture stream on {device}: {e}");
                None
            }
        }
    }

    fn open_render(&self, device: &str) -> Option<Arc<RenderPort>> {
        let opener = self.opener.as_ref()?;
        let opened = device::open_render(opener, self.clock.another(), device, OPEN_PATIENCE).and_then(|stream| {
            let (shared, counters) = (stream.shared.clone(), Arc::new(FeedCounters::default()));
            let format = stream.format;
            let feed = RenderFeed::new(stream, counters.clone())?;
            log::info!("playing to {device}: {format:?}, resampler delay {} frames", feed.delay_frames());
            Ok(RenderPort { device: device.to_owned(), feed: RtCell::new(feed), shared, counters })
        });
        match opened {
            Ok(port) => Some(Arc::new(port)),
            Err(e) => {
                log::warn!("could not open a render stream on {device}: {e}");
                None
            }
        }
    }

    /// Opens the streams the mixer now needs and lets go of the others.
    /// With `retry`, also tries again where a stream ended or never opened.
    /// True when anything changed.
    fn sync_streams(&mut self, retry: bool) -> bool {
        let mut changed = false;

        let wanted: BTreeMap<u32, String> = self
            .strips
            .iter()
            .filter(|s| s.kind == StripKind::Hardware && s.online)
            .filter_map(|s| Some((s.id, s.hw_key.clone()?)))
            .collect();
        let before = self.captures.len();
        self.captures.retain(|id, hw| wanted.get(id) == Some(&hw.device));
        changed |= self.captures.len() != before;
        for (id, device) in wanted {
            let fresh = !self.captures.contains_key(&id);
            let hw = self.captures.entry(id).or_insert_with(|| Hardware::wanted(&device));
            let dead = hw.port.as_ref().is_none_or(|p| p.shared.ended.load(Ordering::Acquire));
            if fresh || (dead && retry && hw.tried.elapsed() >= QUIET) {
                let port = self.open_capture(&device);
                let hw = self.captures.get_mut(&id).expect("just inserted");
                hw.tried = Instant::now();
                changed |= port.is_some() || hw.port.is_some();
                hw.port = port;
            }
        }

        let wanted: BTreeMap<BusId, String> = self
            .buses
            .iter()
            .filter(|b| b.id.is_a() && b.online)
            .filter_map(|b| Some((b.id, b.target_hw_key.clone()?)))
            .collect();
        let before = self.renders.len();
        self.renders.retain(|id, hw| wanted.get(id) == Some(&hw.device));
        changed |= self.renders.len() != before;
        for (id, device) in wanted {
            let fresh = !self.renders.contains_key(&id);
            let hw = self.renders.entry(id).or_insert_with(|| Hardware::wanted(&device));
            let dead = hw.port.as_ref().is_none_or(|p| p.shared.ended.load(Ordering::Acquire));
            if fresh || (dead && retry && hw.tried.elapsed() >= QUIET) {
                let port = self.open_render(&device);
                let hw = self.renders.get_mut(&id).expect("just inserted");
                hw.tried = Instant::now();
                changed |= port.is_some() || hw.port.is_some();
                hw.port = port;
            }
        }
        changed
    }

    // ---- the plan ---------------------------------------------------------------------

    fn channel(next_cell: &mut u32, gain: f32) -> Arc<Channel> {
        let cell = *next_cell;
        *next_cell = next_cell.wrapping_add(1);
        Arc::new(Channel {
            cell,
            rt: RtCell::new(ChannelRt {
                gain,
                stages: [None, None, None],
                meter: MeterRecord { cell, ..MeterRecord::default() },
                stays: false,
            }),
        })
    }

    /// Builds the plan for the mixer as it now is and sends it.
    fn rebuild(&mut self) {
        let any_solo = self.strips.iter().any(|s| s.solo);
        let bus_index: BTreeMap<BusId, usize> = self.buses.iter().enumerate().map(|(i, b)| (b.id, i)).collect();
        let mut plan = Plan::default();

        self.strip_channels.retain(|id, _| self.strips.iter().any(|s| s.id == *id));
        for s in &self.strips {
            let gain = if s.mute || (any_solo && !s.solo) { 0.0 } else { volume_gain(s.gain_db) };
            let channel =
                self.strip_channels.entry(s.id).or_insert_with(|| Self::channel(&mut self.next_cell, gain)).clone();
            let source = match s.kind {
                StripKind::Virtual => self
                    .endpoints
                    .get(&strip_nodes(s.id, s.kind).base)
                    .filter(|e| e.port.kind == EndpointKind::Render)
                    .map_or(Source::Silence, |e| Source::Endpoint(e.port.clone())),
                StripKind::Hardware => self
                    .captures
                    .get(&s.id)
                    .and_then(|hw| hw.port.clone())
                    .map_or(Source::Silence, Source::Capture),
            };
            let sends = s.routes.iter().filter(|(_, on)| **on).filter_map(|(bus, _)| bus_index.get(bus).copied());
            plan.strips.push(StripPlan {
                channel,
                source,
                gain,
                sends: sends.collect(),
                left: vec![0.0; BLOCK],
                right: vec![0.0; BLOCK],
            });
        }

        self.bus_channels.retain(|id, _| bus_index.contains_key(id));
        for b in &self.buses {
            let gain = if b.mute { 0.0 } else { volume_gain(b.gain_db) };
            let channel =
                self.bus_channels.entry(b.id).or_insert_with(|| Self::channel(&mut self.next_cell, gain)).clone();
            let sink = if b.id.is_a() {
                self.renders.get(&b.id).and_then(|hw| hw.port.clone()).map_or(Sink::Nowhere, Sink::Render)
            } else {
                self.endpoints
                    .get(&bus_nodes(b.id).base)
                    .filter(|e| e.port.kind == EndpointKind::Capture)
                    .map_or(Sink::Nowhere, |e| Sink::Endpoint(e.port.clone()))
            };
            plan.buses.push(BusPlan { channel, sink, gain, left: vec![0.0; BLOCK], right: vec![0.0; BLOCK] });
        }

        plan.endpoints = self.endpoints.values().map(|e| e.port.clone()).collect();
        // A newer plan makes an unsent older one pointless.
        self.backlog.retain(|c| !matches!(c, Change::Plan(_)));
        self.push(Change::Plan(Box::new(plan)));
    }

    // ---- logging what was counted ------------------------------------------------------

    fn report(&mut self) {
        if let Some(by) = self.late.grown(self.stats.late.load(Ordering::Relaxed)) {
            log::warn!(
                "the audio thread woke more than a period late {by} time(s); {} block(s) skipped so far",
                self.stats.skipped.load(Ordering::Relaxed)
            );
        }
        for (key, live) in &mut self.endpoints {
            let Some(c) = live.port.control() else { continue };
            if let Some(by) = live.free_runs.grown(c.free_runs.load(Ordering::Relaxed)) {
                log::warn!("endpoint {key}: the driver started free-running {by} time(s)");
            }
            if let Some(by) = live.missed.grown(c.missed_periods.load(Ordering::Relaxed)) {
                log::warn!("endpoint {key}: {by} period(s) missed");
            }
            if let Some(by) = live.opened.grown(c.streams_opened.load(Ordering::Relaxed)) {
                log::warn!("endpoint {key}: {by} stream(s) opened");
            }
            if live.odd.grown(live.port.odd_streams.load(Ordering::Relaxed)).is_some() {
                log::warn!(
                    "endpoint {key}: a stream with a buffer of {} frames cannot be used; it is silent",
                    c.buffer_frames.load(Ordering::Relaxed)
                );
            }
        }
        for hw in self.captures.values_mut() {
            let Some(port) = &hw.port else { continue };
            if let Some(by) = hw.underruns.grown(port.counters.underruns.load(Ordering::Relaxed)) {
                log::warn!("capture from {}: the ring ran dry {by} time(s); silence filled in", port.device);
            }
            if let Some(by) = hw.resyncs.grown(port.counters.resyncs.load(Ordering::Relaxed)) {
                log::warn!("capture from {}: the ring was brought back to its target {by} time(s)", port.device);
            }
            if let Some(by) = hw.device_side.grown(port.shared.dropped.load(Ordering::Relaxed)) {
                log::warn!("capture from {}: {by} frame(s) dropped, the ring was full", port.device);
            }
        }
        for hw in self.renders.values_mut() {
            let Some(port) = &hw.port else { continue };
            if let Some(by) = hw.underruns.grown(port.counters.underruns.load(Ordering::Relaxed)) {
                log::warn!("playback to {}: the ring ran dry {by} time(s); silence filled in", port.device);
            }
            if let Some(by) = hw.resyncs.grown(port.counters.resyncs.load(Ordering::Relaxed)) {
                log::warn!("playback to {}: the ring was full {by} time(s); a block was dropped", port.device);
            }
            if let Some(by) = hw.device_side.grown(port.shared.starved.load(Ordering::Relaxed)) {
                log::debug!("playback to {}: the device found too few frames {by} time(s)", port.device);
            }
        }
    }
}

impl AudioLink for Engine {
    fn send(&mut self, change: AudioChange) {
        match change {
            AudioChange::Start { epoch_qpc, format } => self.start(epoch_qpc, format),
            AudioChange::Mixer { strips, buses } => {
                self.strips = strips;
                self.buses = buses;
                self.sync_streams(false);
                self.rebuild();
            }
            AudioChange::EndpointUp { key, kind, mapping } => {
                let port = Arc::new(EndpointPort::new(kind, mapping, self.format));
                if !port.usable {
                    log::error!("endpoint {key}: its memory is {} bytes, too small; it stays silent", mapping.len);
                }
                // Streams opened before the engine existed are not news.
                let opened = port.control().map_or(0, |c| c.streams_opened.load(Ordering::Relaxed));
                let live = LiveEndpoint {
                    port,
                    free_runs: Watched::default(),
                    missed: Watched::default(),
                    opened: Watched { seen: opened, logged: None },
                    odd: Watched::default(),
                };
                if let Some(old) = self.endpoints.insert(key, live) {
                    old.port.revoked.store(true, Ordering::SeqCst);
                    self.wait_out_of_block();
                }
                self.rebuild();
            }
            AudioChange::EndpointDown { key } => {
                if let Some(old) = self.endpoints.remove(&key) {
                    old.port.revoked.store(true, Ordering::SeqCst);
                    self.wait_out_of_block();
                    self.rebuild();
                }
            }
            AudioChange::Stop => self.stop(),
        }
    }

    fn drain_meters(&mut self) -> (Vec<Levels>, Vec<Levels>) {
        self.flush();
        self.gather_meters();
        let mut taken = std::mem::take(&mut self.measured);
        let mut read = |channel: Option<&Arc<Channel>>| {
            channel.and_then(|c| taken.remove(&c.cell)).map_or([FLOOR_DB; 4], |m| m.levels())
        };
        let strips = self.strips.iter().map(|s| read(self.strip_channels.get(&s.id))).collect();
        let buses = self.buses.iter().map(|b| read(self.bus_channels.get(&b.id))).collect();
        (strips, buses)
    }

    fn housekeeping(&mut self) {
        self.flush();
        if self.sync_streams(true) {
            self.rebuild();
        }
        self.report();
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_steady_gain_is_exact_and_a_change_is_a_ramp() {
        let (mut l, mut r) = (vec![1.0f32; 480], vec![-1.0f32; 480]);
        let mut from = 0.5;
        fade(&mut from, 0.5, &mut l, &mut r);
        assert!(l.iter().all(|s| *s == 0.5) && r.iter().all(|s| *s == -0.5));
        let (mut l, mut r) = (vec![1.0f32; 480], vec![1.0f32; 480]);
        fade(&mut from, 0.0, &mut l, &mut r);
        assert_eq!(from, 0.0);
        assert!(l[0] < 0.5 && l[0] > 0.49 && l[479].abs() < 1e-6);
        assert!(l.windows(2).all(|w| w[1] < w[0]));
        let (mut l, mut r) = (vec![1.0f32; 480], vec![1.0f32; 480]);
        fade(&mut from, 0.0, &mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|s| *s == 0.0));
    }

    #[test]
    fn meters_are_energy_weighted_and_per_channel() {
        let mut m = MeterRecord::default();
        m.add(&[1.0; 100], &[0.1; 100]);
        m.add(&[0.0; 300], &[0.1; 300]);
        let [peak_l, peak_r, rms_l, rms_r] = m.levels();
        assert!((peak_l - 0.0).abs() < 1e-3 && (peak_r + 20.0).abs() < 1e-3);
        assert!((rms_l + 6.0206).abs() < 1e-3 && (rms_r + 20.0).abs() < 1e-3);
        assert_eq!(MeterRecord::default().levels(), [FLOOR_DB; 4]);
    }
}
