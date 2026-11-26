//! The test-only stall switch (a debug build only): with
//! `CACHYQ_TEST_STALL_AFTER_MS=N` and `CACHYQ_TEST_DRIVER=1` the engine's
//! audio thread stands still for 200 ms, once, N ms after the engine reaches
//! "running", for WIN-07 with the real engine (chapter 90). In a file of
//! its own: it sets the variables for the whole test process.

#![cfg(all(native_backend, debug_assertions))]

mod fixtures;

use std::thread;
use std::time::{Duration, Instant};

use cachyq_engine::native::clap::Processing;
use cachyq_engine::native::control::{stall_after, STALL_AFTER_VAR};
use cachyq_engine::native::fake::{FakeDeviceSpec, FakeSystem};
use cachyq_engine::native::graph::Engine;
use cachyq_engine::native::seams::{Flow, Role};
use cachyq_engine::native::spawn_with;
use cachyq_protocol::{EngineCommand, EngineEvent, StripKind};
use fixtures::scratch;

#[test]
fn the_switch_needs_both_variables_and_a_whole_number() {
    assert_eq!(stall_after(Some("2000"), Some("1")), Some(Duration::from_secs(2)));
    assert_eq!(stall_after(Some("2000"), None), None);
    assert_eq!(stall_after(Some("2000"), Some("0")), None);
    assert_eq!(stall_after(None, Some("1")), None);
    assert_eq!(stall_after(Some("2 s"), Some("1")), None);
}

#[test]
fn a_thrown_switch_stops_the_audio_thread_once_for_200_ms() {
    std::env::set_var(STALL_AFTER_VAR, "300");
    std::env::set_var("CACHYQ_TEST_DRIVER", "1");
    let sys = FakeSystem::new();
    sys.add_device("{hw}.speakers", "Speakers (Realtek)", Flow::Render, FakeDeviceSpec::default());
    for role in Role::ALL {
        sys.set_default(Flow::Render, role, "{hw}.speakers");
    }
    let mut seams = sys.seams(scratch("native-stall"));
    let engine = Engine::new(sys.block_clock(), Some(sys.stream_opener()));
    let probe = engine.probe();
    seams.audio = Box::new(Processing::new(engine, None));
    let h = spawn_with(seams);
    let first = loop {
        match h.evt_rx.recv_timeout(Duration::from_secs(10)).expect("a first snapshot") {
            EngineEvent::State(s) => break s,
            _ => continue,
        }
    };
    // The audio thread and the speakers' stream wait on the counter.
    sys.await_waiters(2);
    sys.run_periods(5);
    let (late, skipped) = (probe.late_blocks(), probe.skipped_blocks());
    let started = Instant::now();
    let system = first.strips.iter().find(|s| s.kind == StripKind::Virtual).expect("a virtual strip");
    let key = format!("cachyq.strip.{}", system.id);
    assert!(sys.play_sine(&key, 1000.0, 0.5));

    // Blocks run on fake time; the stall stands still for 200 ms of it.
    while probe.late_blocks() == late {
        assert!(started.elapsed() < Duration::from_secs(10), "the audio thread never stood still");
        sys.run_periods(1);
        thread::sleep(Duration::from_millis(1));
        while h.evt_rx.try_recv().is_ok() {}
    }
    assert!(started.elapsed() >= Duration::from_millis(250), "not before the delay: {:?}", started.elapsed());
    // 200 ms is 20 periods: two run back to back, the rest are skipped.
    assert_eq!(probe.skipped_blocks() - skipped, 19);
    // Once only.
    for _ in 0..100 {
        sys.run_periods(1);
        thread::sleep(Duration::from_millis(2));
        while h.evt_rx.try_recv().is_ok() {}
    }
    assert_eq!(probe.late_blocks() - late, 1, "the switch stops the thread once");
    assert_eq!(sys.counters(&key).unwrap().free_runs, 1, "the driver free-ran once on the strip's endpoint");

    h.cmd_tx.send(EngineCommand::Shutdown).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.evt_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).is_ok() {}
}
