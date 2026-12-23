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
//! A change must cost the audio thread no more than an ordinary block
//! does (chapter 90 WIN-10 allows no late block at a strip's add). So the
//! memory of everything handed over is in the process before it goes
//! ([`rt::prefault`]), a stage arrives having done its first work already
//! (see [`Stage`]), and a new strip's or bus's stages travel inside the
//! plan that brings it ([`Engine::stage_ahead`]).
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
    boundary_qpc, stream_position, EndpointControl, EndpointKind, EndpointLayout, SampleFormat,
    CAPTURE_WRITE_AHEAD_PERIODS, FRAME_BYTES, PERIOD_FRAMES, SAMPLE_RATE,
};

use crate::meter::{to_dbfs, FLOOR_DB};
use crate::names::{bus_nodes, strip_nodes};
use crate::params::volume_gain;

use super::device::{self, OpenedStream, StreamOpener, StreamShared};
use super::priority;
use super::resample::{CaptureFeed, FeedCounters, RenderFeed};
use super::rt::{self, Consumer, Producer, RtCell};
use super::seams::{AudioChange, AudioLink, BlockClock, Flow, Mapping};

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
/// How long a change of the mixer waits for a hardware stream it newly
/// asks for. A stream that takes longer is taken in when it has opened;
/// one that is opened again after it ended is never waited for.
const OPEN_PATIENCE: Duration = Duration::from_millis(500);
/// An audio thread that dies within this long of its start died quickly;
/// after `QUICK_DEATHS` such deaths in a row it is not started again.
const QUICK_DEATH: Duration = Duration::from_secs(10);
const QUICK_DEATHS: u32 = 3;
/// The least time between two log lines about the same thing, and between
/// two tries to reopen a stream.
const QUIET: Duration = Duration::from_secs(1);

// ---------------------------------------------------------------------------
// Processing stages
// ---------------------------------------------------------------------------

/// One processing stage of a strip or bus: it changes a block in place.
/// Built and made ready on the control thread, run on the audio thread,
/// which must find it free of locks, allocation and system calls.
///
/// Made ready means that its first block on the audio thread costs what
/// any later one does: whatever a stage does once (starting, taking in its
/// first parameters, using its buffers for the first time) it has done on
/// the control thread before it is handed over.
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
    /// Wake-ups more than half a period late (the late ones among them).
    half_late: AtomicU64,
    /// Those of them that were no more than a period late, which no block
    /// was skipped for; and at the last of them, in counter ticks: how
    /// long after its time the thread woke, how long after the time it
    /// asked for, and how far past the due time the work before had run.
    near_late: AtomicU64,
    near_late_by: AtomicI64,
    near_late_slept: AtomicI64,
    near_late_behind: AtomicI64,
    /// The latest any wake-up came after its due time, in counter ticks.
    latest_wake: AtomicI64,
    /// At the last late wake-up, in counter ticks: how long after the time
    /// it asked for the thread was woken, and how far past the due time the
    /// work before it had run already when the wait began.
    late_slept: AtomicI64,
    late_behind: AtomicI64,
    /// Wake-ups whose work took longer than a period, and the longest any
    /// wake-up's work took, in counter ticks.
    long_work: AtomicU64,
    longest_work: AtomicI64,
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

    /// The audio thread is not running: it never started, was stopped,
    /// or died.
    pub fn ended(&self) -> bool {
        self.0.ended.load(Ordering::SeqCst)
    }

    pub fn late_blocks(&self) -> u64 {
        self.0.late.load(Ordering::Acquire)
    }

    pub fn skipped_blocks(&self) -> u64 {
        self.0.skipped.load(Ordering::Acquire)
    }

    /// Wake-ups more than half a period late, the late ones included.
    pub fn half_late_wakes(&self) -> u64 {
        self.0.half_late.load(Ordering::Acquire)
    }

    /// Wake-ups more than half a period late that were still in their own
    /// period, so that no block was skipped for them.
    pub fn near_late_wakes(&self) -> u64 {
        self.0.near_late.load(Ordering::Acquire)
    }

    /// The latest any wake-up came after its due time, in counter ticks.
    pub fn latest_wake(&self) -> i64 {
        self.0.latest_wake.load(Ordering::Acquire)
    }

    /// At the last late wake-up, in counter ticks: how long after the time
    /// it asked for the thread was woken, and how far past the due time the
    /// work before it had run when the wait began.
    pub fn last_late_wake(&self) -> (i64, i64) {
        (self.0.late_slept.load(Ordering::Acquire), self.0.late_behind.load(Ordering::Acquire))
    }

    /// Wake-ups whose work took longer than a period, and the longest any
    /// wake-up's work took, in counter ticks.
    pub fn long_work(&self) -> (u64, i64) {
        (self.0.long_work.load(Ordering::Acquire), self.0.longest_work.load(Ordering::Acquire))
    }

    /// **Test only** (chapter 90 WIN-07): at its next wake-up the audio
    /// thread stands still for `ticks` of the performance counter before it
    /// looks at the time.
    pub fn stall(&self, ticks: i64) {
        self.0.stall.store(ticks, Ordering::Release);
    }
}

/// The test-only variable that makes the audio thread time the parts of
/// its blocks and the control thread log them (a debug build with
/// `CACHYQ_TEST_DRIVER=1`): each block that takes a change and the three
/// after it, each block that took longer than every one before, and each
/// block run after a wake-up more than half a period late.
pub const BLOCK_TIMES_VAR: &str = "CACHYQ_TEST_BLOCK_TIMES";
/// Blocks after a change whose times are kept as well as the change's own.
pub const TIMED_AFTER_CHANGE: u32 = 3;
/// Timed blocks the control thread can be behind by before any is dropped.
const TIMES_QUEUE: usize = 256;

/// Whether a test switch that is either on or off is on: its variable is
/// `1`, `CACHYQ_TEST_DRIVER` is `1`, and the build is a debug build.
pub fn test_switch_on(debug_build: bool, value: Option<&str>, test_driver: Option<&str>) -> bool {
    debug_build && value == Some("1") && test_driver == Some("1")
}

/// Whether this process was asked for [`BLOCK_TIMES_VAR`], read once.
fn block_times_from_env() -> bool {
    let value = std::env::var(BLOCK_TIMES_VAR).ok();
    let driver = std::env::var(crate::persist::TEST_DRIVER_VAR).ok();
    let on = test_switch_on(cfg!(debug_assertions), value.as_deref(), driver.as_deref());
    if on {
        log::warn!("{BLOCK_TIMES_VAR}=1: the audio thread times the parts of its blocks (a test switch)");
    }
    on
}

/// A test switch: `CACHYQ_TEST_LOCK_MEMORY=<seconds>` locks all the memory
/// the process has that many seconds after the engine starts (debug builds
/// with `CACHYQ_TEST_DRIVER=1` only). A trial: does Windows leave locked
/// pages alone when it combines pages of identical content?
pub const LOCK_MEMORY_VAR: &str = "CACHYQ_TEST_LOCK_MEMORY";

/// The seconds [`LOCK_MEMORY_VAR`] asks for, if it is on.
pub fn lock_memory_after(debug_build: bool, value: Option<&str>, test_driver: Option<&str>) -> Option<u64> {
    if !debug_build || test_driver != Some("1") {
        return None;
    }
    value?.trim().parse().ok()
}

/// Starts the thread that locks the memory, if this process was asked to.
fn lock_memory_from_env() {
    let value = std::env::var(LOCK_MEMORY_VAR).ok();
    let driver = std::env::var(crate::persist::TEST_DRIVER_VAR).ok();
    let Some(seconds) = lock_memory_after(cfg!(debug_assertions), value.as_deref(), driver.as_deref()) else { return };
    log::warn!("{LOCK_MEMORY_VAR}={seconds}: the process's memory is locked {seconds} s from now (a test switch)");
    let spawned = std::thread::Builder::new().name("cachyq-lock-memory".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(seconds));
        log::warn!("{LOCK_MEMORY_VAR}: {}", priority::lock_memory());
    });
    if let Err(e) = spawned {
        log::warn!("{LOCK_MEMORY_VAR}: no thread to lock the memory: {e}");
    }
}

