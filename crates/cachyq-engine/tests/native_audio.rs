//! The native backend's real-time path against the fakes (tier U): the
//! block clock, the mixing graph, the meters, the endpoints' packets, the
//! adaptive resampler and the device I/O threads (chapter 70 §1.6, §2.1,
//! §2.3, §2.4; chapter 90 §9.3: the engine part of WIN-09 and the engine
//! side of WIN-07). Runs with `--features native` on Linux and in every
//! test run on Windows.
//!
//! Time is the fake performance counter: nothing happens until a test lets
//! periods pass, and then everything happens in the counter's order. This
//! file also installs a counting allocator: any allocation or free made on
//! a thread that is marked real-time fails the test that owns the rig.

#![cfg(native_backend)]

mod fixtures;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use cachyq_engine::native::device::SampleType;
use cachyq_engine::native::fake::{FakeDeviceSpec, FakeSystem, Player, FAKE_PERIOD, FAKE_QPC_HZ};
use cachyq_engine::native::graph::{Engine, Probe, Stage, StageSlot};
use cachyq_engine::native::resample::MAX_ADJUST;
use cachyq_engine::native::rt;
use cachyq_engine::native::seams::{AudioChange, AudioLink, DriverPort, Flow, Role};
use cachyq_engine::native::spawn_with;
use cachyq_protocol::{BusId, BusState, EngineCommand, EngineEvent, Levels, StripKind, StripState, Target};
use cachyq_vad_contract::{CreateIn, EndpointKind, HelloIn, Name, SampleFormat, CONTRACT_VERSION, ENDPOINT_FORMAT};
use fixtures::{assert_close, bus, hardware_strip, routes, scratch, virtual_strip};

// ---------------------------------------------------------------------------
// The counting allocator
// ---------------------------------------------------------------------------

struct Counting;

/// Allocations, frees and reallocations made on real-time threads.
static REALTIME_ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

