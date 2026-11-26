//! The test-only stuck-engine switch (a debug build only): with
//! `CACHYQ_TEST_HANG_OPEN=1` and `CACHYQ_TEST_DRIVER=1` the engine stops at
//! "opening the driver" before touching the driver and never answers, so the
//! shell's stuck-engine restart (chapter 30 §7.17, chapter 70 §3.6) can be
//! seen on a Windows machine. In a file of its own: it sets the variables
//! for the whole test process.

#![cfg(all(native_backend, debug_assertions))]

mod fixtures;

use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use cachyq_engine::native::control::{hang_asked, HANG_OPEN_VAR};
use cachyq_engine::native::fake::FakeSystem;
use cachyq_engine::native::spawn_with;
use cachyq_engine::steps::StartStep;
use cachyq_protocol::EngineCommand;
use fixtures::scratch;

#[test]
fn the_switch_needs_both_variables() {
    assert!(hang_asked(Some("1"), Some("1")));
    assert!(!hang_asked(Some("1"), None), "not without the test-machine switch");
    assert!(!hang_asked(Some("1"), Some("0")));
    assert!(!hang_asked(None, Some("1")));
    assert!(!hang_asked(Some("yes"), Some("1")));
}

#[test]
fn a_thrown_switch_leaves_the_engine_stuck_at_opening_the_driver() {
    std::env::set_var(HANG_OPEN_VAR, "1");
    std::env::set_var("CACHYQ_TEST_DRIVER", "1");
    let sys = FakeSystem::new();
    let h = spawn_with(sys.seams(scratch("native-hang")));
    match h.evt_rx.recv_timeout(Duration::from_millis(500)) {
        Err(RecvTimeoutError::Timeout) => {}
        other => panic!("a stuck engine sends nothing, not {other:?}"),
    }
    assert_eq!(h.steps.read().0, StartStep::OpeningDriver);
    assert!(sys.calls().is_empty(), "the driver is never touched: {:?}", sys.calls());
    // The shutdown command is not answered: the queue does not end.
    h.cmd_tx.send(EngineCommand::Shutdown).unwrap();
    match h.evt_rx.recv_timeout(Duration::from_secs(1)) {
        Err(RecvTimeoutError::Timeout) => {}
        other => panic!("the queue stays open after the shutdown command, not {other:?}"),
    }
}
