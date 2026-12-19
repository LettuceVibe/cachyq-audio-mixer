//! Group S: the desktop shell with a fake engine handle and a fake clock
//! (chapter 90 §3.10; chapter 30 §7). Nothing here opens a window or starts
//! an engine.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cachyq_protocol::{AppState, EngineCommand, EngineEvent, MeterFrame, UiPrefs};
use cachyq_shell::exit::{leave, wait_for_end, EXIT_WAIT_CAP};
#[cfg(target_os = "linux")]
use cachyq_shell::nvidia::env_overrides;
use cachyq_shell::prefs::{self, PrefsFile};
use cachyq_shell::pump::{run_pump, Emitter};
use cachyq_shell::state_cell::LatestState;
use cachyq_shell::restart::{self, restart_args, restart_env, wait_for_claim, CLAIM_WAIT};
use cachyq_shell::supervisor::{forward, Action, CommandSink, Supervisor, START_RETRIES};
use std::ffi::OsString;
use cachyq_shell::window_policy::*;
use cachyq_shell::{ENGINE_NOT_READY, ENGINE_UNAVAILABLE};

const STEP: u64 = 100;

/// Ticks the supervisor every 100 ms from `from` (exclusive) to `to`
/// (inclusive), recording (time, action). `on_time` may feed events.
fn run(
    sup: &mut Supervisor,
    from: u64,
    to: u64,
    log: &mut Vec<(u64, Action)>,
    mut on_time: impl FnMut(u64, &mut Supervisor, &mut Vec<(u64, Action)>),
) {
    let mut t = from + STEP;
    while t <= to {
        on_time(t, sup, log);
        for a in sup.tick(t) {
            log.push((t, a));
        }
        t += STEP;
    }
}

fn times_of(log: &[(u64, Action)], want: Action) -> Vec<u64> {
    log.iter().filter(|(_, a)| *a == want).map(|(t, _)| *t).collect()
}

fn notices(log: &[(u64, Action)]) -> Vec<(u64, u8, u8)> {
    log.iter()
        .filter_map(|(t, a)| match a {
            Action::StartRetryNotice { retry, of } => Some((*t, *retry, *of)),
            _ => None,
        })
        .collect()
}

/// A fake engine whose queue closes `close_after` ms after it is told to
/// shut down (never, with `None`).
fn engine_closes(close_after: Option<u64>) -> impl FnMut(u64, &mut Supervisor, &mut Vec<(u64, Action)>) {
    let mut close_at: Option<u64> = None;
    let mut seen = 0usize;
    move |t, sup, log| {
        // Look at what the supervisor did since the last call.
        for (at, a) in &log[seen..] {
            if *a == Action::ShutdownEngine {
                close_at = close_after.map(|d| at + d);
            }
        }
        seen = log.len();
        if let Some(c) = close_at.filter(|&c| t >= c) {
            close_at = None;
            // Reported at the moment the queue closed.
            for a in sup.on_stream_end(c) {
                log.push((t, a));
            }
        }
    }
}

#[test]
fn s01_start_retries_then_exit() {
    assert_eq!(START_RETRIES, 4);
    let mut sup = Supervisor::new(0, true);
    let mut log = Vec::new();
    run(&mut sup, 0, 14_900, &mut log, engine_closes(Some(300)));
    assert_eq!(sup.start_retry(), 0, "no retry before 15 s");
    run(&mut sup, 14_900, 80_000, &mut log, engine_closes(Some(300)));
    assert_eq!(notices(&log), [(15_000, 1, 4), (30_000, 2, 4), (45_000, 3, 4), (60_000, 4, 4)]);
    let shut = times_of(&log, Action::ShutdownEngine);
    assert_eq!(&shut[..4], [15_000, 30_000, 45_000, 60_000]);
    let spawned = times_of(&log, Action::SpawnEngine);
    // Queue closed 300 ms after the shutdown, then 800 ms more.
    assert_eq!(spawned, [16_100, 31_100, 46_100, 61_100]);
    // Hidden window: each new engine is told meters are off, right after it starts.
    for t in &spawned {
        let i = log.iter().position(|(at, a)| at == t && *a == Action::SpawnEngine).unwrap();
        assert_eq!(log[i + 1], (*t, Action::MetersEnabled(false)));
    }
    assert_eq!(times_of(&log, Action::Exit), [75_000]);
    assert_eq!(sup.start_retry(), 4);
}

