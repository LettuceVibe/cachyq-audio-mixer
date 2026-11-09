//! Helpers shared by the tests that run the whole engine against the private
//! PipeWire daemon (`make test-audio`): start it, wait for what it announces,
//! stop it.
#![allow(dead_code)] // each test file uses a different part

use std::time::{Duration, Instant};

use cachyq_engine::engine::EngineHandle;
use cachyq_protocol::{AppState, EngineCommand, EngineEvent};

/// Guard against running these against the user's live audio session.
pub fn require_private_daemon() {
    assert!(
        std::env::var("CACHYQ_TEST_DAEMON").as_deref() == Ok("1"),
        "CACHYQ_TEST_DAEMON is not 1: these tests create PipeWire devices and must run \
         inside the private-daemon harness (make test-audio), not as plain ignored tests"
    );
}

/// Start from no profiles at all: the test files of one run share the
/// harness's throwaway config dir, and one test's profiles (or its last-opened
/// profile) must not shape the next one's. Wipes only that throwaway dir.
pub fn fresh_config() {
    require_private_daemon();
    let dir = cachyq_engine::persist::config_dir();
    assert!(
        dir.to_string_lossy().contains("cachyq-audio-mixer-test."),
        "refusing to wipe {}: not the harness's throwaway config dir",
        dir.display()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The next state snapshot (within 20 s) that satisfies `ok`.
pub fn wait_for(engine: &EngineHandle, what: &str, ok: impl Fn(&AppState) -> bool) -> AppState {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
        match engine.evt_rx.recv_timeout(left) {
            Ok(EngineEvent::State(s)) if ok(&s) => return s,
            Ok(_) => {}
            Err(_) => panic!("timed out waiting for {what}"),
        }
    }
}

/// Poll `f` for up to 3 s. The engine announces a change a moment before some
/// files are rewritten, so a test that reads a file waits for it.
pub fn eventually<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "gave up after 3 s waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

pub fn send(engine: &EngineHandle, cmd: EngineCommand) {
    engine.cmd_tx.send(cmd).unwrap_or_else(|_| panic!("engine thread is gone"));
}

/// Stop an engine and give its modules time to unload before the next starts
/// (node names repeat between runs).
pub fn stop(engine: EngineHandle) {
    let _ = engine.cmd_tx.send(EngineCommand::Shutdown); // already gone is fine
    std::thread::sleep(Duration::from_millis(800));
}
