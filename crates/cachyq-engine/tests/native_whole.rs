//! The whole native engine, its control thread and its real audio thread,
//! on the fakes (tier U): the control-thread parts of WIN-30 and WIN-31
//! (chapter 70 §2.1, §2.3). The audio side's own parts are in
//! `native_audio.rs`. Runs with `--features native` on Linux and in every
//! test run on Windows.

#![cfg(native_backend)]

mod fixtures;

use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use cachyq_engine::engine::EngineHandle;
use cachyq_engine::native::clap::Processing;
use cachyq_engine::native::fake::{DriverCall, FakeDeviceSpec, FakeSystem, FAKE_PERIOD};
use cachyq_engine::native::graph::Engine;
use cachyq_engine::native::seams::{Flow, Role};
use cachyq_engine::native::spawn_with;
use cachyq_protocol::{AppState, EngineCommand, EngineEvent, StripKind};
use fixtures::scratch;

const SPEAKERS: &str = "{hw}.speakers";
const MIC: &str = "{hw}.mic";
const SLOW_MIC: &str = "{hw}.slow-mic";

/// Every log line of this file's tests (they run in parallel, so a test
/// looks only for lines it alone can cause).
fn logs() -> &'static Mutex<Vec<String>> {
    static LOGS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    LOGS.get_or_init(|| {
        struct Capture;
        impl log::Log for Capture {
            fn enabled(&self, _: &log::Metadata) -> bool {
                true
            }
            fn log(&self, r: &log::Record) {
                logs().lock().unwrap_or_else(|e| e.into_inner()).push(format!("{} {}", r.level(), r.args()));
            }
            fn flush(&self) {}
        }
        let _ = log::set_logger(Box::leak(Box::new(Capture)));
        log::set_max_level(log::LevelFilter::Trace);
        Mutex::new(Vec::new())
    })
}

fn logged_count(needle: &str) -> usize {
    logs().lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|l| l.contains(needle)).count()
}

/// Speakers and a microphone, both the defaults, served by the fake; the
/// engine with its real graph behind the Windows audio link (no plug-in
/// bundle: the stages pass audio through).
fn start(sys: &FakeSystem, name: &str) -> EngineHandle {
    let _ = logs();
    sys.add_device(SPEAKERS, "Speakers (Realtek)", Flow::Render, FakeDeviceSpec::default());
    sys.add_device(MIC, "Microphone (USB)", Flow::Capture, FakeDeviceSpec::default());
    for role in Role::ALL {
        sys.set_default(Flow::Render, role, SPEAKERS);
    }
    sys.set_default(Flow::Capture, Role::Console, MIC);
    let mut seams = sys.seams(scratch(name));
    seams.audio = Box::new(Processing::new(Engine::new(sys.block_clock(), Some(sys.stream_opener())), None));
    spawn_with(seams)
}

fn next_state(h: &EngineHandle, within: Duration) -> Option<AppState> {
    let deadline = Instant::now() + within;
    loop {
        match h.evt_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(EngineEvent::State(s)) => return Some(s),
            Ok(_) => continue,
            Err(_) => return None,
        }
    }
}

fn state_where(h: &EngineHandle, what: &str, within: Duration, f: impl Fn(&AppState) -> bool) -> AppState {
    let deadline = Instant::now() + within;
    while let Some(s) = next_state(h, deadline.saturating_duration_since(Instant::now())) {
        if f(&s) {
            return s;
        }
    }
    panic!("no snapshot with {what} within {within:?}");
}

fn shutdown(h: EngineHandle) {
    h.cmd_tx.send(EngineCommand::Shutdown).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match h.evt_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(_) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            Err(_) => panic!("the event stream did not end"),
        }
    }
}

/// Throws the test switch and steps fake time until the audio thread has
/// died `deaths` times in all; returns when the death was logged.
fn kill_audio_thread(sys: &FakeSystem, deaths: usize) -> Instant {
    sys.panic_audio_thread();
    let began = Instant::now();
    while logged_count("the audio thread died (it panicked: the test switch ended the audio thread)") < deaths {
        sys.advance_clock(FAKE_PERIOD);
        assert!(began.elapsed() < Duration::from_secs(10), "the audio thread did not die");
        thread::sleep(Duration::from_millis(1));
    }
    began
}