#[test]
fn s01_a_shown_window_sends_no_meter_command() {
    let mut sup = Supervisor::new(0, false);
    let mut log = Vec::new();
    run(&mut sup, 0, 20_000, &mut log, engine_closes(Some(0)));
    assert!(times_of(&log, Action::MetersEnabled(false)).is_empty());
    assert_eq!(times_of(&log, Action::SpawnEngine), [15_800]);
}

#[test]
fn s02_a_late_snapshot_ends_the_retries() {
    let mut sup = Supervisor::new(0, false);
    let mut log = Vec::new();
    run(&mut sup, 0, 40_000, &mut log, engine_closes(Some(300)));
    for a in sup.on_snapshot(40_000) {
        log.push((40_000, a));
    }
    run(&mut sup, 40_000, 90_000, &mut log, engine_closes(Some(300)));
    assert_eq!(notices(&log).iter().map(|n| n.0).collect::<Vec<_>>(), [15_000, 30_000]);
    assert!(times_of(&log, Action::Exit).is_empty());
    assert_eq!(sup.start_retry(), 2);
}

#[test]
fn s03_a_stuck_engine_restarts_instead_of_waiting_to_75_s() {
    // Chapter 30 §7.17 (owner decision, 2026-11-10): the first engine never
    // ends its queue; 5 s after retry 1's shutdown the application restarts.
    let mut sup = Supervisor::new(0, false);
    let mut log = Vec::new();
    run(&mut sup, 0, 80_000, &mut log, engine_closes(None));
    assert_eq!(times_of(&log, Action::Restart), [20_000]);
    assert!(times_of(&log, Action::SpawnEngine).is_empty(), "no engine is spawned for retry 1");
    assert!(times_of(&log, Action::Exit).is_empty(), "not still waiting at 75 s");
    assert!(times_of(&log, Action::StuckExit).is_empty());
    assert_eq!(notices(&log).len(), 1, "nothing after the restart");
}

#[test]
fn s04_get_state_waits_for_a_snapshot() {
    let latest = LatestState::new();
    let mut slept = Vec::new();
    let r = latest.get_waiting(|d| slept.push(d));
    assert_eq!(r, Err(ENGINE_NOT_READY.to_string()));
    assert_eq!(slept.len(), 50);
    assert!(slept.iter().all(|d| *d == Duration::from_millis(100)));

    let latest = LatestState::new();
    let elapsed = Cell::new(Duration::ZERO);
    let snapshot = AppState { profile_name: "Default".into(), ..AppState::default() };
    let r = latest.get_waiting(|d| {
        elapsed.set(elapsed.get() + d);
        if elapsed.get() >= Duration::from_secs(2) {
            latest.store(snapshot.clone());
        }
    });
    assert_eq!(r, Ok(snapshot));
    assert!(elapsed.get() <= Duration::from_millis(2100));
}

struct GoneEngine;
impl CommandSink for GoneEngine {
    fn send(&self, _cmd: EngineCommand) -> Result<(), ()> {
        Err(())
    }
}

struct LiveEngine(RefCell<Vec<EngineCommand>>);
impl CommandSink for LiveEngine {
    fn send(&self, cmd: EngineCommand) -> Result<(), ()> {
        self.0.borrow_mut().push(cmd);
        Ok(())
    }
}

#[test]
fn s05_commands_without_an_engine_fail() {
    assert_eq!(forward(None, EngineCommand::RestartEngine), Err(ENGINE_UNAVAILABLE.to_string()));
    assert_eq!(forward(Some(&GoneEngine), EngineCommand::RestartEngine), Err(ENGINE_UNAVAILABLE.to_string()));
    let live = LiveEngine(RefCell::new(vec![]));
    assert_eq!(forward(Some(&live), EngineCommand::ResetMixer), Ok(()));
    assert_eq!(live.0.borrow().as_slice(), [EngineCommand::ResetMixer]);

    // While an engine is being replaced the supervisor reports none.
    let mut sup = Supervisor::new(0, false);
    assert!(sup.engine_available());
    let mut log = Vec::new();
    run(&mut sup, 0, 15_000, &mut log, |_, _, _| {});
    assert!(!sup.engine_available(), "between shutdown and spawn");
}

