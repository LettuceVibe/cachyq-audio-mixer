//! The test-only soak switch (a debug build only): with
//! `CACHYQ_TEST_SOAK_EVERY_S=N` and `CACHYQ_TEST_DRIVER=1` the engine adds
//! a virtual strip, renames it and removes it again every N seconds, for
//! WIN-10's 24-hour soak (chapter 90). In a file of its own: it sets the
//! variables for the whole test process.

#![cfg(all(native_backend, debug_assertions))]

mod fixtures;

use std::time::{Duration, Instant};

use cachyq_engine::native::control::{soak_every, SOAK_EVERY_VAR};
use cachyq_engine::native::fake::{DriverCall, FakeSystem};
use cachyq_engine::native::spawn_with;
use cachyq_protocol::{AppState, EngineCommand, EngineEvent};
use fixtures::scratch;

#[test]
fn the_switch_needs_both_variables_and_room_for_its_steps() {
    assert_eq!(soak_every(Some("600"), Some("1")), Some(Duration::from_secs(600)));
    assert_eq!(soak_every(Some("11"), Some("1")), Some(Duration::from_secs(11)));
    assert_eq!(soak_every(Some("10"), Some("1")), None, "two 5 s steps need more than 10 s");
    assert_eq!(soak_every(Some("600"), None), None);
    assert_eq!(soak_every(None, Some("1")), None);
    assert_eq!(soak_every(Some("99999999999999999"), Some("1")), None);
}

fn states_until(h: &cachyq_engine::engine::EngineHandle, within: Duration, mut f: impl FnMut(&AppState) -> bool) -> bool {
    let deadline = Instant::now() + within;
    while let Ok(ev) = h.evt_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        if let EngineEvent::State(s) = ev {
            if f(&s) {
                return true;
            }
        }
    }
    false
}

#[test]
fn a_thrown_switch_adds_renames_and_removes_a_strip_every_period() {
    std::env::set_var(SOAK_EVERY_VAR, "11");
    std::env::set_var("CACHYQ_TEST_DRIVER", "1");
    let sys = FakeSystem::new();
    let h = spawn_with(sys.seams(scratch("native-soak")));
    let mut starter = 0;
    assert!(states_until(&h, Duration::from_secs(10), |s| {
        starter = s.strips.len();
        true
    }));
    let started = Instant::now();

    for cycle in 1..=2u64 {
        let label = format!("Soak {cycle}");
        let mut added = None;
        assert!(states_until(&h, Duration::from_secs(15), |s| {
            added = (s.strips.len() == starter + 1).then(|| s.strips.last().unwrap().id);
            added.is_some()
        }), "cycle {cycle}: a strip added");
        let at = started.elapsed();
        println!("cycle {cycle}: added after {at:?}");
        let expected = Duration::from_secs(11 * cycle);
        assert!(at + Duration::from_millis(300) >= expected && at <= expected + Duration::from_secs(1), "cycle {cycle} added at {at:?}");
        let id = added.unwrap();
        assert!(states_until(&h, Duration::from_secs(7), |s| s.strips.iter().any(|x| x.id == id && x.label == label)), "cycle {cycle}: renamed");
        assert!(states_until(&h, Duration::from_secs(7), |s| s.strips.len() == starter), "cycle {cycle}: removed");
    }
    // The driver saw one endpoint made and one removed per cycle, all renamed in between.
    let creates = sys.calls().iter().filter(|c| matches!(c, DriverCall::Create { .. })).count();
    let removes = sys.calls().iter().filter(|c| matches!(c, DriverCall::Remove(_))).count();
    println!("driver calls: {creates} creates, {removes} removes");
    assert!(removes >= 2, "{removes} removes");

    h.cmd_tx.send(EngineCommand::Shutdown).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.evt_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).is_ok() {}
}
