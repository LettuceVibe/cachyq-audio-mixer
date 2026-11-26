//! The test-only crash switch (a debug build only): with
//! `CACHYQ_TEST_ABORT_AFTER_MS=N` and `CACHYQ_TEST_DRIVER=1` the engine ends
//! the whole process N ms after it reaches "running", the audio thread in
//! mid-block, for WIN-05's crash case (chapter 70). The process that crashes
//! is a second copy of this test binary, started by the test.

#![cfg(all(native_backend, debug_assertions))]

mod fixtures;

use std::process::Command;
use std::time::{Duration, Instant};

use cachyq_engine::native::clap::Processing;
use cachyq_engine::native::control::{abort_after, ABORT_AFTER_VAR};
use cachyq_engine::native::fake::{FakeDeviceSpec, FakeSystem, FAKE_PERIOD};
use cachyq_engine::native::graph::Engine;
use cachyq_engine::native::seams::{Flow, Role};
use cachyq_engine::native::spawn_with;
use cachyq_engine::steps::StartStep;
use cachyq_protocol::EngineEvent;
use fixtures::scratch;

/// Set only in the second copy, which runs the crashing engine.
const CHILD_VAR: &str = "CACHYQ_TEST_ABORT_CHILD";
const RUNNING: &str = "child: the engine is running";
const SURVIVED: &str = "child: the engine is still alive";

#[test]
fn the_switch_needs_both_variables_and_a_whole_number() {
    assert_eq!(abort_after(Some("1500"), Some("1")), Some(Duration::from_millis(1500)));
    assert_eq!(abort_after(Some("0"), Some("1")), Some(Duration::ZERO));
    assert_eq!(abort_after(Some("604800000"), Some("1")), Some(Duration::from_secs(7 * 24 * 3600)), "a week at most");
    assert_eq!(abort_after(Some("1500"), None), None, "not without the test-machine switch");
    assert_eq!(abort_after(Some("1500"), Some("0")), None);
    assert_eq!(abort_after(None, Some("1")), None);
    for bad in ["", "-5", "1.5", "1500 ", " 1500", "+1", "soon", "99999999999999999999999", "604800001"] {
        assert_eq!(abort_after(Some(bad), Some("1")), None, "{bad:?}");
    }
}

/// The second copy's part: an engine with its real audio thread on the
/// fakes, kept busy until the switch ends the process.
#[test]
fn child_engine_that_the_switch_ends() {
    if std::env::var(CHILD_VAR).as_deref() != Ok("1") {
        return;
    }
    let sys = FakeSystem::new();
    sys.add_device("{hw}.speakers", "Speakers (Realtek)", Flow::Render, FakeDeviceSpec::default());
    for role in Role::ALL {
        sys.set_default(Flow::Render, role, "{hw}.speakers");
    }
    let mut seams = sys.seams(scratch("native-abort"));
    seams.audio = Box::new(Processing::new(Engine::new(sys.block_clock(), Some(sys.stream_opener())), None));
    let h = spawn_with(seams);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match h.evt_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(EngineEvent::State(_)) => break,
            Ok(_) => {}
            Err(_) => assert!(Instant::now() < deadline, "no first snapshot"),
        }
    }
    while h.steps.read().0 != StartStep::Running {
        assert!(Instant::now() < deadline, "never running");
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("{RUNNING}");
    // Blocks keep running until the process ends.
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        sys.advance_clock(FAKE_PERIOD);
        std::thread::sleep(Duration::from_millis(1));
        while h.evt_rx.try_recv().is_ok() {}
    }
    println!("{SURVIVED}");
}

#[test]
fn a_thrown_switch_ends_the_process_after_it_reaches_running() {
    if std::env::var(CHILD_VAR).is_ok() {
        return;
    }
    let started = Instant::now();
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_engine_that_the_switch_ends", "--nocapture", "--test-threads=1"])
        .env(CHILD_VAR, "1")
        .env(ABORT_AFTER_VAR, "400")
        .env("CACHYQ_TEST_DRIVER", "1")
        .output()
        .unwrap();
    let took = started.elapsed();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains(RUNNING), "the child reached running first: {stdout}");
    assert!(!stdout.contains(SURVIVED), "the child was ended: {stdout}");
    assert!(!out.status.success(), "an abnormal end, not {:?}", out.status);
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(out.status.signal(), Some(6), "ended by abort (SIGABRT), not {:?}", out.status);
    }
    // Rust's abort on Windows is a fast fail: STATUS_STACK_BUFFER_OVERRUN.
    #[cfg(windows)]
    assert_eq!(out.status.code().map(|c| c as u32), Some(0xC000_0409), "ended by abort, not {:?}", out.status);
    assert!(took < Duration::from_secs(5), "ended after {took:?}");
}

#[test]
fn without_the_test_machine_switch_the_process_lives_on() {
    if std::env::var(CHILD_VAR).is_ok() {
        return;
    }
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_engine_that_the_switch_ends", "--nocapture", "--test-threads=1"])
        .env(CHILD_VAR, "1")
        .env(ABORT_AFTER_VAR, "400")
        .env_remove("CACHYQ_TEST_DRIVER")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains(SURVIVED), "the child lived to the end: {stdout}");
    assert!(out.status.success(), "{:?}", out.status);
}