#[test]
fn s06_window_events() {
    let args = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let close = on_close_request(true);
    for a in [WindowAction::PreventClose, WindowAction::Hide, WindowAction::MetersEnabled(false)] {
        assert!(close.contains(&a), "close: {close:?}");
    }
    // No tray: minimised, meters left on, never hidden (chapter 30 §7.5).
    let close = on_close_request(false);
    assert_eq!(close, [WindowAction::PreventClose, WindowAction::Minimize]);
    let missing = on_tray_missing_while_hidden();
    for a in [WindowAction::Show, WindowAction::Minimize, WindowAction::MetersEnabled(true)] {
        assert!(missing.contains(&a), "tray missing: {missing:?}");
    }
    let show = on_show_mixer();
    for a in [WindowAction::Show, WindowAction::Focus, WindowAction::MetersEnabled(true)] {
        assert!(show.contains(&a), "show: {show:?}");
    }
    let hidden = on_start(&args(&["mixer", "--minimized"]));
    assert!(hidden.contains(&WindowAction::Hide) && hidden.contains(&WindowAction::MetersEnabled(false)));
    let normal = on_start(&args(&["mixer"]));
    assert!(!normal.contains(&WindowAction::Hide));
    let again = on_second_launch(&args(&["mixer"]));
    assert!(again.contains(&WindowAction::Show) && again.contains(&WindowAction::MetersEnabled(true)));
    assert!(on_second_launch(&args(&["mixer", "--minimized"])).is_empty());
}

#[test]
fn s07_exit_sends_shutdown_then_waits_for_the_stream() {
    // The shutdown command goes first, then one wait capped at 2 s.
    let order = RefCell::new(Vec::new());
    let ended = leave(
        || order.borrow_mut().push("shutdown".to_string()),
        |cap| {
            order.borrow_mut().push(format!("wait {}", cap.as_millis()));
            true
        },
    );
    assert!(ended);
    assert_eq!(order.into_inner(), ["shutdown", "wait 2000"]);
    assert_eq!(EXIT_WAIT_CAP, Duration::from_secs(2));
}

#[test]
fn s07_exit_ends_when_the_stream_ends() {
    // The pump finishes 150 ms after the shutdown: the exit follows at once,
    // not before and not at the cap.
    let (tx, rx) = mpsc::channel::<()>();
    let start = Instant::now();
    let ended = leave(
        || {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(150));
                let _ = tx.send(());
            });
        },
        |cap| wait_for_end(&rx, cap),
    );
    let took = start.elapsed();
    assert!(ended);
    assert!(took >= Duration::from_millis(150), "not before the stream ended: {took:?}");
    assert!(took < Duration::from_millis(1_000), "not held to the cap: {took:?}");

    // A pump that goes away without a word also counts as ended.
    let (tx, rx) = mpsc::channel::<()>();
    drop(tx);
    assert!(wait_for_end(&rx, EXIT_WAIT_CAP));
}

#[test]
fn s07_exit_gives_up_at_two_seconds() {
    // An engine whose stream never ends holds the exit for the cap and no more.
    let (_tx, rx) = mpsc::channel::<()>();
    let start = Instant::now();
    let ended = leave(|| {}, |cap| wait_for_end(&rx, cap));
    let took = start.elapsed();
    assert!(!ended);
    assert!(took >= Duration::from_secs(2), "{took:?}");
    assert!(took < Duration::from_millis(2_500), "{took:?}");
}