/// Where one block's time went, in counter ticks, as the audio thread
/// measured it ([`BLOCK_TIMES_VAR`]).
#[derive(Debug, Clone, Copy, Default)]
pub struct BlockTimes {
    /// The block's number, and how many blocks this audio thread had run
    /// before it.
    pub block: u64,
    pub nth: u64,
    /// Blocks since the last one that took a change (0: this one took it).
    pub since_change: u32,
    /// No block before it on this thread took as long.
    pub longest: bool,
    /// How long after its time the thread woke for it.
    pub woke_late: i64,
    /// What the block took in: plans, stage swaps, and the number of strips
    /// before and after.
    pub plans: u32,
    pub stage_swaps: u32,
    pub strips_before: u32,
    pub strips_after: u32,
    /// The whole block, and the time of it the thread was on a processor
    /// (-1 where the system does not say).
    pub total: i64,
    pub on_processor: i64,
    /// Its parts: taking the changes; reading the strips' sources; the
    /// strips' stages; gains, meters and sums; the buses' stages; writing
    /// the buses' sinks; handing the meter records over; telling the
    /// endpoints.
    pub changes: i64,
    pub sources: i64,
    pub strip_stages: i64,
    pub mixing: i64,
    pub bus_stages: i64,
    pub sinks: i64,
    pub meters: i64,
    pub publishing: i64,
    /// The three dearest stage calls: the channel's meter cell, the slot,
    /// the ticks. Unused places have 0 ticks.
    pub dearest: [(u32, u32, i64); 3],
    /// Timed blocks dropped before this one because the queue was full.
    pub lost: u32,
}

impl BlockTimes {
    fn stage_call(&mut self, cell: u32, slot: usize, ticks: i64) {
        let mut call = (cell, slot as u32, ticks);
        for place in self.dearest.iter_mut() {
            if call.2 > place.2 {
                std::mem::swap(place, &mut call);
            }
        }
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

/// How far ahead of a render stream's position the Windows audio engine may
/// be writing, as the engine reckons with it: three periods. (The driver
/// spike saw its writes end 960 to 1 100 frames ahead.) Frames that far
/// ahead, one buffer length back, may be new audio already.
const WRITE_AHEAD_FRAMES: u64 = 3 * PERIOD_FRAMES as u64;

/// The test-only variable that changes how far ahead of the position the
/// engine writes a capture endpoint's audio, in periods (`0.5` is half a
/// period). It exists to settle chapter 70's UNKNOWN 11 on real hardware.
pub const CAPTURE_LEAD_VAR: &str = "CACHYQ_TEST_CAPTURE_LEAD";
/// The longest lead the variable can ask for, in periods: a block that far
/// ahead still ends a period short of the frames Windows has yet to read.
pub const MOST_CAPTURE_LEAD_PERIODS: f64 = 3.0;

/// The capture lead in frames, and why the variable was ignored if it was.
/// The contract's one period holds unless all of this is true: the build
/// is a debug build, `CACHYQ_TEST_DRIVER` is `1` (so a stray variable on a
/// user's machine changes nothing), and `CACHYQ_TEST_CAPTURE_LEAD` is a
/// number of periods from 0 to `MOST_CAPTURE_LEAD_PERIODS`.
pub fn capture_lead_frames(debug_build: bool, lead: Option<&str>, test_driver: Option<&str>) -> (u64, Option<&'static str>) {
    let contract = CAPTURE_WRITE_AHEAD_PERIODS * u64::from(PERIOD_FRAMES);
    let Some(lead) = lead.map(str::trim).filter(|l| !l.is_empty()) else { return (contract, None) };
    if !debug_build {
        return (contract, Some("this is not a debug build"));
    }
    if test_driver != Some("1") {
        return (contract, Some("CACHYQ_TEST_DRIVER is not 1"));
    }
    match lead.parse::<f64>() {
        Ok(periods) if (0.0..=MOST_CAPTURE_LEAD_PERIODS).contains(&periods) => {
            ((periods * f64::from(PERIOD_FRAMES)).round() as u64, None)
        }
        _ => (contract, Some("it is not a number of periods from 0 to 3")),
    }
}

/// The capture lead this process runs with, read once from the environment.
fn capture_lead_from_env() -> u64 {
    let lead = std::env::var(CAPTURE_LEAD_VAR).ok();
    let driver = std::env::var(crate::persist::TEST_DRIVER_VAR).ok();
    let (frames, ignored) = capture_lead_frames(cfg!(debug_assertions), lead.as_deref(), driver.as_deref());
    match (ignored, &lead) {
        (Some(why), _) => log::warn!("{CAPTURE_LEAD_VAR} is ignored: {why}"),
        (None, Some(_)) => log::warn!(
            "{CAPTURE_LEAD_VAR}: capture endpoints are written {frames} frames ahead of the position (a test switch)"
        ),
        (None, None) => {}
    }
    frames
}
/// The shortest cyclic buffer the engine works on: the period it reads,
/// the one the position is in, and Windows' writing ahead.
const LEAST_BUFFER_FRAMES: u32 = 5 * PERIOD_FRAMES;
/// A stream's run is followed from the first boundary at or after its
/// start; a start further ahead than this many blocks is left for later.
const ANCHOR_REACH: u64 = 4;

/// When a block runs.
struct BlockTime {
    /// The block's number, and how many periods after its own it runs.
    block: u64,
    late: u64,
    /// The counter at block 0's boundary, its frequency, and its value as
    /// the block begins.
    epoch: i64,
    hz: i64,
    now: i64,
}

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
    /// A capture endpoint: how far ahead of the position a block is
    /// written, in frames.
    lead: i64,
    rt: RtCell<PortRt>,
}

#[derive(Default)]
struct PortRt {
    /// The last run of a stream that was counted as unusable.
    odd_generation: Option<u32>,
    /// The run being followed, and its position at one block's boundary.
    anchor: Option<Anchor>,
    /// A capture endpoint's buffer holds nothing but silence.
    clean: bool,
}

/// Where a run's position stood at block `block`'s boundary. Every other
/// block's position follows from it in whole periods.
#[derive(Clone, Copy)]
struct Anchor {
    generation: u32,
    block: u64,
    position: u64,
}

/// A running stream: which run it is, when it started and how long its
/// buffer is.
#[derive(Clone, Copy)]
struct Running {
    generation: u32,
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
            lead: (CAPTURE_WRITE_AHEAD_PERIODS * u64::from(PERIOD_FRAMES)) as i64,
            rt: RtCell::new(PortRt::default()),
        }
    }

    /// The same port writing `frames` ahead of the position (see
    /// `capture_lead_frames`).
    fn with_lead(mut self, frames: u64) -> EndpointPort {
        self.lead = frames as i64;
        self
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
            return Some(Running { generation, run_qpc, buffer_frames });
        }
        None
    }

    /// The run's position at block `n`'s boundary, in frames; negative for
    /// a block whose boundary came before the run did.
    ///
    /// The position is taken from the counter once per run, at the first
    /// boundary at or after the run's start, and moves by one period per
    /// block from there. Taken afresh at every boundary it would step by
    /// 479 or 481 frames now and then on a counter whose frequency is not a
    /// multiple of 100, because every boundary is rounded to a whole tick
    /// by itself. Audio thread only.
    fn position(&self, run: &Running, n: u64, epoch: i64, hz: i64) -> Option<i64> {
        // SAFETY: called on the audio thread, one port at a time.
        let rt = unsafe { self.rt.get() };
        let anchor = match rt.anchor {
            Some(a) if a.generation == run.generation => a,
            _ => {
                let block = (n..n + ANCHOR_REACH).find(|m| boundary_qpc(epoch, hz, *m) >= run.run_qpc)?;
                let position = stream_position(boundary_qpc(epoch, hz, block) - run.run_qpc, hz);
                let a = Anchor { generation: run.generation, block, position };
                rt.anchor = Some(a);
                a
            }
        };
        let period = i64::from(PERIOD_FRAMES);
        let blocks = i64::try_from(n).ok()?.checked_sub(i64::try_from(anchor.block).ok()?)?;
        i64::try_from(anchor.position).ok()?.checked_add(blocks.checked_mul(period)?)
    }

    /// Where one period that starts at stream frame `first` lies in the
    /// block: the offset of its first frame, and how many of its frames
    /// come before the buffer's end. The rest start at the buffer's start.
    fn span(first: u64, buffer_frames: u32) -> (usize, usize) {
        let at = (first % u64::from(buffer_frames)) as usize;
        (EndpointLayout::frame(first, buffer_frames), BLOCK.min(buffer_frames as usize - at))
    }

    /// A render endpoint's audio for block `n`: the period a program played
    /// just before the block's boundary, or silence. Everything behind a
    /// stream's position is complete, as on hardware, and stays in the
    /// buffer until Windows, writing ahead of the position, comes round to
    /// it again. A block that runs more than a period after its time does
    /// no endpoint work (chapter 70 §2.4): it reads silence. Any other
    /// block reads only while Windows' writing is still some way off its
    /// frames at `now`, which a buffer of the contract's length always
    /// gives it.
    fn read(&self, at: &BlockTime, scratch: &mut [f32], left: &mut [f32], right: &mut [f32]) {
        left.fill(0.0);
        right.fill(0.0);
        let Some(c) = self.control() else { return };
        let Some(run) = self.running(c) else { return };
        let Some(position) = self.position(&run, at.block, at.epoch, at.hz) else { return };
        if at.late > 0 {
            return;
        }
        let Ok(first) = u64::try_from(position - i64::from(PERIOD_FRAMES)) else { return };
        let written_to = stream_position(at.now - run.run_qpc, at.hz) + WRITE_AHEAD_FRAMES;
        if written_to > first + u64::from(run.buffer_frames) {
            return;
        }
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
        // A sample that is no number would spread through every bus.
        let sound = |v: f32| if v.is_finite() { v } else { 0.0 };
        for (i, pair) in scratch[..BLOCK * 2].chunks_exact(2).enumerate() {
            match self.format {
                SampleFormat::Float32 => {
                    left[i] = sound(pair[0]);
                    right[i] = sound(pair[1]);
                }
                SampleFormat::Int32 => {
                    left[i] = (f64::from(pair[0].to_bits() as i32) / 2_147_483_648.0) as f32;
                    right[i] = (f64::from(pair[1].to_bits() as i32) / 2_147_483_648.0) as f32;
                }
            }
        }
    }

    /// Makes a capture endpoint's whole buffer silence, once, so that a
    /// stream that runs on it next never begins with audio left from an
    /// earlier run. Audio thread only.
    fn clean(&self) {
        // SAFETY: called on the audio thread, one port at a time.
        let rt = unsafe { self.rt.get() };
        if !rt.clean {
            // SAFETY: a usable mapping holds the contract's whole buffer.
            unsafe {
                std::ptr::write_bytes(self.mapping.base.as_ptr().add(EndpointLayout::BUFFER), 0, EndpointLayout::BUFFER_BYTES);
            }
            rt.clean = true;
        }
    }

    /// A capture endpoint's audio from block `n`: what programs will
    /// record. Windows may read everything behind the position, so the
    /// block writes ahead of it. Nothing is written while no stream runs;
    /// the buffer is made silence then, and again when a run begins that
    /// the engine did not see the one before end (the driver makes a
    /// buffer silence only when a stream is opened, not when it runs
    /// again after a pause or a stop).
    fn write(&self, at: &BlockTime, scratch: &mut [f32], left: &[f32], right: &[f32]) {
        let Some(c) = self.control() else { return };
        let Some(run) = self.running(c) else {
            self.clean();
            return;
        };
        // SAFETY: called on the audio thread, one port at a time.
        if unsafe { self.rt.get() }.anchor.is_none_or(|a| a.generation != run.generation) {
            self.clean();
        }
        let Some(position) = self.position(&run, at.block, at.epoch, at.hz) else { return };
        // The position has reached a late block's frames already, and the
        // driver has made them silence.
        if at.late > 0 {
            return;
        }
        let Ok(first) = u64::try_from(position + self.lead) else { return };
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
            self.rt.get().clean = false;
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
    /// Where timed blocks go; None when blocks are not timed.
    times: Option<Producer<BlockTimes>>,
    timing: Timing,
}