fn note() {
    if rt::on_realtime_thread() {
        REALTIME_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    }
}

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note();
        System.dealloc(ptr, layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        System.alloc_zeroed(layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        note();
        System.realloc(ptr, layout, size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

// ---------------------------------------------------------------------------
// The rig: a fake system, its driver, and the real audio side
// ---------------------------------------------------------------------------

const STRIP1: &str = "cachyq.strip.1";
const STRIP2: &str = "cachyq.strip.2";
const B1: &str = "cachyq.bus.b1";
const HOLD: &str = "cachyq.hold";
const MIC: &str = "{hw}.mic";
const SPEAKERS: &str = "{hw}.speakers";
const BLOCK: u64 = 480;

struct Rig {
    sys: FakeSystem,
    engine: Engine,
    probe: Probe,
    driver: Box<dyn DriverPort>,
    numbers: Vec<(String, u32)>,
    /// Where each endpoint's block is mapped.
    blocks: Vec<(String, usize)>,
}

impl Rig {
    fn new() -> Rig {
        Rig::with(ENDPOINT_FORMAT)
    }

    /// A rig whose driver offers `format` (the real one offers the
    /// contract's 32-bit integers).
    fn with(format: SampleFormat) -> Rig {
        let sys = FakeSystem::new();
        sys.set_format(format);
        let mut driver = sys.seams("/nonexistent").driver;
        driver.open().unwrap();
        let epoch = sys.clock_now() + FAKE_PERIOD;
        let hello = driver.hello(&HelloIn { contract_version: CONTRACT_VERSION, reserved: 0, epoch_qpc: epoch }).unwrap();
        assert_eq!(hello.format, format as u32);
        let mut engine = Engine::new(sys.block_clock(), Some(sys.stream_opener()));
        let probe = engine.probe();
        engine.send(AudioChange::Start { epoch_qpc: epoch, format });
        sys.await_waiters(1);
        Rig { sys, engine, probe, driver, numbers: Vec::new(), blocks: Vec::new() }
    }

    /// Creates and maps a driver endpoint and hands it to the audio side.
    fn endpoint(&mut self, kind: EndpointKind, key: &str) {
        let req = CreateIn { kind: kind as u32, key: Name::encode(key).unwrap(), name: Name::encode(key).unwrap() };
        let number = self.driver.create(&req).unwrap().endpoint;
        let mapping = self.driver.map(number).unwrap();
        self.numbers.push((key.to_owned(), number));
        self.blocks.push((key.to_owned(), mapping.base.as_ptr() as usize));
        self.engine.send(AudioChange::EndpointUp { key: key.to_owned(), kind, mapping });
    }

    /// The address of a live endpoint's block.
    fn driver_block(&self, key: &str) -> *const u8 {
        self.blocks.iter().rev().find(|(k, _)| k == key).expect("a mapped endpoint").1 as *const u8
    }

    /// Takes an endpoint away in the control thread's order: the audio side
    /// first, then the driver.
    fn remove_endpoint(&mut self, key: &str) {
        self.engine.send(AudioChange::EndpointDown { key: key.to_owned() });
        let at = self.numbers.iter().position(|(k, _)| k == key).unwrap();
        self.driver.remove(self.numbers.remove(at).1).unwrap();
    }

    fn mixer(&mut self, strips: &[StripState], buses: &[BusState]) {
        self.engine.send(AudioChange::Mixer { strips: strips.to_vec(), buses: buses.to_vec() });
    }

    /// Virtual strip 1 routed to B1 only, everything transparent (chapter
    /// 90 §9.2), with both endpoints.
    fn reference_chain(&mut self) -> (Vec<StripState>, Vec<BusState>) {
        self.endpoint(EndpointKind::Render, STRIP1);
        self.endpoint(EndpointKind::Capture, B1);
        let strips = vec![routed(virtual_strip(1, "System"), &[BusId::b(1)])];
        let buses = vec![bus(BusId::b(1), "Stream", None)];
        self.mixer(&strips, &buses);
        (strips, buses)
    }

    /// The meters over the next `periods`, after throwing away what was
    /// measured before.
    fn levels_over(&mut self, periods: u64) -> (Vec<Levels>, Vec<Levels>) {
        self.engine.drain_meters();
        self.sys.run_periods(periods);
        self.engine.drain_meters()
    }

    /// Runs the audio side's housekeeping until `done` says so: an open
    /// that it begins is taken in by a later call.
    #[track_caller]
    fn housekeep_until(&mut self, what: &str, done: impl Fn(&Rig) -> bool) {
        let began = Instant::now();
        loop {
            self.engine.housekeeping();
            if done(self) {
                return;
            }
            assert!(began.elapsed() < Duration::from_secs(10), "waited 10 s for {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// The counter value of the boundary the fake driver served last.
    fn last_boundary_qpc(&self) -> i64 {
        self.sys.boundary_qpc(self.sys.next_boundary() - 1)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.engine.send(AudioChange::Stop);
        if !std::thread::panicking() {
            assert_eq!(
                REALTIME_ALLOCATIONS.load(Ordering::Relaxed),
                0,
                "a real-time thread allocated or freed memory"
            );
        }
    }
}

fn routed(mut strip: StripState, to: &[BusId]) -> StripState {
    strip.routes = routes(&to.iter().map(|b| (*b, true)).collect::<Vec<_>>());
    strip
}

fn left(samples: &[f32]) -> Vec<f32> {
    samples.chunks_exact(2).map(|p| p[0]).collect()
}

fn right(samples: &[f32]) -> Vec<f32> {
    samples.chunks_exact(2).map(|p| p[1]).collect()
}

fn peak_db(samples: &[f32]) -> f64 {
    20.0 * f64::from(samples.iter().fold(0f32, |m, s| m.max(s.abs()))).log10()
}

fn rms_db(samples: &[f32]) -> f64 {
    let mean = samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len().max(1) as f64;
    10.0 * mean.log10()
}

/// The longest run of exact zeros, in samples.
fn longest_silence(samples: &[f32]) -> usize {
    let (mut longest, mut run) = (0, 0);
    for s in samples {
        run = if *s == 0.0 { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

/// The largest step between consecutive samples.
fn largest_step(samples: &[f32]) -> f32 {
    samples.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[track_caller]
fn assert_levels(levels: Levels, peak: f64, rms: f64, tolerance: f64, what: &str) {
    assert_close(f64::from(levels[0]), peak, tolerance, &format!("{what}: peak left"));
    assert_close(f64::from(levels[1]), peak, tolerance, &format!("{what}: peak right"));
    assert_close(f64::from(levels[2]), rms, tolerance, &format!("{what}: RMS left"));
    assert_close(f64::from(levels[3]), rms, tolerance, &format!("{what}: RMS right"));
}

const SILENT: Levels = [-90.0; 4];

/// A program that plays one full-scale sample, on both channels, at frame
/// `frame` of its period `period`, and silence otherwise.
fn impulse(period: u64, frame: usize) -> Player {
    Box::new(move |p, out| {
        out.fill(0.0);
        if p == period {
            out[frame * 2] = 1.0;
            out[frame * 2 + 1] = 1.0;
        }
    })
}

// ---------------------------------------------------------------------------
// WIN-09, the engine part: levels and latency
// ---------------------------------------------------------------------------

#[test]
fn win09_the_reference_chain_keeps_levels_and_adds_two_periods() {
    let mut rig = Rig::new();
    rig.reference_chain();
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    let recording_from = rig.sys.next_boundary();
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(20);
    let skip = rig.sys.recorded(B1).len();

    // Levels over 500 ms, at the meters and at the recorder.
    let (strips, buses) = rig.levels_over(50);
    assert_levels(strips[0], -6.021, -9.031, 0.02, "strip 1");
    assert_levels(buses[0], -6.021, -9.031, 0.02, "B1");
    let tape = rig.sys.recorded(B1)[skip..].to_vec();
    assert_eq!(tape.len(), 50 * 960);
    for (side, channel) in [("left", left(&tape)), ("right", right(&tape))] {
        assert_close(peak_db(&channel), -6.021, 0.02, &format!("recorder peak {side}"));
        assert_close(rms_db(&channel), -9.031, 0.02, &format!("recorder RMS {side}"));
        // WIN-10's glitch rule holds for the fake run too.
        assert!(largest_step(&channel) <= 0.066, "a step of {} on the {side}", largest_step(&channel));
        assert!(longest_silence(&channel) < 48);
    }
    println!(
        "WIN-09 levels (limits -6.02 / -9.03 dBFS, +-1.5 dB): strip 1 {:?}, B1 {:?}, recorder peak {:.3} RMS {:.3}",
        strips[0],
        buses[0],
        peak_db(&left(&tape)),
        rms_db(&left(&tape))
    );

    // Latency: one sample in, found again at the recorder.
    rig.sys.stop_stream(STRIP1);
    rig.sys.run_periods(3);
    let playing_from = rig.sys.next_boundary();
    assert!(rig.sys.play(STRIP1, impulse(3, 100)));
    rig.sys.run_periods(12);
    let heard = left(&rig.sys.recorded(B1));
    let hits: Vec<usize> = heard.iter().enumerate().filter(|(_, s)| **s > 0.5).map(|(i, _)| i).collect();
    assert_eq!(hits.len(), 1, "the impulse arrives once");
    let written_at = (playing_from + 3) * BLOCK + 100;
    let arrived_at = recording_from * BLOCK + hits[0] as u64;
    let latency = arrived_at - written_at;
    // One period behind the render position, one ahead of the capture one.
    println!("WIN-09 latency inside the engine: {latency} frames (limit 960)");
    assert_eq!(latency, 960);
    assert_eq!(heard[hits[0]], 1.0, "and at full level");
    assert_eq!(rig.sys.counters(STRIP1).unwrap().missed_periods, 0);
    assert_eq!(rig.sys.counters(B1).unwrap().free_runs, 0);
    assert_eq!(rig.probe.late_blocks(), 0);
}

#[test]
fn a_stream_may_start_at_any_moment_and_the_latency_is_the_same() {
    // Quarter periods on the fake counter: 120 frames each.
    let quarter = FAKE_PERIOD / 4;
    for (play_shift, record_shift, lead) in [(0, 0, 480), (1, 0, 480), (0, 3, 480), (2, 1, 480), (3, 3, 46), (1, 2, 0)] {
        let mut rig = Rig::new();
        rig.reference_chain();
        rig.sys.set_write_lead(STRIP1, lead);
        rig.sys.run_periods(2);
        rig.sys.run_until(rig.sys.clock_now() + record_shift * quarter);
        let recording_from = rig.sys.clock_now();
        assert!(rig.sys.record(B1));
        rig.sys.run_periods(2);
        rig.sys.run_until(rig.sys.clock_now() + play_shift * quarter);
        let playing_from = rig.sys.clock_now();
        assert!(rig.sys.play(STRIP1, impulse(2, 7)));
        rig.sys.run_periods(10);
        let heard = left(&rig.sys.recorded(B1));
        let hits: Vec<usize> = heard.iter().enumerate().filter(|(_, s)| **s > 0.5).map(|(i, _)| i).collect();
        assert_eq!(hits.len(), 1, "the impulse arrives once (shifts {play_shift}/{record_shift})");
        // Both streams count frames from their own start.
        let frames_between = (recording_from - playing_from) * 48_000 / FAKE_QPC_HZ;
        let latency = frames_between + hits[0] as i64 - (2 * 480 + 7);
        assert_eq!(latency, 960, "shifts {play_shift}/{record_shift}, written {lead} frames ahead");
        assert_eq!(rig.sys.counters(B1).unwrap().missed_periods, 0);
    }
}

#[test]
fn a_period_that_wraps_round_the_buffers_end_is_whole() {
    let mut rig = Rig::new();
    rig.reference_chain();
    rig.sys.run_periods(2);
    // Started 100 frames off the grid, so every sixth period or so wraps.
    rig.sys.run_until(rig.sys.clock_now() + FAKE_PERIOD * 100 / 480);
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    rig.sys.run_until(rig.sys.clock_now() + FAKE_PERIOD * 77 / 480);
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(60);
    let tape = left(&rig.sys.recorded(B1));
    // After the first periods the tone is whole across every wrap.
    let tone = &tape[4 * 480..];
    assert!(tone.len() >= 50 * 480);
    assert_close(peak_db(tone), -6.021, 0.02, "peak");
    assert_close(rms_db(tone), -9.031, 0.05, "RMS");
    assert!(largest_step(tone) <= 0.066, "a step of {}", largest_step(tone));
    assert!(longest_silence(tone) < 48);
}

// ---------------------------------------------------------------------------
// WIN-07, the engine side: a stalled audio thread
// ---------------------------------------------------------------------------

#[test]
fn win07_a_stalled_audio_thread_costs_silence_and_recovers() {
    let mut rig = Rig::new();
    rig.reference_chain();
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(30);
    let before = rig.sys.recorded(B1).len();
    assert_eq!(rig.sys.counters(STRIP1).unwrap().free_runs, 0);
    assert_eq!(rig.sys.counters(STRIP1).unwrap().missed_periods, 0);

    // The thread stands still for 200 ms at its next wake-up.
    rig.probe.stall(20 * FAKE_PERIOD);
    rig.sys.run_periods(60);

    let strip = rig.sys.counters(STRIP1).unwrap();
    assert_eq!(strip.free_runs, 1, "the driver free-ran once on strip 1's endpoint");
    assert_eq!(rig.sys.counters(B1).unwrap().free_runs, 1);
    // The driver counts a missed period until it free-runs, three periods
    // in, and one more for the late block when the thread comes back.
    println!("WIN-07 missed periods: strip 1 {}, B1 {}", strip.missed_periods, rig.sys.counters(B1).unwrap().missed_periods);
    assert!((1..=4).contains(&strip.missed_periods), "missed {}", strip.missed_periods);
    assert_eq!(rig.probe.late_blocks(), 1);
    assert_eq!(rig.probe.skipped_blocks(), 19, "two blocks back to back, the rest skipped");

    let tape = left(&rig.sys.recorded(B1)[before..]);
    let gap = longest_silence(&tape);
    println!("WIN-07 silence at the recorder: {} ms (limit 200 ms + 2 periods)", gap as f64 / 48.0);
    assert!(gap >= 18 * 480, "the stall is heard as silence: {gap} frames");
    assert!(gap <= (20 + 2) * 480, "silence for {gap} frames");
    // Then the tone again, whole, to the end.
    let tail = &tape[tape.len() - 20 * 480..];
    assert_close(peak_db(tail), -6.021, 0.02, "tone after the stall");
    assert_close(rms_db(tail), -9.031, 0.02, "tone after the stall");
    assert!(longest_silence(tail) < 48);

    // And it stays recovered.
    rig.sys.run_periods(100);
    assert_eq!(rig.sys.counters(STRIP1).unwrap().free_runs, 1);
    assert_eq!(rig.sys.counters(STRIP1).unwrap().missed_periods, strip.missed_periods);
    assert_eq!(rig.probe.late_blocks(), 1);
}

// ---------------------------------------------------------------------------
// The block clock and the late-block rule (chapter 70 §2.4)
// ---------------------------------------------------------------------------

#[test]
fn blocks_are_due_at_absolute_times_and_a_late_thread_runs_at_most_two() {
    let mut rig = Rig::new();
    rig.endpoint(EndpointKind::Render, HOLD);
    let progress = |rig: &Rig| rig.sys.engine_progress(HOLD).unwrap();

    // On time: one block per period, each stamped at its own boundary.
    rig.sys.run_periods(5);
    assert_eq!(rig.probe.blocks(), 5);
    assert_eq!(progress(&rig), (5 * BLOCK, rig.sys.boundary_qpc(4)));

    // Woken half a period late: the block runs at once, and the next one
    // comes at its own time, not a period after the late one.
    rig.probe.stall(FAKE_PERIOD / 2);
    rig.sys.run_periods(1);
    assert_eq!(rig.probe.blocks(), 5, "still standing");
    rig.sys.run_until(rig.sys.boundary_qpc(5) + FAKE_PERIOD / 2);
    assert_eq!(rig.probe.blocks(), 6);
    assert_eq!(progress(&rig), (6 * BLOCK, rig.sys.boundary_qpc(5) + FAKE_PERIOD / 2));
    rig.sys.run_periods(1);
    assert_eq!(progress(&rig), (7 * BLOCK, rig.sys.boundary_qpc(6)));
    assert_eq!((rig.probe.late_blocks(), rig.probe.skipped_blocks()), (0, 0));

    // Woken a period and a half late: two blocks back to back, none
    // skipped, one late wake-up counted.
    rig.probe.stall(3 * FAKE_PERIOD / 2);
    rig.sys.run_periods(2);
    assert_eq!(rig.probe.blocks(), 7);
    rig.sys.run_until(rig.sys.boundary_qpc(8) + FAKE_PERIOD / 2);
    assert_eq!(rig.probe.blocks(), 9);
    assert_eq!(progress(&rig).0, 9 * BLOCK);
    assert_eq!((rig.probe.late_blocks(), rig.probe.skipped_blocks()), (1, 0));
    rig.sys.run_periods(1);
    assert_eq!(progress(&rig), (10 * BLOCK, rig.sys.boundary_qpc(9)));

    // Woken five and a half periods late: still two blocks, four skipped.
    rig.probe.stall(11 * FAKE_PERIOD / 2);
    rig.sys.run_periods(6);
    assert_eq!(rig.probe.blocks(), 10);
    rig.sys.run_until(rig.sys.boundary_qpc(15) + FAKE_PERIOD / 2);
    assert_eq!(rig.probe.blocks(), 12);
    assert_eq!(progress(&rig).0, 16 * BLOCK);
    assert_eq!((rig.probe.late_blocks(), rig.probe.skipped_blocks()), (2, 4));

    // Afterwards the clock is where it always was: no drift from any of it.
    rig.sys.run_periods(1_000);
    assert_eq!(progress(&rig), (1_016 * BLOCK, rig.sys.boundary_qpc(1_015)));
    assert_eq!(rig.probe.blocks(), 1_012);
    assert_eq!((rig.probe.late_blocks(), rig.probe.skipped_blocks()), (2, 4));
}

#[test]
fn a_wake_up_late_within_its_own_period_is_counted_apart() {
    // Nothing is skipped for it and WIN-10 counts no late block, but a
    // capture endpoint's reader may have been at the block's frames first:
    // a lone glitch there needs a line of the app's beside it (the line
    // itself is looked for in native_clap.rs, which keeps the log).
    let mut rig = Rig::new();
    rig.endpoint(EndpointKind::Render, HOLD);
    rig.sys.run_periods(5);

    // Exactly half a period is not more than half.
    rig.probe.stall(FAKE_PERIOD / 2);
    rig.sys.run_periods(1);
    rig.sys.run_until(rig.sys.boundary_qpc(5) + FAKE_PERIOD / 2);
    rig.sys.run_periods(1);
    assert_eq!((rig.probe.blocks(), rig.probe.near_late_wakes(), rig.probe.half_late_wakes()), (7, 0, 0));

    rig.probe.stall(3 * FAKE_PERIOD / 4);
    rig.sys.run_periods(1);
    rig.sys.run_until(rig.sys.boundary_qpc(7) + 3 * FAKE_PERIOD / 4);
    rig.sys.run_periods(1);
    assert_eq!((rig.probe.blocks(), rig.probe.near_late_wakes(), rig.probe.half_late_wakes()), (9, 1, 1));
    assert_eq!((rig.probe.late_blocks(), rig.probe.skipped_blocks()), (0, 0));

    // More than a period late is the other count, and the other line.
    rig.probe.stall(3 * FAKE_PERIOD / 2);
    rig.sys.run_periods(2);
    rig.sys.run_until(rig.sys.boundary_qpc(11) + FAKE_PERIOD / 2);
    assert_eq!((rig.probe.near_late_wakes(), rig.probe.half_late_wakes(), rig.probe.late_blocks()), (1, 2, 1));
}

#[test]
fn a_block_more_than_a_period_late_does_no_endpoint_work() {
    // Chapter 70 §2.4: of the two blocks a late thread runs back to back,
    // the older reads silence from virtual strips and writes no B bus.
    let mut rig = Rig::new();
    rig.reference_chain();
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(10);

    // Woken a period and a tenth late.
    rig.probe.stall(11 * FAKE_PERIOD / 10);
    let (strips, _) = rig.levels_over(4);
    assert_eq!((rig.probe.late_blocks(), rig.probe.skipped_blocks()), (1, 0));
    // Four blocks ran in those periods and the late one was silent: three
    // quarters of the power, the same peak.
    assert_close(f64::from(strips[0][2]), -9.031 - 1.249, 0.02, "strip 1's RMS with one silent block");
    assert_close(f64::from(strips[0][0]), -6.021, 0.02, "its peak");
    rig.sys.run_periods(6);

    // The recorder loses one period: the late block's, which was to carry
    // the period that block did not read.
    let tape = left(&rig.sys.recorded(B1));
    let silent: Vec<usize> = (10 * 480..tape.len()).filter(|i| tape[*i] == 0.0 && tape[*i - 1] == 0.0).collect();
    let (first, last) = (silent[0] - 1, silent[silent.len() - 1]);
    assert_eq!(last - first + 1, silent.len() + 1, "one gap");
    assert!((479..=482).contains(&(last - first + 1)), "a gap of {} frames", last - first + 1);
    // Either side of the gap the tone is the one played, two periods on:
    // nothing was read twice or from the wrong place.
    for i in (4 * 480..first).chain(last + 1..tape.len()) {
        let played = 0.5 * (std::f64::consts::TAU * 1000.0 * (i - 960) as f64 / 48_000.0).sin();
        assert!((f64::from(tape[i]) - played).abs() < 1e-6, "frame {i}: {} for {played}", tape[i]);
    }
    assert_eq!(rig.sys.counters(B1).unwrap().missed_periods, 1);
    assert_eq!(rig.sys.counters(B1).unwrap().free_runs, 0);
}

/// A stage that makes the fake counter stand for work that takes time: at
/// its next block it moves the counter on by what `takes` holds.
struct Slow {
    sys: FakeSystem,
    takes: Arc<AtomicI64>,
}

impl Stage for Slow {
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {
        let ticks = self.takes.swap(0, Ordering::AcqRel);
        if ticks > 0 {
            self.sys.advance_clock(ticks);
        }
    }
}

#[test]
fn a_late_wake_up_is_told_apart_from_work_that_ran_long() {
    // What WIN-10's "no late block" is judged by has two causes that look
    // the same in the counts: the system woke the thread late, or the
    // thread's own work ran past the next block's time.
    let mut rig = Rig::new();
    rig.mixer(&[virtual_strip(1, "System")], &[]);
    let takes = Arc::new(AtomicI64::new(0));
    assert!(rig.engine.set_stage(Target::Strip(1), StageSlot::Gate, Some(Box::new(Slow { sys: rig.sys.clone(), takes: takes.clone() }))));
    rig.sys.run_periods(5);
    assert_eq!(rig.probe.blocks(), 5);
    assert_eq!((rig.probe.latest_wake(), rig.probe.half_late_wakes()), (0, 0));
    assert_eq!(rig.probe.long_work(), (0, 0));

    // Block 5 takes two and a half periods. The thread then finds itself a
    // period and a half past block 6's time without having slept at all.
    takes.store(5 * FAKE_PERIOD / 2, Ordering::Release);
    rig.sys.run_periods(1);
    assert_eq!(rig.probe.long_work(), (1, 5 * FAKE_PERIOD / 2), "one piece of work longer than a period");
    assert_eq!((rig.probe.late_blocks(), rig.probe.skipped_blocks()), (1, 0));
    assert_eq!(rig.probe.last_late_wake(), (0, 3 * FAKE_PERIOD / 2), "not woken late: the work before ran long");
    assert_eq!((rig.probe.latest_wake(), rig.probe.half_late_wakes()), (3 * FAKE_PERIOD / 2, 1));
    assert_eq!(rig.probe.blocks(), 8, "blocks 6 and 7 back to back");

    // Woken a period and a half late with nothing run long: the other cause.
    rig.probe.stall(3 * FAKE_PERIOD / 2);
    rig.sys.run_until(rig.sys.boundary_qpc(10));
    assert_eq!((rig.probe.late_blocks(), rig.probe.skipped_blocks()), (2, 0));
    assert_eq!(rig.probe.last_late_wake(), (3 * FAKE_PERIOD / 2, 0), "woken late, nothing ran long");
    assert_eq!(rig.probe.long_work(), (1, 5 * FAKE_PERIOD / 2));
    assert_eq!(rig.probe.half_late_wakes(), 2);

    // A wake-up six tenths of a period late is no late block, but counted.
    rig.probe.stall(6 * FAKE_PERIOD / 10);
    rig.sys.run_until(rig.sys.boundary_qpc(12));
    assert_eq!(rig.probe.late_blocks(), 2);
    assert_eq!(rig.probe.half_late_wakes(), 3);
    assert_eq!(rig.probe.latest_wake(), 3 * FAKE_PERIOD / 2);
}

#[test]
fn a_strip_added_renamed_and_removed_costs_a_playing_strip_nothing() {
    // WIN-10's cycle, as the control thread sends it: the new endpoint and
    // then the mixer with the strip; the rename as a removal and a new
    // endpoint of the same key; the removal as endpoint first, mixer after.
    // Through all of it strip 1's tone reaches B1's recorder whole, and no
    // endpoint is missed a period.
    const ADDED: &str = "cachyq.strip.7";
    let mut rig = Rig::new();
    let (strips, buses) = rig.reference_chain();
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(20);
    let before = rig.sys.recorded(B1).len();

    for cycle in 0..25u64 {
        // The changes arrive at any moment between two blocks.
        let part = |rig: &Rig, n: u64| rig.sys.run_until(rig.last_boundary_qpc() + ((cycle * 37 + n * 101) % 240) as i64 * FAKE_PERIOD / 240);
        part(&rig, 0);
        rig.endpoint(EndpointKind::Render, ADDED);
        let mut with = strips.clone();
        with.push(routed(virtual_strip(7, "Virtual 6"), &[BusId::b(1)]));
        rig.mixer(&with, &buses);
        let (stage, _) = scale(1.0);
        assert!(rig.engine.set_stage(Target::Strip(7), StageSlot::Gate, stage));
        // Windows opens a stream on an endpoint that appears.
        assert!(rig.sys.start_stream(ADDED));
        rig.sys.run_periods(1 + cycle % 4);

        part(&rig, 1);
        rig.remove_endpoint(ADDED);
        rig.endpoint(EndpointKind::Render, ADDED);
        with[1].label = format!("Soak {cycle}");
        rig.mixer(&with, &buses);
        rig.sys.run_periods(1 + cycle % 3);

        part(&rig, 2);
        rig.remove_endpoint(ADDED);
        rig.mixer(&strips, &buses);
        rig.sys.run_periods(1 + cycle % 5);
        rig.engine.housekeeping();
    }
    rig.sys.run_periods(10);

    assert_eq!((rig.probe.late_blocks(), rig.probe.skipped_blocks()), (0, 0));
    assert_eq!(rig.probe.long_work().0, 0);
    for key in [STRIP1, B1] {
        let counters = rig.sys.counters(key).unwrap();
        assert_eq!((counters.missed_periods, counters.free_runs), (0, 0), "{key}");
    }
    let tape = left(&rig.sys.recorded(B1)[before..]);
    assert!(tape.len() >= 100 * 480, "{} frames recorded", tape.len());
    assert!(longest_silence(&tape) < 48, "a run of {} zero frames", longest_silence(&tape));
    // A 1 kHz sine at 0.5 never steps more than 0.066 (WIN-10's limit is 0.1).
    assert!(largest_step(&tape) < 0.066, "a step of {}", largest_step(&tape));
    assert_close(peak_db(&tape), -6.021, 0.02, "the tone's peak through 25 cycles");
    assert_close(rms_db(&tape), -9.031, 0.02, "the tone's RMS through 25 cycles");
}

// ---------------------------------------------------------------------------
// The block: volume, mute, solo, routes, summing, meters
// ---------------------------------------------------------------------------

#[test]
fn strips_sum_into_buses_linearly_after_volume_and_effective_mute() {
    let mut rig = Rig::new();
    rig.endpoint(EndpointKind::Render, STRIP1);
    rig.endpoint(EndpointKind::Render, STRIP2);
    rig.endpoint(EndpointKind::Capture, B1);
    let (b1, b2) = (BusId::b(1), BusId::b(2));
    let mut strips =
        vec![routed(virtual_strip(1, "System"), &[b1]), routed(virtual_strip(2, "Music"), &[b1])];
    let mut buses = vec![bus(b1, "Stream", None), bus(b2, "Aux", None)];
    rig.mixer(&strips, &buses);
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    assert!(rig.sys.play_sine(STRIP2, 1000.0, 0.5));
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(5);

    // Two equal sines in phase: +6 dB at the bus, no headroom scaling.
    let (s, b) = rig.levels_over(10);
    assert_eq!((s.len(), b.len()), (2, 2));
    assert_levels(s[0], -6.021, -9.031, 0.02, "strip 1");
    assert_levels(s[1], -6.021, -9.031, 0.02, "strip 2");
    assert_levels(b[0], 0.0, -3.010, 0.02, "B1");
    assert_eq!(b[1], SILENT, "nothing is routed to B2");

    // A muted strip meters silence and leaves the bus.
    strips[1].mute = true;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    let (s, b) = rig.levels_over(10);
    assert_eq!(s[1], SILENT);
    assert_levels(b[0], -6.021, -9.031, 0.02, "B1 with strip 2 muted");

    // Solo mutes the others in effect; it never touches a bus.
    strips[1].mute = false;
    strips[1].solo = true;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    let (s, b) = rig.levels_over(10);
    assert_eq!(s[0], SILENT, "strip 1 is muted in effect");
    assert_levels(s[1], -6.021, -9.031, 0.02, "the soloed strip");
    assert_levels(b[0], -6.021, -9.031, 0.02, "B1 under solo");

    // The fader: -20 dB; at or below -71 dB it is exact silence.
    strips[1].solo = false;
    strips[1].routes = routes(&[(b1, false), (b2, true)]);
    strips[0].gain_db = -20.0;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    let (s, b) = rig.levels_over(10);
    assert_levels(s[0], -26.021, -29.031, 0.02, "strip 1 at -20 dB");
    assert_levels(b[0], -26.021, -29.031, 0.02, "B1");
    assert_levels(b[1], -6.021, -9.031, 0.02, "B2 has strip 2 now");
    strips[0].gain_db = -71.0;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    assert_eq!(rig.levels_over(10).0[0], SILENT);

    // The bus: volume, then mute.
    strips[0].gain_db = 0.0;
    buses[0].gain_db = 6.0;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    let (s, b) = rig.levels_over(10);
    assert_levels(s[0], -6.021, -9.031, 0.02, "strip 1");
    assert_levels(b[0], -0.021, -3.031, 0.02, "B1 at +6 dB");
    let skip = rig.sys.recorded(B1).len();
    rig.sys.run_periods(5);
    assert_close(peak_db(&left(&rig.sys.recorded(B1)[skip..])), -0.021, 0.02, "the recorder hears the bus volume");
    buses[0].mute = true;
    rig.mixer(&strips, &buses);
    // The ramp's block, and the period the engine writes ahead.
    rig.sys.run_periods(3);
    let skip = rig.sys.recorded(B1).len();
    let (s, b) = rig.levels_over(10);
    assert_levels(s[0], -6.021, -9.031, 0.02, "a bus mute does not reach the strip");
    assert_eq!(b[0], SILENT);
    assert!(rig.sys.recorded(B1)[skip..].iter().all(|s| *s == 0.0));

    // Removing a strip removes its meter at the same place.
    strips.remove(0);
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    let (s, b) = rig.levels_over(10);
    assert_eq!(s.len(), 1);
    assert_levels(s[0], -6.021, -9.031, 0.02, "strip 2, now first");
    assert_levels(b[1], -6.021, -9.031, 0.02, "B2");
}

#[test]
fn a_volume_change_is_a_ramp_not_a_step() {
    let mut rig = Rig::new();
    let (mut strips, buses) = rig.reference_chain();
    // A constant, so every change in the output is the gain's.
    assert!(rig.sys.play(STRIP1, Box::new(|_, out| out.fill(0.5))));
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(5);
    let skip = rig.sys.recorded(B1).len();
    strips[0].mute = true;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(4);
    let tape = left(&rig.sys.recorded(B1)[skip..]);
    assert_eq!(tape[0], 0.5);
    assert_eq!(*tape.last().unwrap(), 0.0);
    assert!(largest_step(&tape) < 0.5 / 400.0, "the mute steps by {}", largest_step(&tape));
    assert!(tape.windows(2).all(|w| w[1] <= w[0]), "and only ever falls");
}

#[test]
fn a_transient_shows_in_exactly_one_meter_frame() {
    let mut rig = Rig::new();
    rig.reference_chain();
    assert!(rig.sys.play(STRIP1, impulse(4, 10)));
    let mut frames = Vec::new();
    for _ in 0..10 {
        rig.sys.run_periods(1);
        frames.push(rig.engine.drain_meters().0[0]);
    }
    let loud: Vec<&Levels> = frames.iter().filter(|l| l[0] > -80.0).collect();
    assert_eq!(loud.len(), 1, "{frames:?}");
    assert_close(f64::from(loud[0][0]), 0.0, 0.001, "its peak");
    // One sample at 1.0 among 480: mean square 1/480.
    assert_close(f64::from(loud[0][2]), -26.812, 0.01, "its RMS");
    // A drain with nothing measured reads the floor.
    assert_eq!(rig.engine.drain_meters().0[0], SILENT);
}

// ---------------------------------------------------------------------------
// The stage slots (W4 fills them with the CLAP stages)
// ---------------------------------------------------------------------------

/// Notes the loudest sample it was given, then scales the block.
struct Scale {
    by: f32,
    saw: Arc<AtomicU32>,
}

impl Stage for Scale {
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let peak = left.iter().chain(right.iter()).fold(0f32, |m, s| m.max(s.abs()));
        self.saw.fetch_max(peak.to_bits(), Ordering::Relaxed);
        left.iter_mut().chain(right.iter_mut()).for_each(|s| *s *= self.by);
    }
}

fn scale(by: f32) -> (Option<Box<dyn Stage>>, Arc<AtomicU32>) {
    let saw = Arc::new(AtomicU32::new(0));
    (Some(Box::new(Scale { by, saw: saw.clone() })), saw)
}

fn seen(saw: &AtomicU32) -> f64 {
    f64::from(f32::from_bits(saw.swap(0, Ordering::Relaxed)))
}

#[test]
fn stages_run_in_place_in_their_order_between_volume_and_meter() {
    let mut rig = Rig::new();
    let (mut strips, mut buses) = rig.reference_chain();
    strips[0].gain_db = -6.0206;
    buses[0].gain_db = -6.0206;
    rig.mixer(&strips, &buses);
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    assert!(rig.sys.record(B1));
    let (strip, b1) = (Target::Strip(1), Target::Bus(BusId::b(1)));

    // Empty slots pass audio through.
    rig.sys.run_periods(3);
    let (s, b) = rig.levels_over(10);
    assert_levels(s[0], -12.041, -15.051, 0.02, "strip, no stages");
    assert_levels(b[0], -18.062, -21.072, 0.02, "bus, no stages");

    let (gate, gate_saw) = scale(4.0);
    let (eq, eq_saw) = scale(0.5);
    let (limiter, limiter_saw) = scale(0.5);
    assert!(rig.engine.set_stage(strip, StageSlot::Gate, gate));
    assert!(rig.engine.set_stage(strip, StageSlot::Equaliser, eq));
    assert!(rig.engine.set_stage(b1, StageSlot::Limiter, limiter));
    assert!(!rig.engine.set_stage(strip, StageSlot::Limiter, None), "a strip has no limiter slot");
    assert!(!rig.engine.set_stage(b1, StageSlot::Gate, None));
    assert!(!rig.engine.set_stage(Target::Strip(9), StageSlot::Gate, None), "no such strip");
    rig.sys.run_periods(3);
    for saw in [&gate_saw, &eq_saw, &limiter_saw] {
        seen(saw);
    }
    let (s, b) = rig.levels_over(10);
    // The gate sees the signal after the fader; the equaliser after the gate.
    assert_close(seen(&gate_saw), 0.25, 0.001, "the gate's input");
    assert_close(seen(&eq_saw), 1.0, 0.004, "the equaliser's input");
    // The strip's meter is after its last stage: 0.25 x 4 x 0.5.
    assert_levels(s[0], -6.021, -9.031, 0.02, "strip, with stages");
    // The limiter sees the bus after its fader; the bus meter is after it.
    assert_close(seen(&limiter_saw), 0.25, 0.001, "the limiter's input");
    assert_levels(b[0], -18.062, -21.072, 0.02, "bus, with its limiter");
    let skip = rig.sys.recorded(B1).len();
    rig.sys.run_periods(5);
    assert_close(peak_db(&left(&rig.sys.recorded(B1)[skip..])), -18.062, 0.02, "the recorder is after the limiter");

    // Emptying the slots brings the pass-through back.
    assert!(rig.engine.set_stage(strip, StageSlot::Gate, None));
    assert!(rig.engine.set_stage(strip, StageSlot::Equaliser, None));
    assert!(rig.engine.set_stage(b1, StageSlot::Limiter, None));
    rig.sys.run_periods(3);
    let (s, b) = rig.levels_over(10);
    assert_levels(s[0], -12.041, -15.051, 0.02, "strip, stages removed");
    assert_levels(b[0], -18.062, -21.072, 0.02, "bus, limiter removed");
    // The stages were handed back and freed here, not on the audio thread.
    rig.engine.housekeeping();
    assert_eq!(Arc::strong_count(&gate_saw), 1);
    assert_eq!(Arc::strong_count(&limiter_saw), 1);
}

/// What a [`Leaver`] saw, kept by the test.
#[derive(Default)]
struct Left {
    blocks: AtomicU32,
    retired_on_audio_thread: AtomicU32,
    retired_elsewhere: AtomicU32,
    /// Blocks it was given after it had been retired.
    run_after_retiring: AtomicU32,
    freed: AtomicU32,
    freed_off_the_control_thread: AtomicU32,
}

impl Left {
    fn retired(&self) -> (u32, u32) {
        (self.retired_on_audio_thread.load(Ordering::Relaxed), self.retired_elsewhere.load(Ordering::Relaxed))
    }
}

/// A stage that notes where it is retired and where it is freed.
struct Leaver {
    left: Arc<Left>,
    retired: bool,
    control: ThreadId,
}

impl Stage for Leaver {
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {
        self.left.blocks.fetch_add(1, Ordering::Relaxed);
        if self.retired {
            self.left.run_after_retiring.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn retire(&mut self) {
        self.retired = true;
        let on_audio = rt::on_realtime_thread();
        let count = if on_audio { &self.left.retired_on_audio_thread } else { &self.left.retired_elsewhere };
        count.fetch_add(1, Ordering::Relaxed);
    }
}

impl Drop for Leaver {
    fn drop(&mut self) {
        self.left.freed.fetch_add(1, Ordering::Relaxed);
        if thread::current().id() != self.control {
            self.left.freed_off_the_control_thread.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn leaver() -> (Option<Box<dyn Stage>>, Arc<Left>) {
    let left = Arc::new(Left::default());
    (Some(Box::new(Leaver { left: left.clone(), retired: false, control: thread::current().id() })), left)
}

#[test]
fn the_audio_thread_retires_a_stage_it_stops_running() {
    let mut rig = Rig::new();
    let (strips, buses) = rig.reference_chain();
    let (strip, b1) = (Target::Strip(1), Target::Bus(BusId::b(1)));
    let (gate, gate_left) = leaver();
    let (comp, comp_left) = leaver();
    let (eq, eq_left) = leaver();
    let (limiter, limiter_left) = leaver();
    assert!(rig.engine.set_stage(strip, StageSlot::Gate, gate));
    assert!(rig.engine.set_stage(strip, StageSlot::Compressor, comp));
    assert!(rig.engine.set_stage(strip, StageSlot::Equaliser, eq));
    assert!(rig.engine.set_stage(b1, StageSlot::Limiter, limiter));
    rig.sys.run_periods(3);
    for left in [&gate_left, &comp_left, &eq_left, &limiter_left] {
        assert_eq!(left.blocks.load(Ordering::Relaxed), 3);
        assert_eq!(left.retired(), (0, 0), "a running stage is not retired");
    }

    // Replaced by another stage, and by an empty slot.
    let (gate2, gate2_left) = leaver();
    assert!(rig.engine.set_stage(strip, StageSlot::Gate, gate2));
    assert!(rig.engine.set_stage(strip, StageSlot::Compressor, None));
    rig.sys.run_periods(2);
    assert_eq!(gate_left.retired(), (1, 0), "the replaced gate");
    assert_eq!(comp_left.retired(), (1, 0), "the compressor taken out");
    assert_eq!(gate2_left.retired(), (0, 0));
    assert_eq!(eq_left.retired(), (0, 0));
    assert_eq!(gate_left.blocks.load(Ordering::Relaxed), 3, "not run again");
    rig.engine.housekeeping();
    assert_eq!(gate_left.freed.load(Ordering::Relaxed), 1);
    assert_eq!(comp_left.freed.load(Ordering::Relaxed), 1);

    // A plan that changes nothing about the strip retires nothing.
    let mut quieter = strips.clone();
    quieter[0].gain_db = -3.0;
    rig.mixer(&quieter, &buses);
    rig.sys.run_periods(2);
    assert_eq!(gate2_left.retired(), (0, 0));
    assert_eq!(limiter_left.retired(), (0, 0));

    // The strip goes: its stages are retired with its channel. The bus
    // stays, and so does its limiter.
    rig.mixer(&[], &buses);
    rig.sys.run_periods(2);
    assert_eq!(gate2_left.retired(), (1, 0), "the gate of a removed strip");
    assert_eq!(eq_left.retired(), (1, 0), "the equaliser of a removed strip");
    assert_eq!(limiter_left.retired(), (0, 0));
    // Then the bus.
    rig.mixer(&[], &[]);
    rig.sys.run_periods(2);
    assert_eq!(limiter_left.retired(), (1, 0), "the limiter of a removed bus");
    rig.engine.housekeeping();

    for left in [&gate_left, &comp_left, &gate2_left, &eq_left, &limiter_left] {
        assert_eq!(left.run_after_retiring.load(Ordering::Relaxed), 0);
        assert_eq!(left.freed.load(Ordering::Relaxed), 1, "freed once the plan came back");
        assert_eq!(left.freed_off_the_control_thread.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn a_stage_that_never_ran_is_retired_at_most_quietly_and_freed_on_the_control_thread() {
    let mut rig = Rig::new();
    let (_, buses) = rig.reference_chain();
    let (gate, gate_left) = leaver();
    assert!(rig.engine.set_stage(Target::Strip(1), StageSlot::Gate, gate));
    // The strip goes before a block ran.
    rig.mixer(&[], &buses);
    rig.sys.run_periods(2);
    rig.engine.housekeeping();
    assert_eq!(gate_left.blocks.load(Ordering::Relaxed), 0);
    assert_eq!(gate_left.retired_elsewhere.load(Ordering::Relaxed), 0);
    assert_eq!(gate_left.freed.load(Ordering::Relaxed), 1);
    assert_eq!(gate_left.freed_off_the_control_thread.load(Ordering::Relaxed), 0);
}

#[test]
fn a_stage_kept_ahead_runs_from_its_strips_first_block() {
    // A new strip and its stages reach the audio thread in one change of
    // plan: the stages are in the strip's channel before that thread sees it.
    let mut rig = Rig::new();
    let (mut strips, buses) = rig.reference_chain();
    rig.sys.run_periods(2);
    let ahead = |rig: &mut Rig, target, slot| {
        let (stage, left) = leaver();
        (rig.engine.stage_ahead(target, slot, stage.unwrap()).is_ok(), left)
    };
    assert!(!ahead(&mut rig, Target::Strip(1), StageSlot::Gate).0, "strip 1 is there already");
    assert!(!ahead(&mut rig, Target::Strip(2), StageSlot::Limiter).0, "a strip has no limiter slot");

    let (kept, replaced_left) = ahead(&mut rig, Target::Strip(2), StageSlot::Gate);
    assert!(kept);
    let (kept, gate_left) = ahead(&mut rig, Target::Strip(2), StageSlot::Gate);
    assert!(kept);
    assert_eq!(replaced_left.freed.load(Ordering::Relaxed), 1, "a second stage for a slot takes the first one's place");
    let (kept, eq_left) = ahead(&mut rig, Target::Strip(2), StageSlot::Equaliser);
    assert!(kept);
    let (kept, stray_left) = ahead(&mut rig, Target::Strip(3), StageSlot::Compressor);
    assert!(kept);
    rig.sys.run_periods(2);
    assert_eq!(gate_left.blocks.load(Ordering::Relaxed), 0, "not run before its strip is there");

    strips.push(routed(virtual_strip(2, "Music"), &[BusId::b(1)]));
    rig.mixer(&strips, &buses);
    assert_eq!(stray_left.freed.load(Ordering::Relaxed), 1, "strip 3 did not come: its stage is freed");
    rig.sys.run_periods(1);
    assert_eq!(gate_left.blocks.load(Ordering::Relaxed), 1, "in the strip's first block");
    assert_eq!(eq_left.blocks.load(Ordering::Relaxed), 1);
    rig.sys.run_periods(2);
    assert_eq!(gate_left.blocks.load(Ordering::Relaxed), 3);
    // Once its strip is there a stage is swapped as any other.
    assert!(!ahead(&mut rig, Target::Strip(2), StageSlot::Gate).0);

    // And it leaves as any other.
    strips.pop();
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    rig.engine.housekeeping();
    for left in [&replaced_left, &gate_left, &eq_left, &stray_left] {
        assert_eq!(left.freed.load(Ordering::Relaxed), 1);
        assert_eq!(left.freed_off_the_control_thread.load(Ordering::Relaxed), 0);
        assert_eq!(left.retired_elsewhere.load(Ordering::Relaxed), 0);
    }
    assert_eq!(gate_left.retired(), (1, 0), "retired by the audio thread with its strip");
    assert_eq!(eq_left.retired(), (1, 0));
    assert_eq!((replaced_left.retired(), stray_left.retired()), ((0, 0), (0, 0)), "never run, never retired");
}

#[test]
fn the_audio_thread_retires_every_stage_when_it_ends_and_frees_none() {
    let mut rig = Rig::new();
    let (_, buses) = rig.reference_chain();
    let (gate, gate_left) = leaver();
    let (limiter, limiter_left) = leaver();
    assert!(rig.engine.set_stage(Target::Strip(1), StageSlot::Gate, gate));
    assert!(rig.engine.set_stage(Target::Bus(BusId::b(1)), StageSlot::Limiter, limiter));
    rig.sys.run_periods(3);
    // A plan without the strip that the audio thread never gets to see: at
    // the stop its own plan is the last holder of the strip's channel.
    rig.mixer(&[], &buses);
    rig.engine.send(AudioChange::Stop);
    assert_eq!(gate_left.retired(), (1, 0), "the gate, at the stop");
    assert_eq!(limiter_left.retired(), (1, 0), "the limiter, at the stop");
    assert_eq!(gate_left.freed.load(Ordering::Relaxed), 1, "the thread's last plan came back to be freed");
    drop(rig);
    for left in [&gate_left, &limiter_left] {
        assert_eq!(left.retired(), (1, 0));
        assert_eq!(left.freed.load(Ordering::Relaxed), 1);
        assert_eq!(left.freed_off_the_control_thread.load(Ordering::Relaxed), 0);
    }
}

// ---------------------------------------------------------------------------
// Endpoints: progress, removal, odd streams, the integer format
// ---------------------------------------------------------------------------

#[test]
fn every_endpoint_is_told_the_engines_progress_until_it_is_taken_away() {
    let mut rig = Rig::new();
    let (strips, buses) = rig.reference_chain();
    // The hold endpoint is in no strip; the driver must still see the
    // engine move on it.
    rig.endpoint(EndpointKind::Render, HOLD);
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    assert!(rig.sys.play_sine(HOLD, 1000.0, 0.5));
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(10);
    for key in [STRIP1, B1, HOLD] {
        assert_eq!(rig.sys.engine_progress(key).unwrap(), (10 * BLOCK, rig.last_boundary_qpc()), "{key}");
        assert_eq!(rig.sys.counters(key).unwrap().free_runs, 0, "{key}");
        assert_eq!(rig.sys.counters(key).unwrap().missed_periods, 0, "{key}");
    }

    // Taken away: from the moment the audio side has answered, the
    // endpoint's memory is not touched again, and the rest carries on.
    rig.engine.send(AudioChange::EndpointDown { key: STRIP1.into() });
    let frozen = rig.sys.engine_progress(STRIP1).unwrap();
    rig.sys.run_periods(10);
    assert_eq!(rig.sys.engine_progress(STRIP1).unwrap(), frozen);
    assert_eq!(rig.sys.engine_progress(B1).unwrap().0, 20 * BLOCK);
    assert_eq!(rig.levels_over(5).0[0], SILENT, "the strip has no source any more");
    // The second "down" is nothing new to the audio side; the driver's
    // removal follows it.
    rig.remove_endpoint(STRIP1);

    // Created again under the same key, it plays again.
    rig.endpoint(EndpointKind::Render, STRIP1);
    rig.mixer(&strips, &buses);
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    rig.sys.run_periods(3);
    assert_levels(rig.levels_over(10).0[0], -6.021, -9.031, 0.02, "strip 1, created again");

    // A capture endpoint is written only while a stream runs on it: a
    // stream starts on silence, and what the engine wrote for one stream
    // is not left for the next.
    rig.sys.stop_stream(B1);
    rig.sys.run_periods(4);
    assert!(rig.sys.record(B1));
    let fresh = rig.sys.read_frames(B1, 0, 2560).unwrap();
    assert!(fresh.iter().all(|s| *s == 0.0), "a new stream's buffer is silent");
    rig.sys.run_periods(4);
    let tape = left(&rig.sys.recorded(B1));
    assert_eq!(tape.len(), 4 * 480);
    assert!(tape[..480].iter().all(|s| *s == 0.0), "nothing was written before the stream ran");
    assert_close(peak_db(&tape[2 * 480..]), -6.021, 0.02, "the tone, two periods on");
    rig.remove_endpoint(B1);
    rig.remove_endpoint(HOLD);
    rig.sys.run_periods(5);
    assert_eq!(rig.probe.late_blocks(), 0);
}

#[test]
fn a_capture_stream_that_runs_again_never_begins_with_old_audio() {
    // W7's finding 4. The driver makes a buffer silence when a stream is
    // opened, not when one runs again after a pause or a stop.
    let mut rig = Rig::new();
    let (strips, mut buses) = rig.reference_chain();
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(10);
    assert!(peak_db(&left(&rig.sys.recorded(B1))) > -7.0, "the tone is recorded");

    // Paused. From here on the bus is muted, so every sound a recorder
    // gets after this is old.
    rig.sys.pause_stream(B1);
    buses[0].mute = true;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(3);
    assert!(rig.sys.read_frames(B1, 0, 2560).unwrap().iter().all(|s| *s == 0.0), "the idle buffer is silence");

    // It runs on from where it stood.
    let before = rig.sys.recorded(B1).len();
    assert!(rig.sys.run_stream_again(B1, false));
    rig.sys.run_periods(8);
    let tape = rig.sys.recorded(B1)[before..].to_vec();
    assert_eq!(tape.len(), 8 * 960);
    assert!(tape.iter().all(|s| *s == 0.0), "old audio after a pause: peak {}", peak_db(&tape));

    // Stopped, and run again from frame 0 a while later, with sound in
    // between that must not come back.
    buses[0].mute = false;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(6);
    rig.sys.pause_stream(B1);
    buses[0].mute = true;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(100);
    let before = rig.sys.recorded(B1).len();
    assert!(rig.sys.run_stream_again(B1, true));
    rig.sys.run_periods(8);
    let tape = rig.sys.recorded(B1)[before..].to_vec();
    assert_eq!(tape.len(), 8 * 960);
    assert!(tape.iter().all(|s| *s == 0.0), "old audio after a stop: peak {}", peak_db(&tape));

    // Stopped and run again inside one period: the engine never saw it
    // stand. What Windows reads before the engine's next block is beyond
    // the engine's reach; from that block on there is nothing old.
    buses[0].mute = false;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(6);
    buses[0].mute = true;
    rig.mixer(&strips, &buses);
    // The mute's ramp and two silent periods: the buffer still holds the
    // tone everywhere else.
    rig.sys.run_periods(3);
    assert!(rig.sys.read_frames(B1, 0, 2560).unwrap().iter().any(|s| s.abs() > 0.4));
    rig.sys.pause_stream(B1);
    let before = rig.sys.recorded(B1).len();
    assert!(rig.sys.run_stream_again(B1, true));
    rig.sys.run_periods(8);
    let tape = rig.sys.recorded(B1)[before + 960..].to_vec();
    assert!(tape.iter().all(|s| *s == 0.0), "old audio after the first period: peak {}", peak_db(&tape));
}

#[test]
fn a_stream_with_a_buffer_the_engine_cannot_use_is_silent() {
    let mut rig = Rig::new();
    rig.reference_chain();
    // Too short to work on, none at all, and longer than the block.
    // (WIN-31 names 2 000 frames.)
    for frames in [2000, 1920, 0, 2561, u32::MAX] {
        assert!(rig.sys.start_stream_shaped(STRIP1, frames));
        assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
        assert!(rig.sys.start_stream_shaped(B1, frames));
        rig.sys.run_periods(3);
        assert_eq!(rig.levels_over(5).0[0], SILENT, "a buffer of {frames} frames");
        assert!(rig.sys.read_frames(B1, 0, 2560).unwrap().iter().all(|s| *s == 0.0), "{frames}: nothing written");
        rig.sys.stop_stream(STRIP1);
        rig.sys.stop_stream(B1);
        rig.sys.run_periods(2);
    }
    // A shorter buffer that still has room is used.
    assert!(rig.sys.start_stream_shaped(STRIP1, 2400));
    assert!(rig.sys.play(STRIP1, Box::new(|_, out| out.fill(0.5))));
    rig.sys.run_periods(3);
    assert_close(f64::from(rig.levels_over(5).0[0][0]), -6.021, 0.02, "a buffer of five periods");
    rig.sys.stop_stream(STRIP1);
    rig.sys.run_periods(2);
    // The next ordinary stream plays.
    assert!(rig.sys.play(STRIP1, Box::new(|_, out| out.fill(0.5))));
    rig.sys.run_periods(3);
    assert_close(f64::from(rig.levels_over(5).0[0][0]), -6.021, 0.02, "an ordinary stream after the odd ones");
}

#[test]
fn the_endpoints_integers_are_converted_at_the_endpoint() {
    let mut rig = Rig::new();
    rig.reference_chain();
    assert!(rig.sys.play(
        STRIP1,
        Box::new(move |_, out| {
            for pair in out.chunks_exact_mut(2) {
                pair[0] = 0.5;
                pair[1] = -0.5;
            }
        })
    ));
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(5);
    // In the buffers themselves: half of full scale, either sign.
    let (render, capture) = (rig.driver_block(STRIP1), rig.driver_block(B1));
    let at = cachyq_vad_contract::EndpointLayout::frame(700, 2560);
    // SAFETY: both mappings hold the contract's whole block.
    let seen = |base: *const u8| unsafe { [*(base.add(at) as *const i32), *(base.add(at + 4) as *const i32)] };
    assert_eq!(seen(render), [1 << 30, -(1 << 30)]);
    assert_eq!(seen(capture), [1 << 30, -(1 << 30)]);
    let (s, _) = rig.levels_over(5);
    assert_close(f64::from(s[0][0]), -6.021, 0.001, "an integer half reads as 0.5");
    assert_close(f64::from(s[0][1]), -6.021, 0.001, "on both channels");
    let tape = rig.sys.recorded(B1);
    assert_eq!(tape[tape.len() - 2..], [0.5, -0.5]);
}

#[test]
fn a_driver_that_offers_float_is_served_too() {
    let mut rig = Rig::with(SampleFormat::Float32);
    rig.reference_chain();
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(5);
    let (s, b) = rig.levels_over(10);
    assert_levels(s[0], -6.021, -9.031, 0.02, "strip 1");
    assert_levels(b[0], -6.021, -9.031, 0.02, "B1");
    let tape = left(&rig.sys.recorded(B1));
    assert_close(peak_db(&tape[tape.len() - 4800..]), -6.021, 0.02, "the recorder");
}

// ---------------------------------------------------------------------------
// Hardware streams: the resampler and its controller
// ---------------------------------------------------------------------------

/// What a controller run measured.
struct Held {
    mean_fill: f64,
    adjust_ppm: f64,
    worst_adjust_ppm: f64,
    underruns_after_start: u64,
    resyncs: u64,
}

/// Lets `seconds` pass and watches the stream of `target`: the ring's fill
/// over the last third, the correction, and what was counted.
fn hold(rig: &mut Rig, target: Target, seconds: u64) -> Held {
    let counters = rig.engine.stream_counters(target).expect("the stream is open");
    rig.sys.run_seconds(2.0);
    let underruns_at_start = counters.underruns.load(Ordering::Relaxed);
    let (mut fills, mut worst) = (Vec::new(), 0f64);
    let periods = seconds * 100;
    for period in 0..periods {
        rig.sys.run_periods(1);
        worst = worst.max((counters.drift_ppb.load(Ordering::Relaxed) as f64 / 1e3).abs());
        if period >= periods * 2 / 3 {
            fills.push(counters.fill.load(Ordering::Relaxed) as f64);
        }
    }
    Held {
        mean_fill: fills.iter().sum::<f64>() / fills.len() as f64,
        adjust_ppm: counters.drift_ppb.load(Ordering::Relaxed) as f64 / 1e3,
        worst_adjust_ppm: worst,
        underruns_after_start: counters.underruns.load(Ordering::Relaxed) - underruns_at_start,
        resyncs: counters.resyncs.load(Ordering::Relaxed),
    }
}

/// A hardware strip on a scripted microphone, routed to B1.
fn capture_rig(spec: FakeDeviceSpec) -> Rig {
    let mut rig = Rig::new();
    rig.sys.add_device(MIC, "Microphone (USB)", Flow::Capture, spec);
    rig.sys.device_tone(MIC, 1000.0, 0.5);
    rig.endpoint(EndpointKind::Capture, B1);
    rig.mixer(
        &[routed(hardware_strip(1, "Mic", Some(MIC)), &[BusId::b(1)])],
        &[bus(BusId::b(1), "Stream", None)],
    );
    assert!(rig.sys.record(B1));
    rig
}

/// Virtual strip 1 routed to A1, which plays to scripted speakers.
fn render_rig(spec: FakeDeviceSpec) -> Rig {
    let mut rig = Rig::new();
    rig.sys.add_device(SPEAKERS, "Speakers (Realtek)", Flow::Render, spec);
    rig.endpoint(EndpointKind::Render, STRIP1);
    rig.mixer(
        &[routed(virtual_strip(1, "System"), &[BusId::a(1)])],
        &[bus(BusId::a(1), "Speakers", Some(SPEAKERS))],
    );
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    rig
}

/// Two engine periods less the resampler's delay, in frames at `rate`: the
/// ring's aim (chapter 70 §2.4).
fn aim(rate: u32) -> f64 {
    // The interpolation filter is 128 input frames long; half is delay.
    let delay_seconds = 64.0 / f64::from(rate.min(48_000));
    (0.020 - delay_seconds) * f64::from(rate)
}

#[track_caller]
fn assert_held(held: &Held, spec: &FakeDeviceSpec, what: &str) {
    println!(
        "{what}: ring {:.0} frames (aim {:.0}), correction {:+.0} ppm (device {:+.0} ppm), worst {:.0} ppm",
        held.mean_fill,
        aim(spec.rate),
        held.adjust_ppm,
        spec.ppm,
        held.worst_adjust_ppm
    );
    let quarter_period = f64::from(spec.rate) * 0.0025;
    assert_close(held.mean_fill, aim(spec.rate), quarter_period, &format!("{what}: the ring's fill"));
    assert_close(held.adjust_ppm, spec.ppm, 40.0, &format!("{what}: the correction found the drift"));
    assert!(held.worst_adjust_ppm <= MAX_ADJUST * 1e6, "{what}: the correction left its range");
    assert_eq!(held.underruns_after_start, 0, "{what}: the ring ran dry");
    assert_eq!(held.resyncs, 0, "{what}: the ring was reset");
}

#[test]
fn a_capture_ring_is_held_near_two_periods_against_a_fast_device() {
    let spec = FakeDeviceSpec { ppm: 300.0, ..FakeDeviceSpec::default() };
    let mut rig = capture_rig(spec);
    let held = hold(&mut rig, Target::Strip(1), 120);
    assert_held(&held, &spec, "capture, +300 ppm");
    // And the audio is whole: the tone at its level, no gap, no step.
    let (s, b) = rig.levels_over(50);
    assert_levels(s[0], -6.021, -9.031, 0.1, "the hardware strip");
    assert_levels(b[0], -6.021, -9.031, 0.1, "B1");
    let tape = rig.sys.recorded(B1);
    let tail = left(&tape[tape.len() - 100 * 960..]);
    assert!(largest_step(&tail) <= 0.068, "a step of {}", largest_step(&tail));
    assert!(longest_silence(&tail) < 48);
    assert_eq!(rig.probe.late_blocks(), 0);
}

#[test]
fn a_capture_ring_is_held_against_a_slow_device_at_another_rate() {
    // 44.1 kHz, 16-bit, 10 ms periods, 400 ppm slow.
    let spec = FakeDeviceSpec { rate: 44_100, sample: SampleType::I16, period_frames: 441, ppm: -400.0, ..Default::default() };
    let mut rig = capture_rig(spec);
    let held = hold(&mut rig, Target::Strip(1), 120);
    assert_held(&held, &spec, "capture, 44.1 kHz, -400 ppm");
    let (s, _) = rig.levels_over(50);
    assert_levels(s[0], -6.021, -9.031, 0.1, "the hardware strip");
}

#[test]
fn a_render_ring_is_held_near_two_periods_against_a_drifting_device() {
    let spec = FakeDeviceSpec { ppm: -250.0, ..FakeDeviceSpec::default() };
    let mut rig = render_rig(spec);
    let held = hold(&mut rig, Target::Bus(BusId::a(1)), 120);
    assert_held(&held, &spec, "render, -250 ppm");
    let played = rig.sys.device_played(SPEAKERS);
    let tail = left(&played[played.len() - 100 * 960..]);
    assert_close(peak_db(&tail), -6.021, 0.1, "the speakers get the tone");
    assert_close(rms_db(&tail), -9.031, 0.1, "the speakers get the tone");
    assert!(largest_step(&tail) <= 0.068, "a step of {}", largest_step(&tail));
    assert!(longest_silence(&tail) < 48);
}

#[test]
fn a_render_ring_is_held_at_a_higher_rate() {
    let spec = FakeDeviceSpec { rate: 96_000, period_frames: 960, ppm: 150.0, ..Default::default() };
    let mut rig = render_rig(spec);
    let held = hold(&mut rig, Target::Bus(BusId::a(1)), 120);
    assert_held(&held, &spec, "render, 96 kHz, +150 ppm");
}

#[test]
fn device_formats_are_converted_by_the_io_thread() {
    // Mono: both strip channels at equal level.
    let mut rig = capture_rig(FakeDeviceSpec { channels: 1, sample: SampleType::I24, ..Default::default() });
    rig.sys.run_seconds(1.0);
    assert_levels(rig.levels_over(30).0[0], -6.021, -9.031, 0.1, "a mono microphone");
    let tape = rig.sys.recorded(B1);
    let tail = &tape[tape.len() - 4_800..];
    assert!(tail.chunks_exact(2).all(|p| p[0] == p[1]), "left and right are the same signal");
    drop(rig);

    // Six channels: front left and front right. The fake inverts the front
    // right channel only, so the pair must cancel.
    let mut rig = capture_rig(FakeDeviceSpec { channels: 6, sample: SampleType::I32, ..Default::default() });
    rig.sys.run_seconds(1.0);
    assert_levels(rig.levels_over(30).0[0], -6.021, -9.031, 0.1, "a six-channel capture");
    let tape = rig.sys.recorded(B1);
    let tail = &tape[tape.len() - 4_800..];
    assert!(tail.chunks_exact(2).all(|p| (p[0] + p[1]).abs() < 1e-4), "the second channel is front right");
}

// ---------------------------------------------------------------------------
// Hardware streams that underrun, stall or vanish never stall the block
// ---------------------------------------------------------------------------

#[test]
fn a_capture_device_that_stalls_or_vanishes_costs_only_its_own_audio() {
    let mut rig = capture_rig(FakeDeviceSpec::default());
    rig.sys.run_seconds(1.0);
    assert_levels(rig.levels_over(30).0[0], -6.021, -9.031, 0.1, "before");
    let counters = rig.engine.stream_counters(Target::Strip(1)).unwrap();
    let underruns = counters.underruns.load(Ordering::Relaxed);

    // The device's events stop. Every block still runs, on time.
    rig.sys.stall_device(MIC, true);
    let blocks = rig.probe.blocks();
    rig.sys.run_periods(50);
    assert_eq!(rig.probe.blocks(), blocks + 50, "no block waited for the device");
    assert_eq!(rig.sys.engine_progress(B1).unwrap().1, rig.last_boundary_qpc(), "and the last one ran on time");
    assert_eq!(rig.probe.late_blocks(), 0);
    assert!(counters.underruns.load(Ordering::Relaxed) > underruns, "the underrun is counted");
    assert_eq!(rig.levels_over(10).0[0], SILENT, "silence for the missing frames");
    assert_eq!(rig.sys.counters(B1).unwrap().missed_periods, 0);

    // It comes back: so does the tone.
    rig.sys.stall_device(MIC, false);
    rig.sys.run_seconds(1.0);
    assert_levels(rig.levels_over(30).0[0], -6.021, -9.031, 0.1, "after the stall");

    // The stream is invalidated: its thread ends, the block goes on.
    rig.sys.lose_device(MIC, true);
    let blocks = rig.probe.blocks();
    rig.sys.run_periods(50);
    assert_eq!(rig.probe.blocks(), blocks + 50);
    assert_eq!(rig.levels_over(10).0[0], SILENT);
    // While it cannot be opened, the audio side keeps trying, quietly.
    std::thread::sleep(Duration::from_millis(1_100));
    rig.engine.housekeeping();
    rig.sys.run_periods(10);
    assert_eq!(rig.sys.device_events(MIC).1, 1, "still the one stream that was opened");
    // The endpoint works again: the stream is opened again.
    rig.sys.lose_device(MIC, false);
    std::thread::sleep(Duration::from_millis(1_100));
    rig.housekeep_until("the stream to be opened again", |rig| rig.engine.stream_counters(Target::Strip(1)).is_some());
    assert_eq!(rig.sys.device_events(MIC).1, 2);
    rig.sys.run_seconds(1.0);
    assert_levels(rig.levels_over(30).0[0], -6.021, -9.031, 0.1, "after the stream was opened again");

    // The device is unplugged: the control thread marks the strip offline.
    rig.sys.remove_hardware(MIC);
    let mut strip = routed(hardware_strip(1, "Mic", Some(MIC)), &[BusId::b(1)]);
    strip.online = false;
    rig.mixer(&[strip], &[bus(BusId::b(1), "Stream", None)]);
    assert!(rig.engine.stream_counters(Target::Strip(1)).is_none(), "the stream is closed");
    let blocks = rig.probe.blocks();
    rig.sys.run_periods(20);
    assert_eq!(rig.probe.blocks(), blocks + 20);
    assert_eq!(rig.probe.late_blocks(), 0);
}

#[test]
fn a_render_device_that_stalls_costs_only_its_own_audio() {
    let mut rig = render_rig(FakeDeviceSpec::default());
    rig.endpoint(EndpointKind::Capture, B1);
    rig.sys.run_seconds(1.0);
    let counters = rig.engine.stream_counters(Target::Bus(BusId::a(1))).unwrap();
    let before = rig.sys.device_played(SPEAKERS).len();
    assert!(before > 0);

    // The speakers stop asking. The ring fills, blocks are lost to it, and
    // every block still runs on time.
    rig.sys.stall_device(SPEAKERS, true);
    let blocks = rig.probe.blocks();
    rig.sys.run_periods(100);
    assert_eq!(rig.probe.blocks(), blocks + 100);
    assert_eq!(rig.sys.engine_progress(B1).unwrap().1, rig.last_boundary_qpc());
    assert_eq!(rig.probe.late_blocks(), 0);
    assert!(counters.resyncs.load(Ordering::Relaxed) > 0, "the lost blocks are counted");
    assert_eq!(rig.sys.device_played(SPEAKERS).len(), before);
    assert_levels(rig.levels_over(10).1[0], -6.021, -9.031, 0.02, "A1 itself is unharmed");

    // They ask again: the tone comes back, whole.
    rig.sys.stall_device(SPEAKERS, false);
    rig.sys.run_seconds(3.0);
    let played = rig.sys.device_played(SPEAKERS);
    let tail = left(&played[played.len() - 100 * 960..]);
    assert_close(rms_db(&tail), -9.031, 0.1, "the tone after the stall");
    assert!(longest_silence(&tail) < 48);
}

#[test]
fn a_device_that_is_slow_to_open_holds_nobody_up_and_gets_one_thread() {
    // W7's finding 5.
    let mut rig = Rig::new();
    rig.sys.add_device(MIC, "Headset (Bluetooth)", Flow::Capture, FakeDeviceSpec::default());
    rig.sys.device_tone(MIC, 1000.0, 0.5);
    rig.sys.hang_device(MIC, true);
    rig.endpoint(EndpointKind::Capture, B1);
    let strips = [routed(hardware_strip(1, "Mic", Some(MIC)), &[BusId::b(1)])];
    let buses = [bus(BusId::b(1), "Stream", None)];

    // The change that asks for the stream waits a moment for it, no more.
    let began = Instant::now();
    rig.mixer(&strips, &buses);
    assert!(began.elapsed() < Duration::from_millis(1_500), "the mixer change took {:?}", began.elapsed());
    // The same mixer again does not wait again.
    let began = Instant::now();
    rig.mixer(&strips, &buses);
    assert!(began.elapsed() < Duration::from_millis(100), "the second change took {:?}", began.elapsed());

    // Housekeeping never waits, and starts no second open while the first
    // has not answered, however long that takes.
    for _ in 0..25 {
        let began = Instant::now();
        rig.engine.housekeeping();
        assert!(began.elapsed() < Duration::from_millis(100), "housekeeping took {:?}", began.elapsed());
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(rig.sys.device_open_calls(MIC), 1, "one open, one thread");
    assert_eq!(rig.engine.stream_open(Target::Strip(1)), Some(false), "the strip waits for its stream (WIN-31)");
    rig.sys.run_periods(10);
    assert_eq!(rig.levels_over(5).0[0], SILENT);
    assert_eq!(rig.probe.late_blocks(), 0);

    // The open comes back at last: the stream is taken in and plays.
    rig.sys.hang_device(MIC, false);
    rig.housekeep_until("the slow stream", |rig| rig.engine.stream_open(Target::Strip(1)) == Some(true));
    assert_eq!(rig.sys.device_open_calls(MIC), 1);
    rig.sys.run_seconds(1.0);
    assert_levels(rig.levels_over(30).0[0], -6.021, -9.031, 0.1, "the strip, once its device opened");

    // A strip that stops wanting a device whose open hangs lets go of it,
    // and the thread ends when the open returns.
    rig.sys.add_device(SPEAKERS, "Speakers (Realtek)", Flow::Capture, FakeDeviceSpec::default());
    rig.sys.hang_device(SPEAKERS, true);
    let other = [routed(hardware_strip(1, "Mic", Some(SPEAKERS)), &[BusId::b(1)])];
    rig.mixer(&other, &buses);
    rig.mixer(&strips, &buses);
    rig.housekeep_until("the first device again", |rig| rig.engine.stream_counters(Target::Strip(1)).is_some());
    rig.sys.hang_device(SPEAKERS, false);
    rig.sys.run_seconds(0.5);
    assert_levels(rig.levels_over(30).0[0], -6.021, -9.031, 0.1, "back on the first device");
}

#[test]
fn a_device_whose_event_stops_firing_is_opened_again() {
    // W7's finding 6: no error, no invalidation, the event just stops.
    let mut rig = capture_rig(FakeDeviceSpec::default());
    rig.sys.run_seconds(1.0);
    assert_levels(rig.levels_over(30).0[0], -6.021, -9.031, 0.1, "before");
    assert_eq!(rig.sys.device_events(MIC).1, 1);
    let first = rig.engine.stream_counters(Target::Strip(1)).unwrap();

    rig.sys.stall_device(MIC, true);
    // A short silence is waited out: the stream is kept.
    rig.sys.run_seconds(1.0);
    rig.engine.housekeeping();
    assert_eq!(rig.sys.device_open_calls(MIC), 1);
    // After two seconds without an event the stream counts as lost, and
    // housekeeping opens another, on which the device signals again.
    rig.sys.run_seconds(1.5);
    thread::sleep(Duration::from_millis(1_100));
    rig.housekeep_until("a second open", |rig| rig.sys.device_open_calls(MIC) >= 2);
    rig.sys.stall_device(MIC, false);
    rig.housekeep_until("the new stream", |rig| rig.sys.device_events(MIC).1 == 2);
    rig.housekeep_until("the new stream to be taken in", |rig| {
        rig.engine.stream_counters(Target::Strip(1)).is_some_and(|c| !Arc::ptr_eq(&c, &first))
    });
    rig.sys.run_seconds(1.5);
    assert_levels(rig.levels_over(30).0[0], -6.021, -9.031, 0.1, "after the stream was opened again");
    assert_eq!(rig.probe.late_blocks(), 0);
}

#[test]
fn an_audio_thread_that_dies_is_noticed_and_started_again() {
    // W7's finding 3. A stage that panics once, in its first block.
    struct Bomb(bool);
    impl Stage for Bomb {
        fn process(&mut self, _: &mut [f32], _: &mut [f32]) {
            if !std::mem::replace(&mut self.0, true) {
                // The panic's own allocations are not the audio thread's.
                rt::mark_realtime(false);
                panic!("a stage went wrong (this panic is the test's)");
            }
        }
    }
    let mut rig = Rig::new();
    rig.reference_chain();
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(5);
    assert_levels(rig.levels_over(10).0[0], -6.021, -9.031, 0.02, "before");

    assert!(rig.engine.set_stage(Target::Strip(1), StageSlot::Gate, Some(Box::new(Bomb(false)))));
    let blocks = rig.probe.blocks();
    // The thread dies in its next block; the counter is stepped by hand,
    // because nobody waits on it any more.
    let died = Instant::now();
    rig.sys.advance_clock(FAKE_PERIOD);
    while rig.probe.blocks() == blocks && !rig.probe.ended() {
        assert!(died.elapsed() < Duration::from_secs(10), "the thread neither ran nor died");
        thread::yield_now();
    }
    assert!(rig.probe.ended());

    // Housekeeping notices, and the mixer plays again.
    rig.engine.housekeeping();
    rig.sys.await_waiters(1);
    rig.sys.run_periods(10);
    assert!(rig.probe.blocks() > blocks, "blocks run again");
    assert_levels(rig.levels_over(10).0[0], -6.021, -9.031, 0.02, "strip 1 after the restart");
    let tape = left(&rig.sys.recorded(B1));
    assert_close(peak_db(&tape[tape.len() - 4 * 480..]), -6.021, 0.02, "the recorder after the restart");
    // The thread that was started in the middle of things counted no late
    // block for the periods it never had (finding 7).
    assert_eq!(rig.probe.late_blocks(), 0);
    // An endpoint can still be taken away: nothing waits on the dead thread.
    rig.remove_endpoint(STRIP1);
    rig.sys.run_periods(3);
}

#[test]
fn an_audio_thread_that_keeps_dying_is_left_stopped() {
    struct Dud;
    impl Stage for Dud {
        fn process(&mut self, _: &mut [f32], _: &mut [f32]) {
            rt::mark_realtime(false);
            panic!("a stage goes wrong in every block (this panic is the test's)");
        }
    }
    let mut rig = Rig::new();
    rig.reference_chain();
    rig.sys.run_periods(3);
    assert!(rig.engine.set_stage(Target::Strip(1), StageSlot::Gate, Some(Box::new(Dud))));
    let die = |rig: &mut Rig| {
        let began = Instant::now();
        while !rig.probe.ended() {
            rig.sys.advance_clock(FAKE_PERIOD);
            assert!(began.elapsed() < Duration::from_secs(10), "the thread did not die");
            thread::sleep(Duration::from_millis(1));
        }
    };
    // Twice it is started again; the third quick death is the last.
    for _ in 0..2 {
        die(&mut rig);
        rig.engine.housekeeping();
        assert!(!rig.probe.ended(), "started again");
    }
    die(&mut rig);
    for _ in 0..3 {
        rig.engine.housekeeping();
        assert!(rig.probe.ended(), "left stopped");
    }
    // The control thread's calls still return.
    rig.remove_endpoint(STRIP1);
    let _ = rig.engine.drain_meters();
}

#[test]
fn win31_an_endpoint_is_not_removed_under_a_running_block() {
    // A stage that holds the audio thread inside a block until it is let go.
    struct Hold(Arc<AtomicU32>);
    impl Stage for Hold {
        fn process(&mut self, _: &mut [f32], _: &mut [f32]) {
            if self.0.swap(1, Ordering::SeqCst) == 0 {
                while self.0.load(Ordering::SeqCst) != 2 {
                    thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }
    let mut rig = Rig::new();
    rig.reference_chain();
    rig.sys.run_periods(3);
    let state = Arc::new(AtomicU32::new(0));
    assert!(rig.engine.set_stage(Target::Strip(1), StageSlot::Gate, Some(Box::new(Hold(state.clone())))));
    // The next block begins and stays in the stage.
    rig.sys.advance_clock(FAKE_PERIOD);
    let began = Instant::now();
    while state.load(Ordering::SeqCst) != 1 {
        assert!(began.elapsed() < Duration::from_secs(10), "the block did not begin");
        thread::yield_now();
    }
    let blocks = rig.probe.blocks();
    // Let go after three seconds, from another thread.
    let release = state.clone();
    let releaser = thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        release.store(2, Ordering::SeqCst);
    });
    // The removal waits for the block, however long it takes.
    let began = Instant::now();
    rig.engine.send(AudioChange::EndpointDown { key: B1.into() });
    let waited = began.elapsed();
    assert!(waited >= Duration::from_millis(2_900), "the endpoint went after {waited:?}, under the block");
    assert_eq!(state.load(Ordering::SeqCst), 2, "the block was let go before the removal went on");
    releaser.join().unwrap();
    // The block ended; the endpoint's memory is not touched from here on.
    let began = Instant::now();
    while rig.probe.blocks() == blocks {
        assert!(began.elapsed() < Duration::from_secs(10), "the block did not end");
        thread::yield_now();
    }
    rig.remove_endpoint(B1);
    rig.sys.run_periods(5);
    assert!(rig.probe.blocks() > blocks + 1, "blocks run again");
}

#[test]
fn a_thread_started_after_its_first_blocks_time_counts_none_of_them_late() {
    // W7's finding 7: Hello, the thread's start and its registration may
    // take longer than the time to block 0.
    let sys = FakeSystem::new();
    let mut driver = sys.seams("/nonexistent").driver;
    driver.open().unwrap();
    let epoch = sys.clock_now() + FAKE_PERIOD;
    driver.hello(&HelloIn { contract_version: CONTRACT_VERSION, reserved: 0, epoch_qpc: epoch }).unwrap();
    // The counter is five and a half periods on before the thread exists.
    sys.advance_clock(FAKE_PERIOD * 13 / 2);
    let mut engine = Engine::new(sys.block_clock(), Some(sys.stream_opener()));
    let probe = engine.probe();
    engine.send(AudioChange::Start { epoch_qpc: epoch, format: ENDPOINT_FORMAT });
    sys.await_waiters(1);
    assert_eq!(probe.blocks(), 0, "it waits for the next boundary");
    sys.run_until(epoch + 6 * FAKE_PERIOD);
    assert_eq!(probe.blocks(), 1);
    sys.run_until(epoch + 20 * FAKE_PERIOD);
    assert_eq!(probe.blocks(), 15);
    assert_eq!((probe.late_blocks(), probe.skipped_blocks()), (0, 0));
    engine.send(AudioChange::Stop);
}

#[test]
fn a_device_that_refuses_its_stream_leaves_the_strip_silent() {
    let mut rig = Rig::new();
    rig.sys.add_device(MIC, "Microphone (USB)", Flow::Capture, FakeDeviceSpec::default());
    rig.sys.device_tone(MIC, 1000.0, 0.5);
    rig.sys.refuse_device(MIC, true);
    rig.endpoint(EndpointKind::Capture, B1);
    let strips = [routed(hardware_strip(1, "Mic", Some(MIC)), &[BusId::b(1)])];
    let buses = [bus(BusId::b(1), "Stream", None)];
    let began = Instant::now();
    rig.mixer(&strips, &buses);
    assert!(began.elapsed() < Duration::from_secs(1), "a refusal does not hold the control thread up");
    rig.sys.run_periods(20);
    assert_eq!(rig.levels_over(10).0[0], SILENT);
    assert!(rig.engine.stream_counters(Target::Strip(1)).is_none());
    // A device nobody serves at all (no opener's device) is the same.
    let mut gone = strips.to_vec();
    gone[0].hw_key = Some("{hw}.nowhere".into());
    rig.mixer(&gone, &buses);
    rig.sys.run_periods(20);
    assert_eq!(rig.levels_over(10).0[0], SILENT);
    assert_eq!(rig.probe.late_blocks(), 0);
}

// ---------------------------------------------------------------------------
// No allocation on the audio thread
// ---------------------------------------------------------------------------

#[test]
fn the_audio_thread_allocates_and_frees_nothing_across_a_busy_run() {
    let mut rig = Rig::new();
    rig.sys.add_device(MIC, "Microphone (USB)", Flow::Capture, FakeDeviceSpec { ppm: 200.0, ..Default::default() });
    rig.sys.add_device(SPEAKERS, "Speakers", Flow::Render, FakeDeviceSpec { rate: 44_100, period_frames: 441, ..Default::default() });
    rig.sys.device_tone(MIC, 440.0, 0.5);
    rig.endpoint(EndpointKind::Render, STRIP1);
    rig.endpoint(EndpointKind::Render, HOLD);
    rig.endpoint(EndpointKind::Capture, B1);
    let (a1, b1) = (BusId::a(1), BusId::b(1));
    let mut strips = vec![
        routed(hardware_strip(3, "Mic", Some(MIC)), &[a1, b1]),
        routed(virtual_strip(1, "System"), &[b1]),
    ];
    let mut buses = vec![bus(a1, "Speakers", Some(SPEAKERS)), bus(b1, "Stream", None)];
    rig.mixer(&strips, &buses);
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    assert!(rig.sys.record(B1));
    rig.sys.run_seconds(1.0);

    // Everything that reaches the audio thread, many times over: plans,
    // stages put in and taken out, meters read, a late wake-up, an
    // endpoint taken away and brought back, a device that stalls.
    for round in 0..40u32 {
        strips[0].gain_db = -f64::from(round % 7);
        strips[1].mute = round % 3 == 0;
        strips[1].solo = round % 5 == 0;
        buses[1].gain_db = f64::from(round % 4);
        rig.mixer(&strips, &buses);
        let (stage, _) = scale(1.0);
        rig.engine.set_stage(Target::Strip(1), StageSlot::Compressor, if round % 2 == 0 { stage } else { None });
        let (stage, _) = scale(1.0);
        rig.engine.set_stage(Target::Bus(b1), StageSlot::Limiter, if round % 4 < 2 { stage } else { None });
        if round == 10 {
            rig.probe.stall(7 * FAKE_PERIOD / 2);
        }
        if round == 15 {
            rig.remove_endpoint(HOLD);
        }
        if round == 20 {
            rig.endpoint(EndpointKind::Render, HOLD);
        }
        rig.sys.stall_device(MIC, round == 25);
        rig.sys.run_periods(10);
        rig.engine.drain_meters();
        rig.engine.housekeeping();
    }
    strips[1].mute = false;
    strips[1].solo = false;
    rig.mixer(&strips, &buses);
    rig.sys.run_seconds(1.0);
    assert!(rig.probe.blocks() > 500);
    assert_eq!(rig.probe.late_blocks(), 1);
    let (s, b) = rig.levels_over(20);
    assert!(s[0][0] > -30.0 && s[1][0] > -30.0 && b[0][0] > -30.0 && b[1][0] > -30.0, "audio flows: {s:?} {b:?}");
    assert!(rig.sys.device_played(SPEAKERS).len() > 44_100);
    assert_eq!(REALTIME_ALLOCATIONS.load(Ordering::Relaxed), 0, "the audio thread allocated or freed");
}

// ---------------------------------------------------------------------------
// With the control thread: the whole native engine on fake time
// ---------------------------------------------------------------------------

#[test]
fn the_engine_moves_audio_from_a_program_to_a_bus_under_its_control_thread() {
    let sys = FakeSystem::new();
    sys.add_device(SPEAKERS, "Speakers (Realtek)", Flow::Render, FakeDeviceSpec::default());
    sys.add_device(MIC, "Microphone (USB)", Flow::Capture, FakeDeviceSpec::default());
    sys.device_tone(MIC, 440.0, 0.25);
    for role in Role::ALL {
        sys.set_default(Flow::Render, role, SPEAKERS);
    }
    sys.set_default(Flow::Capture, Role::Console, MIC);
    let mut seams = sys.seams(scratch("native-audio-whole"));
    seams.audio = Box::new(Engine::new(sys.block_clock(), Some(sys.stream_opener())));
    let engine = spawn_with(seams);

    let state = loop {
        match engine.evt_rx.recv_timeout(Duration::from_secs(10)).expect("a first snapshot") {
            EngineEvent::State(s) => break s,
            EngineEvent::Meters(_) => continue,
        }
    };
    // The audio thread and the two hardware streams wait on the counter.
    sys.await_waiters(3);
    let system = state.strips.iter().find(|s| s.kind == StripKind::Virtual).expect("a virtual strip");
    let mic = state.strips.iter().position(|s| s.kind == StripKind::Hardware).expect("a hardware strip");
    let virtual_at = state.strips.iter().position(|s| s.id == system.id).unwrap();
    let key = format!("cachyq.strip.{}", system.id);
    assert!(sys.play_sine(&key, 1000.0, 0.5));
    engine.cmd_tx.send(EngineCommand::SetMetersEnabled { on: true }).unwrap();

    // Let fake time run while the control thread's own timer (real time)
    // reads the meters; some frame shows the program and the microphone.
    let saw = Arc::new(Mutex::new((false, false)));
    let deadline = Instant::now() + Duration::from_secs(20);
    while *saw.lock().unwrap() != (true, true) {
        assert!(Instant::now() < deadline, "no meter frame showed both signals: {:?}", saw.lock().unwrap());
        sys.run_periods(4);
        std::thread::sleep(Duration::from_millis(2));
        while let Ok(event) = engine.evt_rx.try_recv() {
            if let EngineEvent::Meters(frame) = event {
                let mut saw = saw.lock().unwrap();
                saw.0 |= frame.strips.get(virtual_at).is_some_and(|l| (f64::from(l[0]) + 6.021).abs() < 0.1);
                saw.1 |= frame.strips.get(mic).is_some_and(|l| (f64::from(l[0]) + 12.041).abs() < 0.2);
            }
        }
    }
    assert!(sys.counters(&key).unwrap().missed_periods <= 1, "the engine keeps up with the fake driver");

    // Shutdown: the audio thread ends although fake time stands still, the
    // endpoints go, and only then does the event stream end.
    engine.cmd_tx.send(EngineCommand::Shutdown).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match engine.evt_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(_) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) => panic!("the event stream did not end"),
        }
    }
    assert!(sys.live_keys().is_empty());
    assert!(!sys.handle_open());
    assert_eq!(REALTIME_ALLOCATIONS.load(Ordering::Relaxed), 0);
}

#[test]
fn the_lock_memory_switch_needs_a_debug_build_the_test_driver_and_a_number() {
    use cachyq_engine::native::graph::lock_memory_after;
    assert_eq!(lock_memory_after(true, Some("20"), Some("1")), Some(20));
    assert_eq!(lock_memory_after(true, Some(" 0 "), Some("1")), Some(0));
    assert_eq!(lock_memory_after(false, Some("20"), Some("1")), None);
    assert_eq!(lock_memory_after(true, Some("20"), None), None);
    assert_eq!(lock_memory_after(true, Some("yes"), Some("1")), None);
    assert_eq!(lock_memory_after(true, None, Some("1")), None);
}