fn fake_root(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("shell-nvidia").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// The NVIDIA settings are Linux's (chapter 70 §3: 7.11 does not apply).
#[cfg(target_os = "linux")]
#[test]
fn s08_nvidia_webkit_settings() {
    let unset = |_: &str| None;
    let all = vec![
        ("WEBKIT_DISABLE_DMABUF_RENDERER", "0"),
        ("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1"),
        ("WEBKIT_SKIA_ENABLE_CPU_RENDERING", "1"),
    ];

    let plain = fake_root("plain");
    assert_eq!(env_overrides(unset, &plain), vec![], "other GPUs get nothing");

    let proc_root = fake_root("proc");
    std::fs::create_dir_all(proc_root.join("proc/driver/nvidia")).unwrap();
    std::fs::write(proc_root.join("proc/driver/nvidia/version"), "NVRM version").unwrap();
    assert_eq!(env_overrides(unset, &proc_root), all);

    // A value the person set, even an empty one, is theirs; the others are still set.
    let user_set = |name: &str| match name {
        "WEBKIT_DISABLE_DMABUF_RENDERER" => Some("1".to_string()),
        "WEBKIT_SKIA_ENABLE_CPU_RENDERING" => Some(String::new()),
        _ => None,
    };
    assert_eq!(env_overrides(user_set, &proc_root), vec![("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1")]);
    let everything_set = |_: &str| Some("x".to_string());
    assert_eq!(env_overrides(everything_set, &proc_root), vec![]);

    let drm_root = fake_root("drm");
    std::fs::create_dir_all(drm_root.join("sys/class/drm/card1/device")).unwrap();
    std::fs::write(drm_root.join("sys/class/drm/card1/device/vendor"), "0x10de\n").unwrap();
    assert_eq!(env_overrides(unset, &drm_root), all);

    let amd_root = fake_root("amd");
    std::fs::create_dir_all(amd_root.join("sys/class/drm/card0/device")).unwrap();
    std::fs::write(amd_root.join("sys/class/drm/card0/device/vendor"), "0x1002\n").unwrap();
    assert_eq!(env_overrides(unset, &amd_root), vec![]);
}

#[test]
fn s09_concurrent_preference_saves_do_not_corrupt() {
    let dir = fake_root("s09");
    let file = Arc::new(PrefsFile::at(&dir));
    let mut a = UiPrefs::default();
    a.theme.knob_color = Some("#111111".into());
    let mut b = UiPrefs::default();
    b.theme.knob_pointer = Some("#222222".into());
    let (fa, fb) = (file.clone(), file.clone());
    let (ra, rb) = (a.clone(), b.clone());
    let ta = std::thread::spawn(move || fa.save(ra).unwrap());
    let tb = std::thread::spawn(move || fb.save(rb).unwrap());
    let (sa, sb) = (ta.join().unwrap(), tb.join().unwrap());
    assert_eq!(sa, prefs::clean(a));
    assert_eq!(sb, prefs::clean(b));
    let text = std::fs::read_to_string(file.path()).unwrap();
    let on_disk = prefs::from_toml(&text).expect("the file parses");
    assert!(on_disk == sa || on_disk == sb, "the file holds one whole record: {on_disk:?}");
}

#[derive(Default)]
struct Recorder<'a> {
    latest: Option<&'a LatestState>,
    seen: RefCell<Vec<String>>,
}

impl Emitter for Recorder<'_> {
    fn state(&self, state: &AppState) {
        let stored = self.latest.and_then(|l| l.current());
        assert_eq!(stored.as_ref(), Some(state), "stored before it is emitted");
        self.seen.borrow_mut().push(format!("state {}", state.profile_name));
    }
    fn meters(&self, frame: &MeterFrame) {
        self.seen.borrow_mut().push(format!("meters {}", frame.seq));
    }
}

#[test]
fn s10_the_event_pump() {
    let latest = LatestState::new();
    let (tx, rx) = mpsc::channel();
    tx.send(EngineEvent::State(AppState { profile_name: "Default".into(), ..AppState::default() })).unwrap();
    tx.send(EngineEvent::Meters(MeterFrame { seq: 3, strips: vec![], buses: vec![], apps: vec![] })).unwrap();
    drop(tx);
    let rec = Recorder { latest: Some(&latest), ..Recorder::default() };
    let saw_snapshot = run_pump(rx, &latest, &rec);
    assert!(saw_snapshot);
    assert_eq!(rec.seen.into_inner(), ["state Default", "meters 3"]);
}

/// A running engine that has sent its first snapshot at 1 s.
fn connected() -> (Supervisor, Vec<(u64, Action)>) {
    let mut sup = Supervisor::new(0, false);
    let mut log = Vec::new();
    run(&mut sup, 0, 1_000, &mut log, |_, _, _| {});
    for a in sup.on_snapshot(1_000) {
        log.push((1_000, a));
    }
    (sup, log)
}