/// What the audio thread keeps between blocks to time them.
#[derive(Default)]
struct Timing {
    /// Blocks run by this thread.
    nth: u64,
    /// Blocks since one took a change; large before the first.
    since_change: u32,
    longest: i64,
    /// How late the thread woke for the block about to run.
    woke_late: i64,
    /// Processor cycles per counter tick: the most any block showed, which
    /// is a block the thread ran through without being taken off.
    cycles_per_tick: f64,
    lost: u32,
}

/// What `take_changes` took.
#[derive(Default, Clone, Copy)]
struct Taken {
    plans: u32,
    stage_swaps: u32,
    strips_before: u32,
    strips_after: u32,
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
        // Blocks whose time passed before the thread existed are nobody's
        // late blocks: it begins at the next boundary.
        let now = self.clock.now();
        if now > self.due(self.next) {
            self.next = self.period_at(now) + 1;
        }
        let period = self.due(1) - self.due(0);
        loop {
            let due = self.due(self.next);
            // The wait begins late when the work before it ran long.
            let asked = self.clock.now().max(due);
            self.clock.wait_until(due, &stats.stop);
            let stall = stats.stall.swap(0, Ordering::AcqRel);
            if stall > 0 {
                let until = self.clock.now().saturating_add(stall);
                self.clock.wait_until(until, &stats.stop);
            }
            if stats.stop.load(Ordering::Acquire) {
                break;
            }
            // What is measured here tells a wake-up that came late from
            // work that ran long, which the counts alone do not.
            let woke = self.clock.now();
            stats.latest_wake.fetch_max(woke - due, Ordering::Relaxed);
            if woke - due > period / 2 {
                stats.half_late.fetch_add(1, Ordering::Relaxed);
            }
            self.timing.woke_late = woke - due;
            let current = self.period_at(woke);
            let done = if current > self.next {
                // More than a period late. Two blocks back to back, the
                // newest ones; the rest are never run.
                stats.late_slept.store(woke - asked, Ordering::Relaxed);
                stats.late_behind.store(asked - due, Ordering::Relaxed);
                stats.late.fetch_add(1, Ordering::Release);
                stats.skipped.fetch_add(current - 1 - self.next, Ordering::Relaxed);
                self.block(current - 1, 1);
                let done = self.block(current, 0);
                self.next = current + 1;
                done
            } else {
                if woke - due > period / 2 {
                    // Late, but in its own period still: nothing is
                    // skipped, yet a capture endpoint's reader may have
                    // been at this block's frames first.
                    stats.near_late_by.store(woke - due, Ordering::Relaxed);
                    stats.near_late_slept.store(woke - asked, Ordering::Relaxed);
                    stats.near_late_behind.store(asked - due, Ordering::Relaxed);
                    stats.near_late.fetch_add(1, Ordering::Release);
                }
                let done = self.block(self.next, 0);
                self.next += 1;
                done
            };
            stats.longest_work.fetch_max(done - woke, Ordering::Relaxed);
            if done - woke > period {
                stats.long_work.fetch_add(1, Ordering::Relaxed);
            }
        }
        // No stage runs again. Changes still waiting in the ring carry
        // only stages this thread never ran.
        self.plan.retire_all();
        rt::mark_realtime(false);
        self.plan
    }

    fn take_changes(&mut self) -> Taken {
        let mut taken = Taken { strips_before: self.plan.strips.len() as u32, ..Taken::default() };
        // Every change retires at most one thing; take one only when there
        // is room to hand that back.
        while self.retired.free() > 0 {
            let Some(change) = self.changes.pop() else { break };
            let old = match change {
                Change::Plan(new) => {
                    taken.plans += 1;
                    let old = std::mem::replace(&mut self.plan, new);
                    old.retire_leavers(&self.plan);
                    Retired::Plan(old)
                }
                Change::Stage { channel, slot, stage } => {
                    taken.stage_swaps += 1;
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
        taken.strips_after = self.plan.strips.len() as u32;
        taken
    }

    /// Runs block `n`, `late` periods after its own. Answers the counter as
    /// the block ended.
    fn block(&mut self, n: u64, late: u64) -> i64 {
        self.stats.in_block.store(1, Ordering::SeqCst);
        // Timed blocks only: the counter between the block's parts. An
        // untimed block reads the counter exactly as often as before.
        let timed = self.times.is_some();
        let (began, cycles_before) = if timed { (self.clock.now(), priority::thread_cycles()) } else { (0, 0) };
        let taken = self.take_changes();
        let now = self.clock.now();
        let hz = self.frequency;
        let at = BlockTime { block: n, late, epoch: self.epoch, hz, now };
        let Plan { strips, buses, endpoints } = &mut *self.plan;
        let scratch = &mut self.scratch[..];
        let clock = &self.clock;
        let mut times = BlockTimes { changes: now - began, ..BlockTimes::default() };
        let mut mark = now;
        // The ticks since the last call, where blocks are timed.
        let mut lap = || {
            if !timed {
                return 0;
            }
            let t = clock.now();
            let ticks = t - mark;
            mark = t;
            ticks
        };

        for bus in buses.iter_mut() {
            bus.left.fill(0.0);
            bus.right.fill(0.0);
        }
        times.mixing += lap();
        for strip in strips.iter_mut() {
            let StripPlan { channel, source, gain, sends, left, right } = strip;
            match source {
                Source::Silence => {
                    left.fill(0.0);
                    right.fill(0.0);
                }
                Source::Endpoint(port) => port.read(&at, scratch, left, right),
                // SAFETY: the audio thread; a stream belongs to one strip.
                Source::Capture(port) => unsafe { port.feed.get() }.read(now, hz, left, right),
            }
            times.sources += lap();
            // SAFETY: the audio thread; one reference per channel at a time.
            let rt = unsafe { channel.rt.get() };
            fade(&mut rt.gain, *gain, left, right);
            times.mixing += lap();
            for (slot, stage) in rt.stages.iter_mut().enumerate() {
                let Some(stage) = stage else { continue };
                stage.process(left, right);
                if timed {
                    let ticks = lap();
                    times.strip_stages += ticks;
                    times.stage_call(channel.cell, slot, ticks);
                }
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
            times.mixing += lap();
        }
        for bus in buses.iter_mut() {
            let BusPlan { channel, sink, gain, left, right } = bus;
            // SAFETY: as for strips.
            let rt = unsafe { channel.rt.get() };
            fade(&mut rt.gain, *gain, left, right);
            times.mixing += lap();
            for (slot, stage) in rt.stages.iter_mut().enumerate() {
                let Some(stage) = stage else { continue };
                stage.process(left, right);
                if timed {
                    let ticks = lap();
                    times.bus_stages += ticks;
                    times.stage_call(channel.cell, slot, ticks);
                }
            }
            rt.meter.add(left, right);
            times.mixing += lap();
            match sink {
                Sink::Nowhere => {}
                Sink::Endpoint(port) => port.write(&at, scratch, left, right),
                // SAFETY: a stream belongs to one bus.
                Sink::Render(port) => unsafe { port.feed.get() }.write(now, hz, left, right),
            }
            times.sinks += lap();
        }

        // Meters: one record per channel, if the control thread has room.
        let channels = strips.iter().map(|s| &s.channel).chain(buses.iter().map(|b| &b.channel));
        for channel in channels {
            // SAFETY: as above.
            let rt = unsafe { channel.rt.get() };
            let _ = self.meters.push(rt.meter);
            rt.meter = MeterRecord { cell: channel.cell, ..MeterRecord::default() };
        }
        times.meters = lap();

        let frames = (n + 1) * u64::from(PERIOD_FRAMES);
        let done = self.clock.now();
        for port in endpoints.iter() {
            port.publish(frames, done);
        }
        self.stats.blocks.fetch_add(1, Ordering::Release);
        if timed {
            times.publishing = lap();
            self.timed(n, began, cycles_before, taken, times);
        }
        self.stats.in_block.store(0, Ordering::SeqCst);
        done
    }

    /// Finishes a timed block's record and hands it over if it is one the
    /// control thread is to log.
    fn timed(&mut self, n: u64, began: i64, cycles_before: u64, taken: Taken, mut times: BlockTimes) {
        let total = self.clock.now() - began;
        let cycles = priority::thread_cycles().wrapping_sub(cycles_before);
        let t = &mut self.timing;
        // Too short a block would give the rate from too few ticks.
        if cycles > 0 && total >= self.frequency / 10_000 {
            t.cycles_per_tick = t.cycles_per_tick.max(cycles as f64 / total as f64);
        }
        t.since_change = if taken.plans + taken.stage_swaps > 0 { 0 } else { t.since_change.saturating_add(1) };
        let longest = total > t.longest;
        t.longest = t.longest.max(total);
        let period = self.frequency * i64::from(PERIOD_FRAMES) / i64::from(SAMPLE_RATE);
        if t.since_change <= TIMED_AFTER_CHANGE || longest || t.woke_late > period / 2 {
            times.block = n;
            times.nth = t.nth;
            times.since_change = t.since_change;
            times.longest = longest;
            times.woke_late = t.woke_late;
            times.plans = taken.plans;
            times.stage_swaps = taken.stage_swaps;
            times.strips_before = taken.strips_before;
            times.strips_after = taken.strips_after;
            times.total = total;
            times.on_processor =
                if cycles > 0 && t.cycles_per_tick > 0.0 { (cycles as f64 / t.cycles_per_tick) as i64 } else { -1 };
            times.lost = t.lost;
            match self.times.as_mut().map(|queue| queue.push(times)) {
                Some(Ok(())) => t.lost = 0,
                _ => t.lost = t.lost.saturating_add(1),
            }
        }
        t.nth += 1;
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
    /// An open under way. While there is one, no other is started.
    opening: Option<device::Opening>,
    /// The open under way was said to be slow.
    slow: bool,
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
            opening: None,
            slow: false,
            tried: Instant::now(),
            underruns: Watched::default(),
            resyncs: Watched::default(),
            device_side: Watched::default(),
        }
    }
}

/// One side of `Engine::sync_streams`: the capture streams of hardware
/// strips, or the render streams of A buses.
#[allow(clippy::too_many_arguments)]
fn sync_side<K: Ord + Copy, P>(
    streams: &mut BTreeMap<K, Hardware<P>>,
    wanted: BTreeMap<K, String>,
    flow: Flow,
    retry: bool,
    opener: Option<&Arc<dyn StreamOpener>>,
    clock: &dyn BlockClock,
    ended: impl Fn(&P) -> bool,
    make: impl Fn(&str, OpenedStream) -> Result<P, String>,
) -> bool {
    let what = if flow == Flow::Capture { "capture" } else { "render" };
    let before = streams.len();
    // An open under way for a stream no longer wanted is let go of with it.
    streams.retain(|id, hw| wanted.get(id) == Some(&hw.device));
    let mut changed = streams.len() != before;
    for (id, device) in wanted {
        let fresh = !streams.contains_key(&id);
        let hw = streams.entry(id).or_insert_with(|| Hardware::wanted(&device));
        let dead = hw.port.as_ref().is_none_or(|p| ended(p));
        let due = fresh || (dead && retry && hw.tried.elapsed() >= QUIET);
        if let (true, None, Some(opener)) = (due, &hw.opening, opener) {
            hw.tried = Instant::now();
            hw.slow = false;
            match device::begin_open(opener, clock.another(), &device, flow) {
                Ok(opening) => hw.opening = Some(opening),
                Err(e) => log::warn!("could not open a {what} stream on {device}: {e}"),
            }
        }
        let Some(opening) = &hw.opening else { continue };
        match opening.take(if fresh { OPEN_PATIENCE } else { Duration::ZERO }) {
            Some(opened) => {
                hw.opening = None;
                match opened.and_then(|stream| make(&device, stream)) {
                    Ok(port) => {
                        hw.port = Some(Arc::new(port));
                        changed = true;
                    }
                    Err(e) => {
                        log::warn!("could not open a {what} stream on {device}: {e}");
                        changed |= hw.port.take().is_some();
                    }
                }
            }
            None if !hw.slow && hw.tried.elapsed() >= OPEN_PATIENCE => {
                hw.slow = true;
                log::warn!("the {what} stream on {device} is slow to open; it is taken in when it has");
            }
            None => {}
        }
    }
    changed
}

/// The audio thread's ends of the rings.
type ThreadEnds = (Consumer<Change>, Producer<Retired>, Producer<MeterRecord>, Option<Producer<BlockTimes>>);

/// The ring timed blocks come through, where blocks are timed.
fn times_ring(on: bool) -> (Option<Producer<BlockTimes>>, Option<Consumer<BlockTimes>>) {
    if on {
        let (tx, rx) = rt::ring(TIMES_QUEUE);
        (Some(tx), Some(rx))
    } else {
        (None, None)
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
    thread_ends: Option<ThreadEnds>,
    /// Whether the audio thread times its blocks, and where it puts them.
    block_times: bool,
    timed: Option<Consumer<BlockTimes>>,
    thread: Option<JoinHandle<Box<Plan>>>,
    /// Block 0's due time, when the thread was last started, and how many
    /// times in a row it died quickly.
    epoch: i64,
    started: Instant,
    quick_deaths: u32,
    format: SampleFormat,
    endpoints: BTreeMap<String, LiveEndpoint>,
    /// Cable mode: by endpoint key, the cable's kind and the endpoint the
    /// engine opens (`super::cable`).
    cables: BTreeMap<String, (EndpointKind, String)>,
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
    near_late: Watched,
    long_work: Watched,
    /// Stages for strips and buses the next mixer change brings
    /// ([`Engine::stage_ahead`]), with their place in the run order.
    ahead: Vec<(Target, usize, Box<dyn Stage>)>,
    /// How far ahead of the position capture endpoints are written, in
    /// frames: the contract's period, unless a test build was told otherwise.
    capture_lead: u64,
}

impl Engine {
    /// The audio side on `clock`. `opener` opens hardware streams; without
    /// one, hardware strips and A buses stay silent.
    pub fn new(clock: Box<dyn BlockClock>, opener: Option<Arc<dyn StreamOpener>>) -> Engine {
        let capture_lead = capture_lead_from_env();
        let (changes, change_rx) = rt::ring(CHANGE_QUEUE);
        let (retired_tx, retired) = rt::ring(RETIRED_QUEUE);
        let (meter_tx, meter_records) = rt::ring(METER_QUEUE);
        let block_times = block_times_from_env();
        lock_memory_from_env();
        let (times_tx, timed) = times_ring(block_times);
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
            thread_ends: Some((change_rx, retired_tx, meter_tx, times_tx)),
            block_times,
            timed,
            thread: None,
            epoch: 0,
            started: Instant::now(),
            quick_deaths: 0,
            format: SampleFormat::Float32,
            endpoints: BTreeMap::new(),
            cables: BTreeMap::new(),
            strips: Vec::new(),
            buses: Vec::new(),
            strip_channels: BTreeMap::new(),
            bus_channels: BTreeMap::new(),
            captures: BTreeMap::new(),
            renders: BTreeMap::new(),
            next_cell: 0,
            measured: BTreeMap::new(),
            late: Watched::default(),
            near_late: Watched::default(),
            long_work: Watched::default(),
            ahead: Vec::new(),
            capture_lead,
        }
    }

    pub fn probe(&self) -> Probe {
        Probe(self.stats.clone())
    }

    /// Whether the audio thread times the parts of its blocks
    /// ([`BLOCK_TIMES_VAR`]).
    pub fn block_times(&self) -> bool {
        self.block_times
    }

    /// Turns the timing of blocks on or off, as [`BLOCK_TIMES_VAR`] does
    /// for a whole process. It holds for an audio thread started after the
    /// call.
    pub fn set_block_times(&mut self, on: bool) {
        self.block_times = on;
        if let Some(ends) = self.thread_ends.as_mut() {
            (ends.3, self.timed) = times_ring(on);
        }
    }

    /// The timed blocks the audio thread has handed over since the last
    /// call, oldest first.
    pub fn take_block_times(&mut self) -> Vec<BlockTimes> {
        let Some(timed) = self.timed.as_mut() else { return Vec::new() };
        std::iter::from_fn(|| timed.pop()).collect()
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

    /// Keeps a processing stage for a strip or bus the graph does not have
    /// yet. The next mixer change that brings the strip or bus puts the
    /// stage into its slot before the audio thread first sees it, so the
    /// stage runs from that strip's or bus's first block, and the audio
    /// thread gets both in one change of plan. A stage whose strip or bus
    /// that mixer change does not bring is freed then.
    ///
    /// The stage comes back when the graph has the strip or bus already
    /// (`set_stage` is the way then) or `target` has no such slot.
    pub fn stage_ahead(&mut self, target: Target, slot: StageSlot, stage: Box<dyn Stage>) -> Result<(), Box<dyn Stage>> {
        let known = match target {
            Target::Strip(id) => self.strip_channels.contains_key(&id),
            Target::Bus(id) => self.bus_channels.contains_key(&id),
        };
        match slot.index(target) {
            Some(index) if !known => {
                // A second stage for the same slot takes the first one's place.
                self.ahead.retain(|(t, i, _)| (*t, *i) != (target, index));
                self.ahead.push((target, index, stage));
                Ok(())
            }
            _ => Err(stage),
        }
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
        let Some(ends) = self.thread_ends.take() else {
            log::warn!("the audio thread was started twice");
            return;
        };
        self.epoch = epoch;
        self.spawn(ends);
    }

    fn spawn(&mut self, (changes, retired, meters, times): ThreadEnds) {
        let audio = AudioThread {
            clock: self.clock.another(),
            frequency: self.clock.frequency().max(1),
            epoch: self.epoch,
            changes,
            retired,
            meters,
            stats: self.stats.clone(),
            plan: Box::default(),
            next: 0,
            scratch: rt::silence(BLOCK * 2),
            times,
            timing: Timing { since_change: u32::MAX, ..Timing::default() },
        };
        self.stats.in_block.store(0, Ordering::SeqCst);
        self.stats.ended.store(false, Ordering::SeqCst);
        self.started = Instant::now();
        match thread::Builder::new().name("cachyq-audio".into()).spawn(move || audio.run()) {
            Ok(handle) => self.thread = Some(handle),
            Err(e) => {
                self.stats.ended.store(true, Ordering::SeqCst);
                log::error!("could not start the audio thread: {e}");
            }
        }
    }

    /// Notices an audio thread that has died, says so, and starts another
    /// on the mixer as it is. A thread that keeps dying is left dead: a
    /// fault that comes back with every block would only fill the log.
    fn revive(&mut self) {
        let dead = self.stats.ended.load(Ordering::SeqCst) && !self.stats.stop.load(Ordering::Acquire);
        let Some(handle) = self.thread.take_if(|_| dead) else { return };
        let why = match handle.join() {
            Ok(plan) => {
                drop(plan);
                "it ended by itself".to_owned()
            }
            Err(panic) => match (panic.downcast_ref::<&str>(), panic.downcast_ref::<String>()) {
                (Some(s), _) => format!("it panicked: {s}"),
                (_, Some(s)) => format!("it panicked: {s}"),
                _ => "it panicked".to_owned(),
            },
        };
        self.quick_deaths = if self.started.elapsed() < QUICK_DEATH { self.quick_deaths + 1 } else { 1 };
        if self.quick_deaths >= QUICK_DEATHS {
            log::error!(
                "the audio thread died ({why}), the {} time in a row: it is not started again and the mixer stays silent",
                ["first", "second", "third"][QUICK_DEATHS as usize - 1]
            );
            return;
        }
        log::error!("the audio thread died ({why}); starting it again");
        // The old rings' other ends went with the thread, and what was
        // still in them is freed here. The new thread gets new ones and the
        // whole plan again.
        self.free_retired();
        let (changes, change_rx) = rt::ring(CHANGE_QUEUE);
        let (retired_tx, retired) = rt::ring(RETIRED_QUEUE);
        let (meter_tx, meter_records) = rt::ring(METER_QUEUE);
        self.changes = changes;
        self.retired = retired;
        self.meter_records = meter_records;
        self.log_block_times();
        let (times_tx, timed) = times_ring(self.block_times);
        self.timed = timed;
        self.spawn((change_rx, retired_tx, meter_tx, times_tx));
        self.rebuild();
    }

    fn stop(&mut self) {
        self.stats.stop.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            match handle.join() {
                // The thread's last plan, freed here with what it held.
                Ok(plan) => drop(plan),
                Err(_) => log::error!("the audio thread ended with a panic"),
            }
            self.log_block_times();
            // What a soak is judged by, and what tells a machine that
            // keeps time from one that does not.
            let (long, longest) = (self.stats.long_work.load(Ordering::Relaxed), self.stats.longest_work.load(Ordering::Relaxed));
            log::info!(
                "the audio thread ran {} block(s): its latest wake-up came {:.2} ms after its time, {} came more than half a period late and {} more than a period ({} block(s) skipped); its longest work took {:.2} ms, {} time(s) longer than a period",
                self.stats.blocks.load(Ordering::Relaxed),
                self.ms(self.stats.latest_wake.load(Ordering::Relaxed)),
                self.stats.half_late.load(Ordering::Relaxed),
                self.stats.late.load(Ordering::Relaxed),
                self.stats.skipped.load(Ordering::Relaxed),
                self.ms(longest),
                long
            );
        }
        for live in self.endpoints.values() {
            live.port.revoked.store(true, Ordering::SeqCst);
        }
        self.endpoints.clear();
        self.captures.clear();
        self.renders.clear();
        self.ahead.clear();
        self.free_retired();
    }

    /// Waits until the audio thread is outside a block. An endpoint revoked
    /// before this returns is not touched after it.
    ///
    /// However long the block takes, this waits: going on would let the
    /// driver unmap memory the block still uses, and that ends the whole
    /// process. A thread that has died counts as outside.
    fn wait_out_of_block(&self) {
        let began = Instant::now();
        let mut said = false;
        while self.stats.in_block.load(Ordering::SeqCst) != 0 && !self.stats.ended.load(Ordering::SeqCst) {
            let waited = began.elapsed();
            if waited > Duration::from_secs(2) && !said {
                said = true;
                log::error!("the audio thread has been in one block for 2 s; waiting for it to leave");
            }
            if waited > Duration::from_millis(2) {
                thread::sleep(Duration::from_millis(1));
            } else {
                std::hint::spin_loop();
            }
        }
    }

    // ---- hardware streams ----------------------------------------------------------

    /// Opens the streams the mixer now needs and lets go of the others.
    /// With `retry`, also tries again where a stream ended or never opened.
    /// True when anything changed.
    ///
    /// No open is waited for longer than `OPEN_PATIENCE`, and only one
    /// that a change of the mixer newly asks for is waited for at all: a
    /// device that is slow to open, or never answers, must not hold the
    /// control thread. Its stream is taken in by a later call.
    fn sync_streams(&mut self, retry: bool) -> bool {
        let cable = |key: String, kind: EndpointKind| self.cables.get(&key).filter(|c| c.0 == kind).map(|c| c.1.clone());
        let wanted: BTreeMap<u32, String> = self
            .strips
            .iter()
            .filter_map(|s| match s.kind {
                StripKind::Hardware if s.online => Some((s.id, s.hw_key.clone()?)),
                StripKind::Hardware => None,
                // A virtual strip on a cable: what programs play into it is
                // recorded from the cable's other end.
                StripKind::Virtual => Some((s.id, cable(strip_nodes(s.id, s.kind).base, EndpointKind::Render)?)),
            })
            .collect();
        let mut changed = sync_side(
            &mut self.captures,
            wanted,
            Flow::Capture,
            retry,
            self.opener.as_ref(),
            &*self.clock,
            |p: &CapturePort| p.shared.ended.load(Ordering::Acquire),
            |device, stream| {
                let OpenedStream::Capture(stream) = stream else { return Err("it opened the wrong way round".into()) };
                let (shared, counters) = (stream.shared.clone(), Arc::new(FeedCounters::default()));
                let format = stream.format;
                let feed = CaptureFeed::new(stream, counters.clone())?;
                log::info!("capturing from {device}: {format:?}, resampler delay {} frames", feed.delay_frames());
                Ok(CapturePort { device: device.to_owned(), feed: RtCell::new(feed), shared, counters })
            },
        );

        let cable = |key: String, kind: EndpointKind| self.cables.get(&key).filter(|c| c.0 == kind).map(|c| c.1.clone());
        let wanted: BTreeMap<BusId, String> = self
            .buses
            .iter()
            .filter_map(|b| {
                if b.id.is_a() {
                    b.online.then(|| b.target_hw_key.clone()).flatten().map(|d| (b.id, d))
                } else {
                    // A B bus on a cable is played into the cable's other end.
                    Some((b.id, cable(bus_nodes(b.id).base, EndpointKind::Capture)?))
                }
            })
            .collect();
        changed |= sync_side(
            &mut self.renders,
            wanted,
            Flow::Render,
            retry,
            self.opener.as_ref(),
            &*self.clock,
            |p: &RenderPort| p.shared.ended.load(Ordering::Acquire),
            |device, stream| {
                let OpenedStream::Render(stream) = stream else { return Err("it opened the wrong way round".into()) };
                let (shared, counters) = (stream.shared.clone(), Arc::new(FeedCounters::default()));
                let format = stream.format;
                let feed = RenderFeed::new(stream, counters.clone())?;
                log::info!("playing to {device}: {format:?}, resampler delay {} frames", feed.delay_frames());
                Ok(RenderPort { device: device.to_owned(), feed: RtCell::new(feed), shared, counters })
            },
        );
        changed
    }

    // ---- the plan ---------------------------------------------------------------------

    /// A new strip's or bus's channel, with the stages kept ahead for it.
    /// Nothing but this thread knows the channel yet, so its stages are put
    /// in here and not sent as changes.
    fn channel(next_cell: &mut u32, gain: f32, ahead: &mut Vec<(Target, usize, Box<dyn Stage>)>, target: Target) -> Arc<Channel> {
        let cell = *next_cell;
        *next_cell = next_cell.wrapping_add(1);
        let mut stages: [Option<Box<dyn Stage>>; STAGES] = [None, None, None];
        let mut at = 0;
        while at < ahead.len() {
            if ahead[at].0 == target {
                let (_, index, stage) = ahead.swap_remove(at);
                stages[index] = Some(stage);
            } else {
                at += 1;
            }
        }
        Arc::new(Channel {
            cell,
            rt: RtCell::new(ChannelRt {
                gain,
                stages,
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
            let channel = self
                .strip_channels
                .entry(s.id)
                .or_insert_with(|| Self::channel(&mut self.next_cell, gain, &mut self.ahead, Target::Strip(s.id)))
                .clone();
            let source = match s.kind {
                StripKind::Virtual => self
                    .endpoints
                    .get(&strip_nodes(s.id, s.kind).base)
                    .filter(|e| e.port.kind == EndpointKind::Render)
                    .map(|e| Source::Endpoint(e.port.clone()))
                    // Cable mode: the strip's cable is an open capture stream.
                    .or_else(|| self.captures.get(&s.id).and_then(|hw| hw.port.clone()).map(Source::Capture))
                    .unwrap_or(Source::Silence),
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
                left: rt::silence(BLOCK),
                right: rt::silence(BLOCK),
            });
        }

        self.bus_channels.retain(|id, _| bus_index.contains_key(id));
        for b in &self.buses {
            let gain = if b.mute { 0.0 } else { volume_gain(b.gain_db) };
            let channel = self
                .bus_channels
                .entry(b.id)
                .or_insert_with(|| Self::channel(&mut self.next_cell, gain, &mut self.ahead, Target::Bus(b.id)))
                .clone();
            let sink = if b.id.is_a() {
                self.renders.get(&b.id).and_then(|hw| hw.port.clone()).map_or(Sink::Nowhere, Sink::Render)
            } else {
                self.endpoints
                    .get(&bus_nodes(b.id).base)
                    .filter(|e| e.port.kind == EndpointKind::Capture)
                    .map(|e| Sink::Endpoint(e.port.clone()))
                    // Cable mode: the bus's cable is an open render stream.
                    .or_else(|| self.renders.get(&b.id).and_then(|hw| hw.port.clone()).map(Sink::Render))
                    .unwrap_or(Sink::Nowhere)
            };
            plan.buses.push(BusPlan { channel, sink, gain, left: rt::silence(BLOCK), right: rt::silence(BLOCK) });
        }

        plan.endpoints = self.endpoints.values().map(|e| e.port.clone()).collect();
        // A newer plan makes an unsent older one pointless.
        self.backlog.retain(|c| !matches!(c, Change::Plan(_)));
        self.push(Change::Plan(Box::new(plan)));
    }

    // ---- logging what was counted ------------------------------------------------------

    /// Counter ticks in milliseconds.
    fn ms(&self, ticks: i64) -> f64 {
        ticks as f64 * 1000.0 / self.clock.frequency().max(1) as f64
    }

    /// A meter cell's strip or bus, for a log line.
    fn cell_name(&self, cell: u32) -> String {
        let strip = self.strip_channels.iter().find(|(_, c)| c.cell == cell).map(|(id, _)| format!("strip {id}"));
        let bus = || self.bus_channels.iter().find(|(_, c)| c.cell == cell).map(|(id, _)| format!("bus {id:?}"));
        strip.or_else(bus).unwrap_or_else(|| format!("a strip or bus that is gone (cell {cell})"))
    }

    /// Logs the timed blocks the audio thread handed over.
    fn log_block_times(&mut self) {
        for t in self.take_block_times() {
            let mut why = Vec::new();
            match t.since_change {
                0 => why.push(format!(
                    "it took {} plan(s) and {} stage swap(s), {} strip(s) before and {} after",
                    t.plans, t.stage_swaps, t.strips_before, t.strips_after
                )),
                n if n <= TIMED_AFTER_CHANGE => why.push(format!("{n} block(s) after a change")),
                _ => {}
            }
            if t.longest {
                why.push("the longest so far".to_owned());
            }
            if t.woke_late > self.clock.frequency() * i64::from(PERIOD_FRAMES) / i64::from(SAMPLE_RATE) / 2 {
                why.push("woken more than half a period late".to_owned());
            }
            let on_processor = match t.on_processor {
                ticks if ticks >= 0 => format!(", {:.3} ms of it on a processor", self.ms(ticks)),
                _ => String::new(),
            };
            let dearest: Vec<String> = t
                .dearest
                .iter()
                .filter(|call| call.2 > 0)
                .map(|(cell, slot, ticks)| format!("{} slot {slot} {:.3} ms", self.cell_name(*cell), self.ms(*ticks)))
                .collect();
            let lost = if t.lost > 0 { format!("; {} timed block(s) before it were dropped", t.lost) } else { String::new() };
            log::info!(
                "block times: block {} (this thread's {}th; {}) took {:.3} ms{on_processor}, woken {:.2} ms after its time: changes {:.3}, sources {:.3}, strip stages {:.3}, mixing {:.3}, bus stages {:.3}, sinks {:.3}, meters {:.3}, publishing {:.3} ms; dearest stage calls: {}{lost}",
                t.block,
                t.nth,
                why.join("; "),
                self.ms(t.total),
                self.ms(t.woke_late),
                self.ms(t.changes),
                self.ms(t.sources),
                self.ms(t.strip_stages),
                self.ms(t.mixing),
                self.ms(t.bus_stages),
                self.ms(t.sinks),
                self.ms(t.meters),
                self.ms(t.publishing),
                if dearest.is_empty() { "none".to_owned() } else { dearest.join(", ") },
            );
        }
    }

    fn report(&mut self) {
        if let Some(by) = self.late.grown(self.stats.late.load(Ordering::Acquire)) {
            // Which of the two it was: the system woke the thread late, or
            // the thread's own work before had run past the block's time.
            log::warn!(
                "the audio thread woke more than a period late {by} time(s); {} block(s) skipped so far (the last time it was woken {:.1} ms after the time it asked for, and its work before had run {:.1} ms past that block's time)",
                self.stats.skipped.load(Ordering::Relaxed),
                self.ms(self.stats.late_slept.load(Ordering::Relaxed)),
                self.ms(self.stats.late_behind.load(Ordering::Relaxed))
            );
        }
        if let Some(by) = self.near_late.grown(self.stats.near_late.load(Ordering::Acquire)) {
            // No fault by itself: nothing was skipped. It is what a lone
            // glitch on a capture endpoint has beside it in the log.
            log::info!(
                "the audio thread woke more than half a period late, yet in its own period, {by} time(s) (the last time {:.1} ms after its time: woken {:.1} ms after the time it asked for, and its work before had run {:.1} ms past that block's time)",
                self.ms(self.stats.near_late_by.load(Ordering::Relaxed)),
                self.ms(self.stats.near_late_slept.load(Ordering::Relaxed)),
                self.ms(self.stats.near_late_behind.load(Ordering::Relaxed))
            );
        }
        self.log_block_times();
        if let Some(by) = self.long_work.grown(self.stats.long_work.load(Ordering::Relaxed)) {
            log::warn!(
                "the audio thread's work took longer than a period {by} time(s); the longest so far took {:.1} ms",
                self.ms(self.stats.longest_work.load(Ordering::Relaxed))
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
                // Stages kept for a strip or bus this change did not bring.
                self.ahead.clear();
            }
            AudioChange::EndpointUp { key, kind, mapping } => {
                let port = Arc::new(EndpointPort::new(kind, mapping, self.format).with_lead(self.capture_lead));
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
            AudioChange::CableUp { key, kind, device } => {
                self.cables.insert(key, (kind, device));
                self.sync_streams(false);
                self.rebuild();
            }
            AudioChange::EndpointDown { key } => {
                if self.cables.remove(&key).is_some() {
                    self.sync_streams(false);
                    self.rebuild();
                }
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

    fn stream_open(&self, target: Target) -> Option<bool> {
        Some(self.stream_counters(target).is_some())
    }

    fn housekeeping(&mut self) {
        self.revive();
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

    /// An endpoint's block made by hand: zeroed, page-aligned, with a
    /// running stream of the contract's buffer length.
    struct HandBlock(Vec<u64>);

    impl HandBlock {
        fn new() -> HandBlock {
            HandBlock(vec![0u64; EndpointLayout::LEN / 8])
        }

        fn mapping(&mut self) -> Mapping {
            Mapping { base: std::ptr::NonNull::new(self.0.as_mut_ptr() as *mut u8).unwrap(), len: EndpointLayout::LEN }
        }

        fn control(&self) -> &EndpointControl {
            // SAFETY: the block starts with the control page; all atomics.
            unsafe { &*(self.0.as_ptr() as *const EndpointControl) }
        }

        fn run(&self, run_qpc: i64) {
            let c = self.control();
            c.running.store(0, Ordering::Release);
            c.stream_run_qpc.store(run_qpc, Ordering::Release);
            c.buffer_frames.store(cachyq_vad_contract::BUFFER_FRAMES, Ordering::Release);
            c.run_generation.fetch_add(1, Ordering::AcqRel);
            c.running.store(1, Ordering::Release);
        }

        /// Frame `frame` of the stream: its own number on the left, as an
        /// integer sample.
        fn sample(&mut self, frame: u64) -> &mut i32 {
            let at = EndpointLayout::frame(frame, cachyq_vad_contract::BUFFER_FRAMES);
            // SAFETY: inside the block, aligned for a 32-bit sample.
            unsafe { &mut *((self.0.as_mut_ptr() as *mut u8).add(at) as *mut i32) }
        }
    }

    /// The frame number a sample written by `HandBlock::sample` reads as.
    fn frame_of(sample: f32) -> i64 {
        (f64::from(sample) * 2_147_483_648.0).round() as i64
    }

    #[test]
    fn win31_a_runs_position_stays_within_a_frame_of_the_drivers_over_10_000_blocks() {
        let (hz, epoch) = (3_579_545i64, 55_555i64);
        // A start that falls badly against the boundaries' rounding, and
        // some others.
        for start in [0i64, 1, 17, 7_919, 20_011, 33_333] {
            let mut block = HandBlock::new();
            let render = EndpointPort::new(EndpointKind::Render, block.mapping(), SampleFormat::Int32);
            let run_qpc = epoch + 5 * hz / 100 + start;
            block.run(run_qpc);
            let (mut scratch, mut left, mut right) = (vec![0f32; BLOCK * 2], vec![0f32; BLOCK], vec![0f32; BLOCK]);
            let (mut filled, mut last) = (0u64, None::<i64>);
            for n in 0..10_010u64 {
                let boundary = boundary_qpc(epoch, hz, n);
                let at = BlockTime { block: n, late: 0, epoch, hz, now: boundary };
                // The driver's own position at this boundary.
                let position = stream_position(boundary - run_qpc, hz);
                while filled < position + 2 {
                    *block.sample(filled) = filled as i32;
                    filled += 1;
                }
                render.read(&at, &mut scratch, &mut left, &mut right);
                if boundary >= run_qpc && position >= 482 {
                    let first = frame_of(left[0]);
                    assert!((first + 480 - position as i64).abs() <= 1, "block {n}: {first} + 480 against {position}");
                    if let Some(before) = last {
                        assert_eq!(first, before + 480, "start {start}, block {n}");
                    }
                    last = Some(first);
                }
            }
            assert!(last.is_some_and(|f| f > 4_700_000), "ten thousand blocks were read");
        }
    }

    #[test]
    fn a_streams_blocks_follow_each_other_at_any_counter_frequency() {
        // W7's finding 1: the classic counters that are no multiple of 100.
        for hz in [10_000_000i64, 24_000_000, 3_579_545, 14_318_180, 2_441_406] {
            let epoch = 987_654_321i64;
            for start in 0..400i64 {
                let mut block = HandBlock::new();
                let render = EndpointPort::new(EndpointKind::Render, block.mapping(), SampleFormat::Int32);
                let mut capture_block = HandBlock::new();
                let capture = EndpointPort::new(EndpointKind::Capture, capture_block.mapping(), SampleFormat::Int32);
                let run_qpc = epoch + 3 * hz / 100 + start * 7_919 % (hz / 50);
                block.run(run_qpc);
                capture_block.run(run_qpc);
                let (mut scratch, mut left, mut right) = (vec![0f32; BLOCK * 2], vec![0f32; BLOCK], vec![0f32; BLOCK]);
                let (mut filled, mut last, mut last_written) = (0u64, None::<i64>, None::<i64>);
                for n in 0..40u64 {
                    let boundary = boundary_qpc(epoch, hz, n);
                    let at = BlockTime { block: n, late: 0, epoch, hz, now: boundary };
                    // Windows has written everything behind the position.
                    let position = stream_position(boundary - run_qpc, hz);
                    while filled < position + 2 {
                        *block.sample(filled) = filled as i32;
                        filled += 1;
                    }
                    render.read(&at, &mut scratch, &mut left, &mut right);
                    if boundary >= run_qpc && position >= 482 {
                        let first = frame_of(left[0]);
                        assert_eq!(frame_of(left[BLOCK - 1]), first + 479, "{hz} Hz, start {start}, block {n}");
                        assert!((first + 480 - position as i64).abs() <= 1, "{hz} Hz: read {first} at position {position}");
                        if let Some(before) = last {
                            assert_eq!(first, before + 480, "{hz} Hz, start {start}, block {n}: a frame twice or skipped");
                        }
                        last = Some(first);
                    }
                    // The capture side: each block's frames follow the last.
                    let marks: Vec<f32> = (0..BLOCK).map(|i| (n * 480 + i as u64 + 1) as f32 / 2_147_483_648.0).collect();
                    capture.write(&at, &mut scratch, &marks, &marks);
                    if boundary >= run_qpc {
                        let first =
                            (0..2560u64).find(|f| *capture_block.sample(*f) as u64 == n * 480 + 1).map(|f| f as i64);
                        let first = first.expect("the block was written");
                        if let Some(before) = last_written {
                            assert_eq!(first, (before + 480) % 2560, "{hz} Hz, start {start}, block {n}: a hole or an overwrite");
                        }
                        last_written = Some(first);
                    }
                }
                assert!(last.is_some() && last_written.is_some());
            }
        }
    }

    #[test]
    fn the_capture_lead_changes_only_in_a_debug_build_on_a_test_machine() {
        // Chapter 70's UNKNOWN 11: the contract's one period is 480 frames.
        assert_eq!(capture_lead_frames(true, None, Some("1")), (480, None));
        assert_eq!(capture_lead_frames(true, Some(""), Some("1")), (480, None));
        // The override takes effect, in whole and in part periods.
        assert_eq!(capture_lead_frames(true, Some("0.5"), Some("1")), (240, None));
        assert_eq!(capture_lead_frames(true, Some("0"), Some("1")), (0, None));
        assert_eq!(capture_lead_frames(true, Some(" 2 "), Some("1")), (960, None));
        assert_eq!(capture_lead_frames(true, Some("3"), Some("1")), (1440, None));
        assert_eq!(capture_lead_frames(true, Some("0.25"), Some("1")), (120, None));
        // A release build ignores it, whatever else is set.
        for lead in ["0.5", "0", "2"] {
            let (frames, why) = capture_lead_frames(false, Some(lead), Some("1"));
            assert_eq!(frames, 480, "a release build with {lead}");
            assert!(why.is_some());
        }
        // So does a machine that is not marked as a test machine.
        for driver in [None, Some("0"), Some("yes")] {
            let (frames, why) = capture_lead_frames(true, Some("0.5"), driver);
            assert_eq!(frames, 480, "CACHYQ_TEST_DRIVER {driver:?}");
            assert!(why.is_some());
        }
        // And a value that is no lead at all.
        for lead in ["-1", "3.5", "half", "NaN", "inf", "1,5"] {
            let (frames, why) = capture_lead_frames(true, Some(lead), Some("1"));
            assert_eq!(frames, 480, "{lead}");
            assert!(why.is_some(), "{lead}");
        }
    }

    #[test]
    fn a_capture_block_is_written_its_lead_ahead_of_the_position() {
        let (epoch, hz) = (987_654_321i64, 10_000_000i64);
        for lead in [None, Some(0u64), Some(120), Some(240), Some(960), Some(1440)] {
            let mut block = HandBlock::new();
            let port = EndpointPort::new(EndpointKind::Capture, block.mapping(), SampleFormat::Int32);
            let port = match lead {
                Some(frames) => port.with_lead(frames),
                None => port,
            };
            // The stream runs from block 3's boundary on.
            let run_qpc = boundary_qpc(epoch, hz, 3);
            block.run(run_qpc);
            let mut scratch = vec![0f32; BLOCK * 2];
            for n in 3..12u64 {
                let boundary = boundary_qpc(epoch, hz, n);
                let at = BlockTime { block: n, late: 0, epoch, hz, now: boundary };
                let marks: Vec<f32> = (0..BLOCK).map(|i| (n * 480 + i as u64 + 1) as f32 / 2_147_483_648.0).collect();
                port.write(&at, &mut scratch, &marks, &marks);
                let position = stream_position(boundary - run_qpc, hz);
                let first = (0..2560u64).find(|f| *block.sample(*f) as u64 == n * 480 + 1).expect("the block was written");
                let want = (position + lead.unwrap_or(480)) % 2560;
                assert_eq!(first, want, "lead {lead:?}, block {n}, position {position}");
                // The whole block follows, round the buffer's end.
                assert_eq!(*block.sample(first + 479) as u64, n * 480 + 480, "lead {lead:?}, block {n}");
            }
        }
    }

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