#[test]
fn win30_a_dead_audio_thread_is_started_again_then_left_stopped() {
    let sys = FakeSystem::new();
    let h = start(&sys, "native-whole-win30");
    let first = next_state(&h, Duration::from_secs(10)).expect("a first snapshot");
    // The audio thread and the two hardware streams wait on the counter.
    sys.await_waiters(3);
    let system = first.strips.iter().find(|s| s.kind == StripKind::Virtual).expect("a virtual strip");
    let at = first.strips.iter().position(|s| s.id == system.id).unwrap();
    let key = format!("cachyq.strip.{}", system.id);
    assert!(sys.play_sine(&key, 1000.0, 0.5));
    sys.run_periods(5);
    let calls = sys.calls().len();

    // The first death: a new thread runs on the same mixer within 250 ms.
    let switched = kill_audio_thread(&sys, 1);
    let restart = "the test switch ended the audio thread); starting it again";
    while logged_count(restart) < 1 {
        assert!(switched.elapsed() < Duration::from_secs(2), "not started again");
        thread::sleep(Duration::from_millis(1));
    }
    let took = switched.elapsed();
    // The control thread notices at its next housekeeping, every 250 ms;
    // the rest is the test's own stepping and scheduling.
    assert!(took <= Duration::from_millis(250) + Duration::from_millis(60), "started again after {took:?}");
    sys.await_waiters(3);
    assert!(
        !sys.calls()[calls..].iter().any(|c| matches!(c, DriverCall::Remove(_) | DriverCall::RemoveAll | DriverCall::Close)),
        "the endpoints were never removed"
    );
    sys.run_periods(5);

    // Two more quick deaths: the third is the last; it is not started again.
    kill_audio_thread(&sys, 2);
    let deadline = Instant::now() + Duration::from_secs(2);
    while logged_count(restart) < 2 {
        assert!(Instant::now() < deadline, "not started again after the second death");
        thread::sleep(Duration::from_millis(1));
    }
    sys.await_waiters(3);
    kill_audio_thread(&sys, 3);
    let stopped = "it is not started again and the mixer stays silent";
    let deadline = Instant::now() + Duration::from_secs(2);
    while logged_count(stopped) < 1 {
        assert!(Instant::now() < deadline, "the third death was not logged as the last");
        thread::sleep(Duration::from_millis(1));
    }
    thread::sleep(Duration::from_millis(600));
    assert_eq!(logged_count(stopped), 1, "one error line");
    assert_eq!(logged_count(restart), 2);

    // The engine still answers commands. Meters are on from the start, so
    // the frames sent so far (some silent, from the gaps between deaths,
    // and some loud, from the threads between them) are still queued: they
    // are turned off first, and the strip's snapshot comes after the last
    // of those frames, so everything before it is skipped.
    h.cmd_tx.send(EngineCommand::SetMetersEnabled { on: false }).unwrap();
    let before = first.strips.len();
    h.cmd_tx.send(EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false }).unwrap();
    state_where(&h, "one strip more", Duration::from_secs(5), |s| s.strips.len() == before + 1);

    // Turned on again, what was measured before is thrown away: every
    // frame shows silence, though the program still plays.
    h.cmd_tx.send(EngineCommand::SetMetersEnabled { on: true }).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut frames = 0;
    while frames < 4 {
        assert!(Instant::now() < deadline, "no meter frames");
        sys.advance_clock(FAKE_PERIOD);
        if let Ok(EngineEvent::Meters(frame)) = h.evt_rx.recv_timeout(Duration::from_millis(50)) {
            let level = frame.strips.get(at).copied().expect("the strip's meter");
            assert!(level.iter().all(|l| *l <= -89.0), "silence, not {level:?}");
            frames += 1;
        }
    }
    shutdown(h);
}

#[test]
fn win31_a_strip_on_a_slow_device_is_offline_until_its_stream_opens() {
    let sys = FakeSystem::new();
    let h = start(&sys, "native-whole-win31");
    let first = next_state(&h, Duration::from_secs(10)).expect("a first snapshot");
    sys.await_waiters(3);
    sys.add_device(SLOW_MIC, "Slow microphone (USB)", Flow::Capture, FakeDeviceSpec::default());
    sys.hang_device(SLOW_MIC, true);
    h.cmd_tx.send(EngineCommand::AddStrip { kind: StripKind::Hardware, mini: false }).unwrap();
    let added = state_where(&h, "one strip more", Duration::from_secs(5), |s| s.strips.len() == first.strips.len() + 1);
    let strip = added.strips.last().unwrap().id;

    // The open takes 1 s; the snapshot does not wait for it.
    let asked = Instant::now();
    h.cmd_tx.send(EngineCommand::SetStripDevice { strip, device: Some(SLOW_MIC.into()) }).unwrap();
    let st = state_where(&h, "the strip on the slow microphone", Duration::from_secs(5), |s| {
        s.strips.iter().any(|x| x.id == strip && x.hw_key.as_deref() == Some(SLOW_MIC))
    });
    let took = asked.elapsed();
    assert!(took <= Duration::from_millis(500) + Duration::from_millis(100), "the snapshot came after {took:?}");
    assert!(!st.strips.iter().find(|x| x.id == strip).unwrap().online, "offline while the open has not answered");

    let release = sys.clone();
    let opener = thread::spawn(move || {
        thread::sleep(Duration::from_secs(1).saturating_sub(asked.elapsed()));
        release.hang_device(SLOW_MIC, false);
    });
    // Online when the open answers (the control thread looks at every
    // housekeeping, 250 ms apart).
    state_where(&h, "the strip online", Duration::from_secs(5), |s| s.strips.iter().any(|x| x.id == strip && x.online));
    assert!(asked.elapsed() >= Duration::from_secs(1), "not before the open answered");
    assert!(asked.elapsed() <= Duration::from_millis(1400), "online {:?} after the ask", asked.elapsed());
    opener.join().unwrap();
    shutdown(h);
}