#[test]
fn s11_losing_a_running_engine_reconnects_forever() {
    let (mut sup, _) = connected();
    let mut log = Vec::new();
    let loss = 100_000;
    run(&mut sup, 1_000, loss - STEP, &mut log, |_, _, _| {});
    for a in sup.on_stream_end(loss) {
        log.push((loss, a));
    }
    assert_eq!(times_of(&log, Action::ReconnectNotice), [loss]);
    assert_eq!(times_of(&log, Action::ForgetState), [loss]);
    assert!(sup.reconnecting());
    // Every attempt's engine ends at once without a snapshot.
    run(&mut sup, loss - STEP, loss + 120_000, &mut log, |t, sup, log| {
        if log.last().is_some_and(|(at, a)| *a == Action::SpawnEngine && *at == t - STEP) {
            for a in sup.on_stream_end(t) {
                log.push((t, a));
            }
        }
    });
    let attempts: Vec<u64> = times_of(&log, Action::SpawnEngine).iter().map(|t| t - loss).collect();
    // Each attempt fails one tick after its spawn (its stream ends then). The
    // next spawn is that moment plus the pause: 2 s while the failure is less
    // than 30 s after the loss, 15 s after that. The stream ended at the
    // failure, so its end plus 800 ms never decides here.
    let mut expected = vec![1_000];
    while expected.len() < attempts.len() {
        let failed = expected.last().unwrap() + STEP;
        let pause = if failed < 30_000 { 2_000 } else { 15_000 };
        expected.push(failed + pause);
    }
    assert_eq!(attempts, expected);
    assert!(attempts.len() >= 16, "both pauses were exercised: {attempts:?}");
    assert!(attempts.iter().any(|&a| a > 60_000), "{attempts:?}");
    assert!(notices(&log).is_empty(), "no start-retry notice");
    assert!(times_of(&log, Action::Exit).is_empty(), "never exits");
    assert_eq!(times_of(&log, Action::ReconnectNotice).len(), 1, "one notice per loss");
}

#[test]
fn s12_a_snapshot_ends_the_reconnect() {
    let (mut sup, _) = connected();
    let mut log = Vec::new();
    for a in sup.on_stream_end(5_000) {
        log.push((5_000, a));
    }
    let attempt = Cell::new(0);
    run(&mut sup, 5_000, 20_000, &mut log, |t, sup, log| {
        if log.last().is_some_and(|(at, a)| *a == Action::SpawnEngine && *at == t - STEP) {
            attempt.set(attempt.get() + 1);
            if attempt.get() == 1 {
                for a in sup.on_stream_end(t) {
                    log.push((t, a));
                }
            } else {
                for a in sup.on_snapshot(t) {
                    log.push((t, a));
                }
            }
        }
    });
    assert!(!sup.reconnecting());
    assert_eq!(times_of(&log, Action::SpawnEngine).len(), 2, "no attempts after success");

    // A later loss starts again, first attempt 1 s after it.
    let mut later = Vec::new();
    for a in sup.on_stream_end(50_000) {
        later.push((50_000, a));
    }
    run(&mut sup, 50_000, 52_000, &mut later, |_, _, _| {});
    assert_eq!(times_of(&later, Action::ReconnectNotice), [50_000]);
    assert_eq!(times_of(&later, Action::SpawnEngine), [51_000]);
}

/// The supervisor after a loss at 5 s, run to `to` with every engine's
/// stream ending `close_after` ms after its shutdown command.
fn silent_attempts(close_after: u64, to: u64) -> Vec<(u64, Action)> {
    let (mut sup, _) = connected();
    let mut log = Vec::new();
    for a in sup.on_stream_end(5_000) {
        log.push((5_000, a));
    }
    run(&mut sup, 5_000, to, &mut log, engine_closes(Some(close_after)));
    log
}

#[test]
fn s13_a_silent_attempt_is_shut_down() {
    // Attempts never send anything; each stream ends 3 s after its shutdown.
    let log = silent_attempts(3_000, 60_000);
    let spawned = times_of(&log, Action::SpawnEngine);
    let shut = times_of(&log, Action::ShutdownEngine);
    assert_eq!(spawned[0], 6_000, "first attempt 1 s after the loss");
    assert_eq!(shut[0], 21_000, "judged failed 15 s after it was spawned");
    // Pause from the failure: 21 s + 2 s = 23 s. Stream end plus 800 ms:
    // 24 s + 0.8 s. The later one decides.
    assert_eq!(spawned[1], 24_800);
    // The second attempt fails at 39.8 s, 34.8 s after the loss: a 15 s
    // pause, to 54.8 s; its stream ended at 42.8 s (+0.8 s = 43.6 s).
    assert_eq!(shut[1], 39_800);
    assert_eq!(spawned[2], 54_800);
    assert_eq!(spawned.len(), 3);
}

#[test]
fn s13_the_pause_decides_when_the_stream_ends_quickly() {
    // Each stream ends 300 ms after its shutdown: the pause is later.
    let log = silent_attempts(300, 40_000);
    let spawned = times_of(&log, Action::SpawnEngine);
    assert_eq!(times_of(&log, Action::ShutdownEngine)[0], 21_000);
    assert_eq!(spawned[..2], [6_000, 23_000]);
    assert_eq!(times_of(&log, Action::ShutdownEngine)[1], 38_000);
}

// ---------------------------------------------------------------------------
// A stuck engine and the start-step log (chapter 30 §7.17, owner decision
// 2026-11-10)
// ---------------------------------------------------------------------------

/// The re-execution the shell would make, from the supervisor's `Restart`:
/// what the fake seam records (S-14).
fn restart_call(args: &[&str], hidden: bool) -> (Vec<OsString>, Vec<(OsString, OsString)>) {
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    (restart_args(&args, hidden), restart_env())
}

#[test]
fn s14_a_stuck_engine_restarts_the_application_once() {
    let mut sup = Supervisor::new(0, false);
    let mut log = Vec::new();
    run(&mut sup, 0, 30_000, &mut log, engine_closes(None));
    // At 15 s: the notice, the step line, then the shutdown command.
    let at15: Vec<Action> = log.iter().filter(|(t, _)| *t == 15_000).map(|(_, a)| *a).collect();
    assert_eq!(at15, [Action::StartRetryNotice { retry: 1, of: 4 }, Action::LogStep, Action::ShutdownEngine]);
    // At 20 s, exactly one restart and nothing else; nothing after it.
    assert_eq!(times_of(&log, Action::Restart), [20_000]);
    assert_eq!(log.iter().filter(|(t, _)| *t >= 20_000).count(), 1);
    assert!(times_of(&log, Action::SpawnEngine).is_empty());
    assert!(times_of(&log, Action::Exit).is_empty());

    // The seam's call: same arguments, the marker set; --minimized added
    // only for a hidden window, and only once.
    let (args, env) = restart_call(&[], false);
    assert!(args.is_empty());
    assert_eq!(env, [(OsString::from("CACHYQ_RESTARTED"), OsString::from("1"))]);
    assert_eq!(restart_call(&["--verbose"], true).0, ["--verbose", "--minimized"]);
    assert_eq!(restart_call(&["--minimized"], true).0, ["--minimized"]);
    assert_eq!(restart_call(&["--minimized"], false).0, ["--minimized"], "the same arguments");
}

#[test]
fn s14_the_same_at_a_later_retry() {
    // Retries 1 and 2 end in 300 ms; from retry 3 on the engine never ends.
    let mut sup = Supervisor::new(0, true);
    let mut log = Vec::new();
    run(&mut sup, 0, 44_900, &mut log, engine_closes(Some(300)));
    run(&mut sup, 44_900, 80_000, &mut log, engine_closes(None));
    assert_eq!(times_of(&log, Action::Restart), [50_000]);
    assert_eq!(times_of(&log, Action::SpawnEngine), [16_100, 31_100]);
    assert!(sup.window_hidden(), "the restart adds --minimized from this");
}

#[test]
fn s15_a_marked_process_does_not_restart_twice_before_it_has_worked() {
    let mut sup = Supervisor::new(0, false).with_marker(true);
    let mut log = Vec::new();
    run(&mut sup, 0, 80_000, &mut log, engine_closes(None));
    assert_eq!(times_of(&log, Action::StuckExit), [20_000]);
    assert!(times_of(&log, Action::Restart).is_empty());
    assert!(times_of(&log, Action::Exit).is_empty(), "one way out only");

    // Once it has had a snapshot, a stuck reconnect attempt after 60 s
    // restarts it, marker or not (as S-16).
    let log = stuck_attempt(true, 70_000);
    assert_eq!(times_of(&log, Action::Restart).len(), 1);
}

/// A process connected at 1 s and lost at `loss`, whose first reconnect
/// attempt sends nothing and then never ends its queue.
fn stuck_attempt(marked: bool, loss: u64) -> Vec<(u64, Action)> {
    let mut sup = Supervisor::new(0, false).with_marker(marked);
    let mut log = Vec::new();
    run(&mut sup, 0, 1_000, &mut log, |_, _, _| {});
    for a in sup.on_snapshot(1_000) {
        log.push((1_000, a));
    }
    run(&mut sup, 1_000, loss - STEP, &mut log, |_, _, _| {});
    for a in sup.on_stream_end(loss) {
        log.push((loss, a));
    }
    run(&mut sup, loss - STEP, loss + 120_000, &mut log, engine_closes(None));
    log
}

#[test]
fn s16_a_stuck_reconnect_attempt_restarts_only_after_60_s() {
    // Loss at 30 s: attempt at 31 s, judged failed at 46 s, stuck at 51 s,
    // before 60 s of running: no restart; it waits and spawns nothing more.
    let early = stuck_attempt(false, 30_000);
    assert_eq!(times_of(&early, Action::SpawnEngine), [31_000]);
    assert_eq!(times_of(&early, Action::ShutdownEngine), [46_000]);
    assert!(times_of(&early, Action::Restart).is_empty());
    assert!(times_of(&early, Action::Exit).is_empty() && times_of(&early, Action::StuckExit).is_empty());

    // Loss at 50 s: stuck at 71 s, after 60 s: one restart then.
    let late = stuck_attempt(false, 50_000);
    assert_eq!(times_of(&late, Action::ShutdownEngine), [66_000]);
    assert_eq!(times_of(&late, Action::Restart), [71_000]);
    assert_eq!(times_of(&late, Action::SpawnEngine), [51_000], "nothing spawned after it");
}

#[test]
fn s17_one_step_line_per_retry_or_failed_attempt() {
    // S-01: one line at each retry, just before its shutdown command.
    let mut sup = Supervisor::new(0, false);
    let mut log = Vec::new();
    run(&mut sup, 0, 80_000, &mut log, engine_closes(Some(300)));
    assert_eq!(times_of(&log, Action::LogStep), [15_000, 30_000, 45_000, 60_000]);

    // S-11: one line per attempt whose stream ended without a snapshot.
    let (mut sup, _) = connected();
    let mut log = Vec::new();
    for a in sup.on_stream_end(5_000) {
        log.push((5_000, a));
    }
    run(&mut sup, 5_000, 40_000, &mut log, |t, sup, log| {
        if log.last().is_some_and(|(at, a)| *a == Action::SpawnEngine && *at == t - STEP) {
            for a in sup.on_stream_end(t) {
                log.push((t, a));
            }
        }
    });
    let failed: Vec<u64> = times_of(&log, Action::SpawnEngine).iter().map(|t| t + STEP).filter(|t| *t <= 40_000).collect();
    assert_eq!(times_of(&log, Action::LogStep), failed);

    // S-13: one line at the 15 s mark; the stream's later end adds none.
    let log = silent_attempts(3_000, 60_000);
    assert_eq!(times_of(&log, Action::LogStep), times_of(&log, Action::ShutdownEngine));
}

#[test]
fn s18_a_marked_process_waits_for_the_old_claim() {
    // Released after 1 s: the wait ends then, and the rule applies after.
    let now = Cell::new(Duration::ZERO);
    let free = wait_for_claim(|| now.get() < Duration::from_secs(1), |d| now.set(now.get() + d));
    assert!(free);
    assert_eq!(now.get(), Duration::from_secs(1));

    // Never released: it gives up at 2 s and the rule applies as usual.
    let mut waited = Duration::ZERO;
    let free = wait_for_claim(|| true, |d| waited += d);
    assert!(!free);
    assert_eq!(waited, CLAIM_WAIT);
    assert_eq!(CLAIM_WAIT, Duration::from_secs(2));

    // Not held at all: no wait.
    let mut waited = Duration::ZERO;
    assert!(wait_for_claim(|| false, |d| waited += d));
    assert_eq!(waited, Duration::ZERO);
    assert_eq!(restart::claim_name(), "io.github.LettuceVibe.CachyQ.SingleInstance");
}
