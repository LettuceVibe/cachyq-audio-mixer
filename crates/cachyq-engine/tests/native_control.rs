//! The native backend's control thread against the fakes (tier U; chapter 90
//! §9.3 WIN-01, WIN-02, WIN-13's tier-U part and WIN-23, and the rest of
//! chapter 70 §2 that is not the audio thread). Runs with `--features
//! native` on Linux and in every test run on Windows.

#![cfg(native_backend)]

mod fixtures;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use cachyq_engine::app_routes::AppRoutes;
use cachyq_engine::engine::EngineHandle;
use cachyq_engine::mixer::{starter_layout, Devices, Shape};
use cachyq_engine::native::fake::{DriverCall, FakeSystem, PolicyScript, FAKE_QPC_HZ};
use cachyq_engine::native::seams::{AudioChange, Flow, OpenError, Role, Session};
use cachyq_engine::native::{session_stream_key, spawn_with, Timing};
use cachyq_engine::persist::{HeldRoutes, Profile, Store};
use cachyq_engine::steps::{Availability, NoticeLatch, StartFailure, StartStep};
use cachyq_protocol::{AppState, EngineCommand, EngineEvent, RackOrder, StreamKind, StripKind, Target};
use cachyq_vad_contract::EndpointKind;
use fixtures::scratch;

const SPEAKERS: &str = "{hw}.speakers";
const HEADSET: &str = "{hw}.headset";
const MIC: &str = "{hw}.mic";

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Every log line, from every test in this file (they run in parallel, so
/// a test looks only for lines it alone can cause).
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

fn logged(needle: &str) -> bool {
    logs().lock().unwrap_or_else(|e| e.into_inner()).iter().any(|l| l.contains(needle))
}

fn logged_count(needle: &str) -> usize {
    logs().lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|l| l.contains(needle)).count()
}

/// A machine with speakers, a headset and a microphone; speakers are the
/// console and multimedia default, the headset the communications one.
fn machine() -> FakeSystem {
    let _ = logs();
    let sys = FakeSystem::new();
    sys.add_hardware(SPEAKERS, "Speakers (Realtek)", Flow::Render);
    sys.add_hardware(HEADSET, "Headset (USB)", Flow::Render);
    sys.add_hardware(MIC, "Microphone (USB)", Flow::Capture);
    sys.set_default(Flow::Render, Role::Console, SPEAKERS);
    sys.set_default(Flow::Render, Role::Multimedia, SPEAKERS);
    sys.set_default(Flow::Render, Role::Communications, HEADSET);
    sys.set_default(Flow::Capture, Role::Console, MIC);
    sys
}

fn start(sys: &FakeSystem, dir: &Path) -> EngineHandle {
    start_with(sys, dir, Timing::default(), false)
}

fn start_with(sys: &FakeSystem, dir: &Path, timing: Timing, no_policy: bool) -> EngineHandle {
    let mut seams = sys.seams(dir);
    seams.timing = timing;
    seams.no_policy = no_policy;
    spawn_with(seams)
}

/// The next snapshot, skipping meter frames.
fn next_state(h: &EngineHandle, within: Duration) -> Option<AppState> {
    let deadline = Instant::now() + within;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match h.evt_rx.recv_timeout(left) {
            Ok(EngineEvent::State(s)) => return Some(s),
            Ok(_) => continue,
            Err(_) => return None,
        }
    }
}

/// Snapshots until one satisfies `f`.
fn state_where(h: &EngineHandle, what: &str, f: impl Fn(&AppState) -> bool) -> AppState {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(s) = next_state(h, deadline.saturating_duration_since(Instant::now())) {
            if f(&s) {
                return s;
            }
        }
    }
    panic!("no snapshot with {what}");
}

/// Waits for the event stream to end; panics on a snapshot when `quiet`.
fn wait_end(h: &EngineHandle, within: Duration, quiet: bool) {
    let deadline = Instant::now() + within;
    loop {
        match h.evt_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(EngineEvent::State(_)) if quiet => panic!("a snapshot arrived"),
            Ok(_) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => panic!("the event stream did not end"),
        }
    }
}

fn shutdown(h: EngineHandle) {
    h.cmd_tx.send(EngineCommand::Shutdown).unwrap();
    wait_end(&h, Duration::from_secs(5), false);
}

fn creates(calls: &[DriverCall]) -> Vec<(EndpointKind, String, String)> {
    calls
        .iter()
        .filter_map(|c| match c {
            DriverCall::Create { kind, key, name } => Some((*kind, key.clone(), name.clone())),
            _ => None,
        })
        .collect()
}

fn session(token: u64, pid: u32, exe: &str, endpoint: &str, flow: Flow) -> Session {
    Session {
        token,
        pid,
        exe: exe.into(),
        display_name: String::new(),
        endpoint: endpoint.into(),
        flow,
        system_sounds: false,
    }
}

fn ep(key: &str) -> String {
    FakeSystem::endpoint_id_of(key)
}

/// Timings short enough for the tests that wait on learning.
fn quick() -> Timing {
    Timing { slow: Duration::from_millis(100), young: Duration::from_millis(1500), ..Timing::default() }
}

fn poll_routes(dir: &Path, name: &str, what: &str, f: impl Fn(&AppRoutes) -> bool) -> AppRoutes {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Ok(p) = Store::at(dir).load_profile(name) {
            if f(&p.app_routes) {
                return p.app_routes;
            }
        }
        assert!(Instant::now() < deadline, "the memory never showed {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn devices_now() -> Devices {
    Devices {
        sinks: vec![HEADSET.into(), SPEAKERS.into()],
        sources: vec![MIC.into()],
        default_sink: Some(SPEAKERS.into()),
        default_source: Some(MIC.into()),
    }
}

/// Polls the saved profile until its memory and held keys satisfy `f`.
fn poll_saved(dir: &Path, name: &str, what: &str, f: impl Fn(&AppRoutes, &HeldRoutes) -> bool) -> (AppRoutes, HeldRoutes) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let store = Store::at(dir);
        if let Ok(p) = store.load_profile(name) {
            let held = store.load_held(name);
            if f(&p.app_routes, &held) {
                return (p.app_routes, held);
            }
        }
        assert!(Instant::now() < deadline, "the saved profile never showed {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn save_profile(dir: &Path, name: &str, p: &Profile) {
    Store::at(dir).save_profile(name, p).expect("profile written");
}

// ---------------------------------------------------------------------------
// WIN-01
// ---------------------------------------------------------------------------

#[test]
fn win01_endpoints_follow_the_strips_and_go_before_the_handle_closes() {
    let sys = machine();
    let dir = scratch("native-win01");
    let h = start(&sys, &dir);
    let st = next_state(&h, Duration::from_secs(10)).expect("first snapshot");
    // Full starter layout: Mic (hardware), System, Music, Chat; A1 A2 B1 B2.
    assert_eq!(st.strips.len(), 4);
    let calls = sys.calls();
    assert_eq!(calls.first(), Some(&DriverCall::Open));
    assert!(matches!(calls.get(1), Some(DriverCall::Hello { version: 1 })), "Hello first: {calls:?}");
    let made = creates(&calls);
    let want = vec![
        (EndpointKind::Render, "cachyq.strip.2".to_string(), "System".to_string()),
        (EndpointKind::Render, "cachyq.strip.3".to_string(), "Music".to_string()),
        (EndpointKind::Render, "cachyq.strip.4".to_string(), "Chat".to_string()),
        (EndpointKind::Capture, "cachyq.bus.b1".to_string(), "Stream Mic".to_string()),
        (EndpointKind::Capture, "cachyq.bus.b2".to_string(), "Aux".to_string()),
    ];
    let mut sorted = made.clone();
    sorted.sort_by(|a, b| a.1.cmp(&b.1));
    let mut want_sorted = want.clone();
    want_sorted.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(sorted, want_sorted, "one create per virtual strip and B bus, none for hardware or A buses");
    // Each create is followed by the map of that endpoint.
    let eps = sys.driver_endpoints();
    for (i, c) in calls.iter().enumerate() {
        if let DriverCall::Create { key, .. } = c {
            let n = eps.iter().find(|e| &e.key == key).unwrap().number;
            assert_eq!(calls.get(i + 1), Some(&DriverCall::Map(n)), "map after create of {key}");
        }
    }
    // The audio thread heard of each mapped endpoint.
    let ups = sys.audio_changes().iter().filter(|c| matches!(c, AudioChange::EndpointUp { .. })).count();
    assert_eq!(ups, 5);

    // Adding a virtual strip: one create and one map.
    let before = sys.calls().len();
    h.cmd_tx.send(EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false }).unwrap();
    let st = state_where(&h, "five strips", |s| s.strips.len() == 5);
    let added = st.strips.last().unwrap().clone();
    let tail = sys.calls()[before..].to_vec();
    let key = format!("cachyq.strip.{}", added.id);
    assert_eq!(creates(&tail), vec![(EndpointKind::Render, key.clone(), added.label.clone())]);
    let n = sys.driver_endpoints().iter().find(|e| e.key == key && !e.removed).unwrap().number;
    assert!(tail.contains(&DriverCall::Map(n)));

    // Removing it: one remove.
    let before = sys.calls().len();
    h.cmd_tx.send(EngineCommand::RemoveStrip { strip: added.id }).unwrap();
    state_where(&h, "four strips", |s| s.strips.len() == 4);
    let tail = sys.calls()[before..].to_vec();
    assert_eq!(tail.iter().filter(|c| matches!(c, DriverCall::Remove(_))).collect::<Vec<_>>(), vec![&DriverCall::Remove(n)]);
    assert!(creates(&tail).is_empty());

    // Shutdown: every endpoint removed, then the handle closed, then the end.
    shutdown(h);
    let calls = sys.calls();
    let close = calls.iter().rposition(|c| *c == DriverCall::Close).expect("the handle was closed");
    assert_eq!(close, calls.len() - 1, "close is the last call: {calls:?}");
    let last_remove = calls.iter().rposition(|c| matches!(c, DriverCall::Remove(_) | DriverCall::RemoveAll)).unwrap();
    assert!(last_remove < close);
    assert!(sys.driver_endpoints().iter().all(|e| e.removed));
    assert!(!sys.handle_open());
    // The audio thread stopped before any endpoint went.
    let audio = sys.audio_changes();
    assert!(matches!(audio.last(), Some(AudioChange::Stop) | Some(AudioChange::EndpointDown { .. })));
    // The profile and its backup were written.
    assert!(Store::at(&dir).load_profile("Default").is_ok());
    assert!(Store::at(&dir).backup_path().is_file());
}

// ---------------------------------------------------------------------------
// WIN-02
// ---------------------------------------------------------------------------

#[test]
fn win02_another_contract_version_ends_the_engine_without_a_snapshot() {
    let sys = machine();
    sys.answer_version(2);
    let h = start(&sys, &scratch("native-win02-version"));
    wait_end(&h, Duration::from_secs(5), true);
    assert!(logged("contract version mismatch: the driver has 2, this engine 1"), "{:?}", logs().lock().unwrap_or_else(|e| e.into_inner()));
    assert_eq!(h.steps.read().0, StartStep::OpeningDriver);
    assert_eq!(h.steps.failure(), Some(StartFailure::DriverVersion));
    assert!(!sys.handle_open(), "the handle is closed again");
    assert!(creates(&sys.calls()).is_empty());
}

#[test]
fn win02_a_handle_held_for_good_gives_up_after_two_seconds() {
    let sys = machine();
    sys.refuse_open(Some(OpenError::InUse));
    let t = Instant::now();
    let h = start(&sys, &scratch("native-win02-held"));
    wait_end(&h, Duration::from_secs(5), true);
    let took = t.elapsed();
    assert!(took >= Duration::from_millis(1900) && took < Duration::from_millis(3500), "{took:?}");
    let opens = sys.calls().iter().filter(|c| **c == DriverCall::Open).count();
    assert!((15..=22).contains(&opens), "retried every 100 ms: {opens} opens");
    assert!(logged("the driver's control handle is in use"));
    assert_eq!(h.steps.read().0, StartStep::OpeningDriver);
    assert_eq!(h.steps.failure(), Some(StartFailure::DriverInUse));
}

#[test]
fn win02_a_handle_held_for_one_second_is_waited_for() {
    let sys = machine();
    sys.in_use_for(Duration::from_secs(1));
    let h = start(&sys, &scratch("native-win02-wait"));
    let st = next_state(&h, Duration::from_secs(10)).expect("starts normally");
    assert_eq!(st.strips.len(), 4);
    let opens = sys.calls().iter().filter(|c| **c == DriverCall::Open).count();
    assert!(opens >= 8, "{opens} opens");
    assert_eq!(h.steps.failure(), None);
    shutdown(h);
}

#[test]
fn a_missing_driver_fails_at_once_with_its_reason() {
    let sys = machine();
    sys.refuse_open(Some(OpenError::Missing));
    let t = Instant::now();
    let h = start(&sys, &scratch("native-missing"));
    wait_end(&h, Duration::from_secs(5), true);
    assert!(t.elapsed() < Duration::from_millis(1000));
    assert_eq!(h.steps.failure(), Some(StartFailure::DriverMissing));
    assert_eq!(h.steps.read().0, StartStep::OpeningDriver);
}

// ---------------------------------------------------------------------------
// Start-up, devices and defaults (chapter 70 §2.1, §2.3)
// ---------------------------------------------------------------------------

#[test]
fn the_device_list_is_the_hardware_and_the_starter_layout_uses_the_defaults() {
    let sys = machine();
    let dir = scratch("native-devices");
    let h = start(&sys, &dir);
    let st = next_state(&h, Duration::from_secs(10)).unwrap();
    let names: Vec<&str> = st.devices.iter().map(|d| d.node_name.as_str()).collect();
    assert_eq!(names, vec![HEADSET, MIC, SPEAKERS], "sorted by key, none of the driver's own");
    assert!(st.devices.iter().all(|d| d.channels == 2));
    let mic = st.strips.iter().find(|s| s.kind == StripKind::Hardware).unwrap();
    assert_eq!(mic.hw_key.as_deref(), Some(MIC));
    assert!(mic.online);
    assert!(st.buses.iter().filter(|b| b.id.is_a()).all(|b| b.target_hw_key.as_deref() == Some(SPEAKERS) && b.online));
    // The record went through every start step in order. "Running" comes
    // after "first snapshot" (chapter 20 §1, the start-step record), so it
    // may be entered just after the snapshot is read here.
    let deadline = Instant::now() + Duration::from_secs(2);
    while h.steps.read().0 != StartStep::Running {
        assert!(Instant::now() < deadline, "the record never reached running: {:?}", h.steps.read().0);
        thread::sleep(Duration::from_millis(1));
    }

    // A device that goes takes its strip and A buses offline; back online
    // when it returns.
    sys.remove_hardware(SPEAKERS);
    let st = state_where(&h, "A buses offline", |s| s.buses.iter().filter(|b| b.id.is_a()).all(|b| !b.online));
    assert!(!st.devices.iter().any(|d| d.node_name == SPEAKERS));
    sys.add_hardware(SPEAKERS, "Speakers (Realtek)", Flow::Render);
    state_where(&h, "A buses online", |s| s.buses.iter().filter(|b| b.id.is_a()).all(|b| b.online));
    // A default naming one of the driver's endpoints is not remembered.
    sys.set_default(Flow::Render, Role::Console, &ep("cachyq.strip.2"));
    h.cmd_tx.send(EngineCommand::AddBus { bus: cachyq_protocol::BusId::a(3) }).unwrap();
    let st = state_where(&h, "A3", |s| s.buses.iter().any(|b| b.id == cachyq_protocol::BusId::a(3)));
    let a3 = st.buses.iter().find(|b| b.id == cachyq_protocol::BusId::a(3)).unwrap();
    assert_eq!(a3.target_hw_key.as_deref(), Some(SPEAKERS));
    shutdown(h);
}

#[test]
fn the_first_snapshot_waits_for_the_endpoints_to_be_listed_at_most_one_and_a_half_seconds() {
    let sys = machine();
    sys.hold_listing(true);
    let t = Instant::now();
    let h = start(&sys, &scratch("native-settle"));
    let st = next_state(&h, Duration::from_secs(10)).unwrap();
    let took = t.elapsed();
    assert!(took >= Duration::from_millis(1400), "settled after {took:?}");
    assert!(took < Duration::from_secs(4));
    assert_eq!(st.strips.len(), 4);
    shutdown(h);

    let sys = machine();
    let t = Instant::now();
    let h = start(&sys, &scratch("native-settle-fast"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    assert!(t.elapsed() < Duration::from_millis(1000), "listed at once, so no wait");
    shutdown(h);
}

#[test]
fn a_refused_endpoint_leaves_its_strip_offline() {
    let sys = machine();
    sys.refuse_key("cachyq.strip.3");
    let h = start(&sys, &scratch("native-refused"));
    let st = next_state(&h, Duration::from_secs(10)).unwrap();
    let music = st.strips.iter().find(|s| s.id == 3).unwrap();
    assert!(!music.online, "refused by the driver: offline");
    assert!(st.strips.iter().filter(|s| s.kind == StripKind::Virtual && s.id != 3).all(|s| s.online));
    assert!(logged("cachyq.strip.3") && logged("scripted refusal"));
    shutdown(h);
}

// ---------------------------------------------------------------------------
// Names: the 63-unit cut and renaming by recreating (chapter 70 §1.4)
// ---------------------------------------------------------------------------

#[test]
fn renaming_recreates_the_endpoint_with_the_same_key_and_a_cut_name() {
    let sys = machine();
    let h = start(&sys, &scratch("native-rename"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    let old = sys.driver_endpoints().into_iter().find(|e| e.key == "cachyq.strip.3" && !e.removed).unwrap();
    let before = sys.calls().len();
    h.cmd_tx.send(EngineCommand::SetLabel { target: Target::Strip(3), label: "Tunes".into() }).unwrap();
    state_where(&h, "Tunes", |s| s.strips.iter().any(|x| x.label == "Tunes"));
    let tail = sys.calls()[before..].to_vec();
    let rm = tail.iter().position(|c| *c == DriverCall::Remove(old.number)).expect("old one removed");
    let mk = tail.iter().position(|c| matches!(c, DriverCall::Create { .. })).expect("created again");
    assert!(rm < mk);
    assert_eq!(creates(&tail), vec![(EndpointKind::Render, "cachyq.strip.3".into(), "Tunes".into())]);

    // A long label is cut to 63 UTF-16 units, never inside a character.
    // The request carries the label alone (Windows lists "CachyQ (label)"):
    // 62 units fit, the note needs 2 more.
    let long = format!("{}🎵tail", "x".repeat(62));
    let before = sys.calls().len();
    h.cmd_tx.send(EngineCommand::SetLabel { target: Target::Strip(3), label: long.clone() }).unwrap();
    state_where(&h, "the long label", |s| s.strips.iter().any(|x| x.label == long));
    let made = creates(&sys.calls()[before..]);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].2, "x".repeat(62));
    assert_eq!(made[0].2.encode_utf16().count(), 62);
    shutdown(h);
}

// ---------------------------------------------------------------------------
// Whole-mixer changes with the hold endpoint (chapter 70 §2.2)
// ---------------------------------------------------------------------------

#[test]
fn a_profile_switch_parks_programs_on_the_hold_endpoint() {
    let sys = machine();
    let dir = scratch("native-hold");
    let h = start(&sys, &dir);
    next_state(&h, Duration::from_secs(10)).unwrap();
    // A program plays into Music (strip 3).
    sys.add_session(session(1, 100, "Spotify.exe", &ep("cachyq.strip.3"), Flow::Render));
    h.cmd_tx.send(EngineCommand::NewProfile { name: "Mini".into(), mini: true }).unwrap();
    let st = state_where(&h, "the new profile", |s| s.profile_name == "Mini" && s.strips.len() == 2);
    assert_eq!(st.strips.iter().filter(|s| s.kind == StripKind::Virtual).count(), 1);
    let calls = sys.calls();
    let hold = creates(&calls).into_iter().find(|c| c.1 == "cachyq.hold").expect("the hold endpoint was created");
    assert_eq!(hold.0, EndpointKind::Render);
    assert_eq!(hold.2, "switching profile", "listed as \"CachyQ (switching profile)\"");
    // It was made the default for all three roles while parking.
    let writes = sys.default_writes();
    for r in Role::ALL {
        assert!(writes.contains(&(ep("cachyq.hold"), r)), "{r:?} pointed at the hold endpoint: {writes:?}");
    }
    // Then the default goes back and the hold endpoint goes.
    let deadline = Instant::now() + Duration::from_secs(6);
    while sys.live_keys().contains(&"cachyq.hold".to_string()) {
        assert!(Instant::now() < deadline, "the hold endpoint stayed");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(sys.default_of(Flow::Render, Role::Console).as_deref(), Some(SPEAKERS));
    assert_eq!(sys.default_of(Flow::Render, Role::Communications).as_deref(), Some(HEADSET));
    shutdown(h);
}

#[test]
fn a_switch_with_nobody_to_park_rebuilds_at_once_and_keeps_what_did_not_change() {
    let sys = machine();
    let h = start(&sys, &scratch("native-keep"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    let before = sys.calls().len();
    h.cmd_tx.send(EngineCommand::NewProfile { name: "Second".into(), mini: false }).unwrap();
    state_where(&h, "the new profile", |s| s.profile_name == "Second");
    let tail = sys.calls()[before..].to_vec();
    // Same strips, same labels: every endpoint kept, none recreated.
    assert!(creates(&tail).is_empty(), "{tail:?}");
    assert!(!tail.iter().any(|c| matches!(c, DriverCall::Remove(_))));
    // Restart engine keeps nothing: every endpoint is recreated.
    let before = sys.calls().len();
    h.cmd_tx.send(EngineCommand::RestartEngine).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while creates(&sys.calls()[before..]).len() < 5 {
        assert!(Instant::now() < deadline, "restart did not recreate the endpoints");
        std::thread::sleep(Duration::from_millis(20));
    }
    shutdown(h);
}

// ---------------------------------------------------------------------------
// Sessions: the stream and app lists, per-app gain and meters (§2.6)
// ---------------------------------------------------------------------------

#[test]
fn sessions_make_the_stream_and_app_lists() {
    let sys = machine();
    let h = start(&sys, &scratch("native-sessions"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    let own = sys.own_pid();
    sys.add_session(session(10, 200, "Discord.exe", &ep("cachyq.strip.4"), Flow::Render));
    sys.add_session(session(11, 201, "steamwebhelper.exe", SPEAKERS, Flow::Render));
    sys.add_session(session(12, 200, "Discord.exe", &ep("cachyq.bus.b1"), Flow::Capture));
    sys.add_session(session(13, own, "cachyq-audio-mixer.exe", SPEAKERS, Flow::Render));
    let mut sounds = session(14, 0, "", SPEAKERS, Flow::Render);
    sounds.system_sounds = true;
    sys.add_session(sounds);
    let st = state_where(&h, "three streams", |s| s.streams.len() == 3);
    let ids: Vec<u32> = st.streams.iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![1, 2, 3], "numbered from 1 in the order first seen");
    assert_eq!(st.streams[0].kind, StreamKind::Playback);
    assert_eq!(st.streams[0].target.as_deref(), Some("cachyq.strip.4"), "a driver endpoint is named by its key");
    assert_eq!(st.streams[1].target.as_deref(), Some(SPEAKERS), "hardware by its endpoint id");
    assert_eq!(st.streams[2].kind, StreamKind::Record);
    let app_ids: Vec<&str> = st.apps.iter().map(|a| a.id.as_str()).collect();
    assert!(app_ids.contains(&"discord"), "{app_ids:?}");
    assert!(app_ids.contains(&"steam"), "the helper names its program: {app_ids:?}");
    let discord = st.apps.iter().find(|a| a.id == "discord").unwrap();
    assert_eq!(discord.playback_target.as_deref(), Some("cachyq.strip.4"));
    assert_eq!(discord.record_target.as_deref(), Some("cachyq.bus.b1"));
    // Gone and back: a new number, never reused.
    sys.remove_session(10);
    sys.add_session(session(15, 200, "Discord.exe", &ep("cachyq.strip.4"), Flow::Render));
    let st = state_where(&h, "the new id", |s| s.streams.iter().any(|x| x.id == 4));
    assert!(!st.streams.iter().any(|x| x.id == 1));
    shutdown(h);
}

#[test]
fn per_app_gain_on_a_mini_strip_sets_the_session_volume() {
    let sys = machine();
    let dir = scratch("native-app-gain");
    let h = start(&sys, &dir);
    next_state(&h, Duration::from_secs(10)).unwrap();
    h.cmd_tx.send(EngineCommand::AddStrip { kind: StripKind::Virtual, mini: true }).unwrap();
    let st = state_where(&h, "a mini strip", |s| s.strips.iter().any(|x| x.mini));
    let mini = st.strips.iter().find(|x| x.mini).unwrap().id;
    let key = format!("cachyq.strip.{mini}");
    sys.add_session(session(20, 300, "player.exe", &ep(&key), Flow::Render));
    sys.set_peaks(20, [0.5, 0.25]);
    state_where(&h, "the player", |s| s.streams.len() == 1);
    h.cmd_tx.send(EngineCommand::SetAppGain { strip: mini, app: "player".into(), db: -12.0 }).unwrap();
    let wait_for = |v: f32| {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if sys.volume_writes().last().is_some_and(|(t, x)| *t == 20 && (x - v).abs() < 1e-4) {
                return;
            }
            assert!(Instant::now() < deadline, "volume {v} never written: {:?}", sys.volume_writes());
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait_for(0.2512);
    h.cmd_tx.send(EngineCommand::SetAppGain { strip: mini, app: "player".into(), db: 6.0 }).unwrap();
    wait_for(1.0);
    // Meter entries: RMS equals peak.
    let deadline = Instant::now() + Duration::from_secs(3);
    let entry = loop {
        if let Ok(EngineEvent::Meters(f)) = h.evt_rx.recv_timeout(Duration::from_millis(200)) {
            if let Some(a) = f.apps.iter().find(|a| a.strip == mini && a.app == "player") {
                break a.clone();
            }
        }
        assert!(Instant::now() < deadline, "no app meter entry");
    };
    assert!((entry.levels[0] - -6.02).abs() < 0.05 && (entry.levels[1] - -12.04).abs() < 0.05, "{entry:?}");
    assert_eq!(entry.levels[2], entry.levels[0]);
    assert_eq!(entry.levels[3], entry.levels[1]);
    // Leaving the strip: back to 1 once, then never again.
    sys.move_session(20, SPEAKERS);
    std::thread::sleep(Duration::from_millis(400));
    let n = sys.volume_writes().len();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(sys.volume_writes().len(), n, "no more writes");
    assert_eq!(sys.volume_writes().last(), Some(&(20, 1.0)));
    shutdown(h);
}

// ---------------------------------------------------------------------------
// WIN-13 (tier U) and the takeover (§2.7, §2.8)
// ---------------------------------------------------------------------------

#[test]
fn win13_no_policy_accepts_every_command_and_moves_nothing() {
    let sys = machine();
    let dir = scratch("native-win13");
    let h = start_with(&sys, &dir, Timing::default(), true);
    next_state(&h, Duration::from_secs(10)).unwrap();
    assert_eq!(h.policy.routing(), Availability::Unavailable);
    assert_eq!(h.policy.takeover(), Availability::Unavailable);
    assert!(logged("per-app routing unavailable") && logged("takeover unavailable") && logged("Windows build 26100"));
    let latch = NoticeLatch::new();
    assert!(h.policy.takeover_notice_due(&latch), "the takeover is told at start");
    assert!(!h.policy.takeover_notice_due(&latch), "once per launch");
    assert!(!h.policy.routing_notice_due(&latch), "routing only once someone routes");

    sys.add_session(session(30, 400, "brave.exe", SPEAKERS, Flow::Render));
    let st = state_where(&h, "brave", |s| s.streams.len() == 1);
    let stream = st.streams[0].id;
    let mut sent = 0;
    for i in 0..100 {
        let cmd = match i % 5 {
            0 => EngineCommand::MoveStream { stream, target: "cachyq.strip.3".into() },
            1 => EngineCommand::ReleaseStream { stream },
            2 => EngineCommand::AssignApp { app: "brave".into(), kind: StreamKind::Playback, target: Some("cachyq.strip.2".into()) },
            3 => EngineCommand::SetDefaultOutput { on: true },
            _ => EngineCommand::SetDefaultOutput { on: false },
        };
        h.cmd_tx.send(cmd).expect("accepted");
        sent += 1;
    }
    assert_eq!(sent, 100);
    h.cmd_tx.send(EngineCommand::AssignApp { app: "brave".into(), kind: StreamKind::Playback, target: Some("cachyq.strip.2".into()) }).unwrap();
    let st = state_where(&h, "the takeover still off", |s| !s.take_default_output);
    assert!(!st.take_default_output);
    assert!(h.policy.routing_notice_due(&latch), "told at the first routing command");
    assert!(!h.policy.routing_notice_due(&latch));
    assert!(sys.default_writes().is_empty(), "no default changed");
    assert_eq!(sys.sessions_now()[0].endpoint, SPEAKERS, "nothing moved");
    shutdown(h);
    let p = Store::at(&dir).load_profile("Default").unwrap();
    assert_eq!(p.app_routes.get("Output/Audio:bin:brave").map(String::as_str), Some("cachyq.strip.2"), "assign wrote its entry");
    assert!(Store::at(&dir).load_held("Default").contains("Output/Audio:bin:brave"), "and held its key");
}

#[test]
fn win13_a_policy_call_that_fails_after_detection_turns_the_takeover_off_for_the_run() {
    let sys = machine();
    sys.script_policy(PolicyScript::FailsFrom(0));
    let h = start(&sys, &scratch("native-win13-fail"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    assert_eq!(h.policy.takeover(), Availability::Available);
    h.cmd_tx.send(EngineCommand::SetDefaultOutput { on: true }).unwrap();
    let st = next_state(&h, Duration::from_secs(5)).unwrap();
    assert!(!st.take_default_output, "nothing written: the flag keeps its value");
    assert_eq!(h.policy.takeover(), Availability::Unavailable);
    h.cmd_tx.send(EngineCommand::SetDefaultOutput { on: true }).unwrap();
    next_state(&h, Duration::from_secs(5)).unwrap();
    assert_eq!(logged_count("default-endpoint call failed (scripted failure)"), 1, "logged once");
    shutdown(h);
}

#[test]
fn win13_a_policy_call_that_faults_is_caught() {
    let sys = machine();
    sys.script_policy(PolicyScript::FaultsFrom(0));
    let h = start(&sys, &scratch("native-win13-fault"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    h.cmd_tx.send(EngineCommand::SetDefaultOutput { on: true }).unwrap();
    let st = next_state(&h, Duration::from_secs(5)).expect("the engine is still running");
    assert!(!st.take_default_output);
    assert_eq!(h.policy.takeover(), Availability::Unavailable);
    h.cmd_tx.send(EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false }).unwrap();
    state_where(&h, "a fifth strip", |s| s.strips.len() == 5);
    assert!(logged("default-endpoint call faulted"));
    shutdown(h);
}

#[test]
fn the_takeover_points_every_role_at_the_system_strip_and_gives_each_back() {
    let sys = machine();
    let h = start(&sys, &scratch("native-takeover"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    h.cmd_tx.send(EngineCommand::SetDefaultOutput { on: true }).unwrap();
    let st = state_where(&h, "takeover on", |s| s.take_default_output);
    assert!(st.take_default_output);
    let system = ep("cachyq.strip.2");
    for r in Role::ALL {
        assert_eq!(sys.default_of(Flow::Render, r).as_deref(), Some(system.as_str()), "{r:?}");
    }
    h.cmd_tx.send(EngineCommand::SetDefaultOutput { on: false }).unwrap();
    state_where(&h, "takeover off", |s| !s.take_default_output);
    assert_eq!(sys.default_of(Flow::Render, Role::Console).as_deref(), Some(SPEAKERS));
    assert_eq!(sys.default_of(Flow::Render, Role::Multimedia).as_deref(), Some(SPEAKERS));
    assert_eq!(sys.default_of(Flow::Render, Role::Communications).as_deref(), Some(HEADSET));
    shutdown(h);
}

#[test]
fn removing_the_system_strip_moves_the_takeover_to_the_next_virtual_strip() {
    let sys = machine();
    let h = start(&sys, &scratch("native-takeover-follow"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    h.cmd_tx.send(EngineCommand::SetDefaultOutput { on: true }).unwrap();
    state_where(&h, "takeover on", |s| s.take_default_output);
    h.cmd_tx.send(EngineCommand::RemoveStrip { strip: 2 }).unwrap();
    state_where(&h, "three strips", |s| s.strips.len() == 3);
    assert_eq!(sys.default_of(Flow::Render, Role::Console), Some(ep("cachyq.strip.3")));
    shutdown(h);
}

// ---------------------------------------------------------------------------
// WIN-23
// ---------------------------------------------------------------------------

#[test]
fn win23_learning_keeps_one_place_per_program_without_moving_anything() {
    let sys = machine();
    let dir = scratch("native-win23");
    // Strips 1 to 3 virtual (no source when the layout was made), B1 there.
    let no_source = Devices { sources: vec![], default_source: None, ..devices_now() };
    let (strips, buses) = starter_layout(Shape::Full, &no_source);
    assert_eq!(strips.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 2, 3]);
    let routes = AppRoutes::from([
        ("Output/Audio:bin:brave".to_string(), "cachyq.strip.3".to_string()),
        ("Output/Audio:bin:player".to_string(), "cachyq.strip.1".to_string()),
        ("Input/Audio:bin:rec".to_string(), "cachyq.bus.b1".to_string()),
    ]);
    let p = Profile { take_default_output: false, mini_mode: false, strips, buses, order: RackOrder::default(), app_routes: routes };
    save_profile(&dir, "Default", &p);
    sys.add_session(session(40, 500, "brave.exe", &ep("cachyq.strip.2"), Flow::Render));
    sys.add_session(session(41, 501, "player.exe", SPEAKERS, Flow::Render));
    sys.add_session(session(42, 502, "rec.exe", MIC, Flow::Capture));
    let h = start_with(&sys, &dir, quick(), false);
    let st = next_state(&h, Duration::from_secs(10)).unwrap();
    assert_eq!(st.profile_name, "Default");

    let learnt = poll_routes(&dir, "Default", "the learning tick", |r| {
        r.get("Output/Audio:bin:brave").map(String::as_str) == Some("cachyq.strip.2")
    });
    assert_eq!(learnt.get("Output/Audio:bin:player").map(String::as_str), Some("cachyq.strip.1"), "an off-strip session teaches nothing");
    assert!(!learnt.contains_key("Input/Audio:bin:rec"), "the user moved the recorder: dropped");

    const BRAVE: &str = "Output/Audio:bin:brave";
    let brave = st_stream(&st, 500);
    let unmoved = |sys: &FakeSystem| {
        let now: BTreeMap<u64, String> = sys.sessions_now().into_iter().map(|s| (s.token, s.endpoint)).collect();
        assert_eq!(now[&40], ep("cachyq.strip.2"));
        assert_eq!(now[&41], SPEAKERS);
        assert_eq!(now[&42], MIC);
    };
    // Without the hold, learning would put brave back on strip 2 once the
    // session is no longer young (and save it): this waits past that and two
    // more ticks.
    let settle = || std::thread::sleep(quick().young + 2 * quick().slow + Duration::from_millis(100));

    h.cmd_tx.send(EngineCommand::MoveStream { stream: brave, target: "cachyq.strip.1".into() }).unwrap();
    poll_saved(&dir, "Default", "the move held", |r, held| {
        r.get(BRAVE).map(String::as_str) == Some("cachyq.strip.1") && held.contains(BRAVE)
    });
    settle();
    let (r, held) = poll_saved(&dir, "Default", "the move after two ticks", |_, _| true);
    assert_eq!(r.get(BRAVE).map(String::as_str), Some("cachyq.strip.1"), "the hold keeps the choice");
    assert!(held.contains(BRAVE));
    unmoved(&sys);

    h.cmd_tx.send(EngineCommand::ReleaseStream { stream: brave }).unwrap();
    poll_saved(&dir, "Default", "the release", |r, held| !r.contains_key(BRAVE) && held.contains(BRAVE));
    settle();
    let (r, held) = poll_saved(&dir, "Default", "the release after two ticks", |_, _| true);
    assert!(!r.contains_key(BRAVE), "held as none");
    assert_eq!(held.iter().collect::<Vec<_>>(), vec![BRAVE]);
    unmoved(&sys);
    shutdown(h);

    // The file: held_routes with the top-level keys, before [[strips]].
    let text = std::fs::read_to_string(Store::at(&dir).profile_path("Default")).unwrap();
    let held_at = text.find("held_routes = [\"Output/Audio:bin:brave\"]").expect("held_routes written");
    assert!(held_at < text.find("[[strips]]").unwrap());
    assert!(Store::at(&dir).load_held("Default").contains(BRAVE), "loads back held");

    // A start where routing works releases the hold, and the save drops it.
    sys.set_routing_available(true);
    let h = start_with(&sys, &dir, quick(), false);
    next_state(&h, Duration::from_secs(10)).unwrap();
    assert_eq!(h.policy.routing(), Availability::Available);
    poll_saved(&dir, "Default", "nothing held", |_, held| held.is_empty());
    shutdown(h);
    let text = std::fs::read_to_string(Store::at(&dir).profile_path("Default")).unwrap();
    assert!(!text.contains("held_routes"), "{text}");
}

/// The stream id of the brave session in a snapshot.
fn st_stream(st: &AppState, pid: u32) -> u32 {
    let _ = pid;
    st.streams.iter().find(|x| x.app.to_lowercase().contains("brave")).expect("the brave stream").id
}

// ---------------------------------------------------------------------------
// The configuration directory used is the one given
// ---------------------------------------------------------------------------

#[test]
fn the_engine_writes_only_into_the_directory_it_was_given() {
    let sys = machine();
    let dir: PathBuf = scratch("native-dir");
    let h = start(&sys, &dir);
    next_state(&h, Duration::from_secs(10)).unwrap();
    shutdown(h);
    assert!(dir.join("profiles").join("Default.toml").is_file());
    assert!(dir.join("config.toml").is_file());
}

// ---------------------------------------------------------------------------
// WIN-25: the per-stream key of a Windows session (chapter 70 §2.6)
// ---------------------------------------------------------------------------

#[test]
fn win25_the_per_stream_key_of_a_windows_session() {
    let key = |flow, display: &str, exe: &str| session_stream_key(flow, display, exe);
    assert_eq!(key(Flow::Render, "Spotify", "Spotify.exe").as_deref(), Some("Output/Audio:Spotify"));
    assert_eq!(key(Flow::Render, "", "Brave.exe").as_deref(), Some("Output/Audio:brave"));
    assert_eq!(key(Flow::Render, "", "brave.exe").as_deref(), Some("Output/Audio:brave"));
    assert_eq!(key(Flow::Render, "@%SystemRoot%\\System32\\x.dll,-101", "Game.EXE").as_deref(), Some("Output/Audio:game"));
    assert_eq!(key(Flow::Capture, "", "Discord.exe").as_deref(), Some("Input/Audio:discord"));
    // A full path counts by its file name; nothing at all gives no key.
    assert_eq!(key(Flow::Render, " ", "C:\\Apps\\Brave.exe").as_deref(), Some("Output/Audio:brave"));
    assert_eq!(key(Flow::Render, "", ""), None);
}

// ---------------------------------------------------------------------------
// WIN-24: programs parked by a whole-mixer change are held (chapter 70 §2.6)
// ---------------------------------------------------------------------------

#[test]
fn win24_a_program_parked_off_its_strip_is_held_until_it_is_back() {
    const TUNES: &str = "Output/Audio:bin:tunesplayer";
    let sys = machine();
    let dir = scratch("native-win24");
    // P and Q both have a strip "Music": strip 2 in P, strip 4 in Q, so the
    // switch recreates its endpoint. The takeover is on in both.
    let no_source = Devices { sources: vec![], default_source: None, ..devices_now() };
    let (strips, buses) = starter_layout(Shape::Full, &no_source);
    assert_eq!(strips[1].label, "Music");
    let routes = |key: &str| AppRoutes::from([(TUNES.to_string(), key.to_string())]);
    let p = Profile {
        take_default_output: true,
        mini_mode: false,
        strips: strips.clone(),
        buses: buses.clone(),
        order: RackOrder::default(),
        app_routes: routes("cachyq.strip.2"),
    };
    let mut q_strips = strips;
    q_strips[1].id = 4;
    let q = Profile { strips: q_strips, app_routes: routes("cachyq.strip.4"), ..p.clone() };
    save_profile(&dir, "Q", &q);
    save_profile(&dir, "P", &p); // the last saved opens at start-up

    let h = start_with(&sys, &dir, quick(), false);
    let st = next_state(&h, Duration::from_secs(10)).unwrap();
    assert_eq!(st.profile_name, "P");
    assert!(st.take_default_output);
    sys.add_session(session(60, 600, "TunesPlayer.exe", &ep("cachyq.strip.2"), Flow::Render));
    sys.follow_default(60);
    std::thread::sleep(quick().young + 2 * quick().slow + Duration::from_millis(100)); // settled
    let latch = NoticeLatch::new();
    assert!(!h.policy.routing_notice_due(&latch), "nobody routed yet");

    h.cmd_tx.send(EngineCommand::LoadProfile { name: "Q".into() }).unwrap();
    state_where(&h, "profile Q", |s| s.profile_name == "Q" && s.strips.iter().any(|x| x.id == 4));
    let deadline = Instant::now() + Duration::from_secs(6);
    while sys.live_keys().contains(&"cachyq.hold".to_string()) {
        assert!(Instant::now() < deadline, "the hold endpoint stayed");
        std::thread::sleep(Duration::from_millis(25));
    }
    // Held before the hold endpoint became the default.
    let lines = logs().lock().unwrap_or_else(|e| e.into_inner()).clone();
    let held_at = lines.iter().position(|l| l.contains("the change holds") && l.contains(TUNES)).expect("the key was held");
    let default_at = lines.iter().position(|l| l.contains("parking for profile \"Q\": the hold endpoint is now the default")).expect("parked");
    assert!(held_at < default_at, "held first");
    // On the System strip now; the move back is dropped with one line.
    assert_eq!(sys.sessions_now().iter().find(|s| s.token == 60).unwrap().endpoint, ep("cachyq.strip.1"));
    let dropped = |l: &String| l.contains("pending move") && l.contains("cachyq.strip.4") && l.contains("dropped");
    let deadline = Instant::now() + Duration::from_secs(3);
    while logs().lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|l| dropped(l)).count() == 0 {
        assert!(Instant::now() < deadline, "the pending move was not dropped");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(h.policy.routing_notice_due(&latch), "one routing notification");
    assert!(!h.policy.routing_notice_due(&latch));

    // Two learning ticks: Q still names Music, held.
    std::thread::sleep(2 * quick().slow + Duration::from_millis(100));
    let (r, _) = poll_saved(&dir, "Q", "the held key", |_, held| held.contains(TUNES));
    assert_eq!(r.get(TUNES).map(String::as_str), Some("cachyq.strip.4"));
    assert_eq!(logs().lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|l| dropped(l)).count(), 1, "one log line");

    // Windows' own per-app setting puts it back on Music: released, and
    // learning follows it again.
    sys.move_session(60, &ep("cachyq.strip.4"));
    poll_saved(&dir, "Q", "the key released", |_, held| !held.contains(TUNES));
    sys.move_session(60, &ep("cachyq.strip.3"));
    poll_saved(&dir, "Q", "learning following again", |r, _| r.get(TUNES).map(String::as_str) == Some("cachyq.strip.3"));

    // A second switch in the same launch: no second notification.
    sys.move_session(60, &ep("cachyq.strip.4"));
    sys.follow_default(60);
    h.cmd_tx.send(EngineCommand::LoadProfile { name: "P".into() }).unwrap();
    state_where(&h, "profile P", |s| s.profile_name == "P");
    assert!(!h.policy.routing_notice_due(&latch), "once per launch");
    shutdown(h);
}

/// With the takeover unavailable nobody is parked, yet a program on a strip
/// the change removes is held all the same, and it counts for the routing
/// notice (owner decision, 2026-11-22: "Hold every time").
#[test]
fn win24_without_the_takeover_a_program_on_a_removed_strip_is_held_too() {
    const KEY: &str = "Output/Audio:bin:quietplayer";
    let sys = machine();
    sys.script_policy(PolicyScript::Missing);
    let dir = scratch("native-win24-no-takeover");
    let no_source = Devices { sources: vec![], default_source: None, ..devices_now() };
    let (strips, buses) = starter_layout(Shape::Full, &no_source);
    let routes = |key: &str| AppRoutes::from([(KEY.to_string(), key.to_string())]);
    let p = Profile {
        take_default_output: false,
        mini_mode: false,
        strips: strips.clone(),
        buses,
        order: RackOrder::default(),
        app_routes: routes("cachyq.strip.2"),
    };
    let mut q_strips = strips;
    q_strips[1].id = 5;
    let q = Profile { strips: q_strips, app_routes: routes("cachyq.strip.5"), ..p.clone() };
    save_profile(&dir, "R", &q);
    save_profile(&dir, "P", &p);

    let h = start_with(&sys, &dir, quick(), false);
    next_state(&h, Duration::from_secs(10)).unwrap();
    assert_eq!(h.policy.takeover(), Availability::Unavailable);
    sys.add_session(session(70, 700, "QuietPlayer.exe", &ep("cachyq.strip.2"), Flow::Render));
    std::thread::sleep(quick().young + 2 * quick().slow + Duration::from_millis(100)); // settled
    let latch = NoticeLatch::new();
    assert!(!h.policy.routing_notice_due(&latch));

    h.cmd_tx.send(EngineCommand::LoadProfile { name: "R".into() }).unwrap();
    state_where(&h, "profile R", |s| s.profile_name == "R" && s.strips.iter().any(|x| x.id == 5));
    assert!(!creates(&sys.calls()).iter().any(|c| c.1 == "cachyq.hold"), "nobody parked");
    // Held before Music's endpoint was removed.
    let lines = logs().lock().unwrap_or_else(|e| e.into_inner()).clone();
    let held_at = lines.iter().position(|l| l.contains("the change holds") && l.contains(KEY)).expect("the key was held");
    let removing_at = lines.iter().position(|l| l.contains("rebuilding profile \"R\"")).expect("rebuilt");
    assert!(held_at < removing_at, "held first");
    assert!(h.policy.routing_notice_due(&latch), "one routing notification");
    assert!(!h.policy.routing_notice_due(&latch));
    // Windows put the session on the default device; two ticks later the
    // memory still names Music.
    assert_eq!(sys.sessions_now().iter().find(|s| s.token == 70).unwrap().endpoint, SPEAKERS);
    std::thread::sleep(2 * quick().slow + Duration::from_millis(100));
    let (r, _) = poll_saved(&dir, "R", "the held key", |_, held| held.contains(KEY));
    assert_eq!(r.get(KEY).map(String::as_str), Some("cachyq.strip.5"));
    shutdown(h);
}

// ---------------------------------------------------------------------------
// The frozen driver contract: busy keys, a refused Hello, a lost root device
// ---------------------------------------------------------------------------

#[test]
fn renaming_waits_while_the_old_endpoint_is_still_being_removed() {
    let sys = machine();
    let h = start(&sys, &scratch("native-rename-busy"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    sys.removal_takes(Duration::from_millis(150));
    let before = sys.calls().len();
    h.cmd_tx.send(EngineCommand::SetLabel { target: Target::Strip(3), label: "Tunes".into() }).unwrap();
    let st = state_where(&h, "Tunes online again", |s| s.strips.iter().any(|x| x.label == "Tunes" && x.online));
    assert!(st.strips.iter().all(|s| s.online));
    let made = creates(&sys.calls()[before..]);
    assert!(made.len() >= 2, "the first create was busy and was asked again: {made:?}");
    assert!(made.iter().all(|m| m.1 == "cachyq.strip.3" && m.2 == "Tunes"));
    let live = sys.driver_endpoints().into_iter().filter(|e| e.key == "cachyq.strip.3" && !e.removed).count();
    assert_eq!(live, 1);
    assert!(!logged("cachyq.strip.3 (Tunes) refused"), "a busy key is not a refusal");
    shutdown(h);
}

#[test]
fn a_key_busy_for_too_long_leaves_its_strip_offline_with_one_line() {
    let sys = machine();
    let timing = Timing { busy_for: Duration::from_millis(300), ..Timing::default() };
    let h = start_with(&sys, &scratch("native-busy-long"), timing, false);
    next_state(&h, Duration::from_secs(10)).unwrap();
    sys.removal_takes(Duration::from_secs(60));
    h.cmd_tx.send(EngineCommand::SetLabel { target: Target::Strip(4), label: "Voice".into() }).unwrap();
    state_where(&h, "Voice offline", |s| s.strips.iter().any(|x| x.label == "Voice" && !x.online));
    let deadline = Instant::now() + Duration::from_secs(3);
    while !logged("cachyq.strip.4: the earlier endpoint was still being removed after") && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(logged_count("cachyq.strip.4: the earlier endpoint was still being removed after"), 1);
    let asked = creates(&sys.calls()).iter().filter(|c| c.1 == "cachyq.strip.4").count();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(creates(&sys.calls()).iter().filter(|c| c.1 == "cachyq.strip.4").count(), asked, "no more retries");
    shutdown(h);
}

#[test]
fn a_refused_hello_ends_the_engine_without_a_snapshot() {
    let sys = machine();
    sys.refuse_hello(true);
    let h = start(&sys, &scratch("native-hello-refused"));
    wait_end(&h, Duration::from_secs(5), true);
    assert!(logged("the driver did not answer Hello: refused: the epoch is more than an hour from now"));
    assert_eq!(h.steps.failure(), Some(StartFailure::DriverOther));
    assert!(!sys.handle_open());
    assert!(creates(&sys.calls()).is_empty());
}

#[test]
fn a_lost_root_device_takes_the_strips_offline() {
    let sys = machine();
    let h = start(&sys, &scratch("native-root-gone"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    sys.lose_root_device();
    let st = state_where(&h, "every virtual strip offline", |s| {
        s.strips.iter().filter(|x| x.kind == StripKind::Virtual).all(|x| !x.online)
    });
    assert!(st.buses.iter().filter(|b| !b.id.is_a()).all(|b| !b.online));
    assert!(logged("endpoint cachyq.strip.2 was removed by the driver"));
    let downs = sys.audio_changes().iter().filter(|c| matches!(c, AudioChange::EndpointDown { .. })).count();
    assert_eq!(downs, 5, "the audio thread let go of all five");
    // The handle is closed meanwhile, so a new strip is not sent to the
    // driver; that is logged, not retried (owner decision, 2026-11-26).
    h.cmd_tx.send(EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false }).unwrap();
    state_where(&h, "five strips", |s| s.strips.len() == 5);
    assert!(logged("is not created while the driver's root device is gone"));
    assert!(!sys.handle_open());
    shutdown(h);
}

/// Every file under `dir` with its modification time.
fn files_written(dir: &Path) -> BTreeMap<PathBuf, std::time::SystemTime> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                todo.push(path);
            } else if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                out.insert(path, m);
            }
        }
    }
    out
}

fn virtual_online(s: &AppState, online: bool) -> bool {
    s.strips.iter().filter(|x| x.kind == StripKind::Virtual).all(|x| x.online == online)
        && s.buses.iter().filter(|b| !b.id.is_a()).all(|b| b.online == online)
}

/// The engine's quick timing for the root-device tests: the debounced save
/// checked every 50 ms instead of every 5 s, so a save would show at once.
fn quick_saves() -> Timing {
    Timing { slow: Duration::from_millis(50), young: Duration::from_millis(50), ..Timing::default() }
}

#[test]
fn a_returning_root_device_brings_the_strips_back_with_the_old_epoch() {
    // Chapter 70 §2.1 and WIN-28's tier-U part.
    let sys = machine();
    let dir = scratch("native-root-back");
    let h = start_with(&sys, &dir, quick_saves(), false);
    next_state(&h, Duration::from_secs(10)).unwrap();
    let before: Vec<(EndpointKind, String, String)> = creates(&sys.calls());
    let ids_before: Vec<String> = sys.driver_endpoints().iter().map(|e| ep(&e.key)).collect();
    // A program plays into Music, and the app-route memory has learned it.
    sys.add_session(session(1, 100, "Spotify.exe", &ep("cachyq.strip.3"), Flow::Render));
    thread::sleep(Duration::from_millis(600));
    let written = files_written(&dir);
    let calls_lost = sys.calls().len();
    // The program is pushed to the hardware default as the endpoints go;
    // nothing is learned from that.
    sys.lose_root_device();
    state_where(&h, "every virtual strip and B bus offline", |s| virtual_online(s, false));
    // The handle closes when the root device goes: on the test VM the
    // device cannot start again while one is open (owner decision, 2026-11-26).
    let deadline = Instant::now() + Duration::from_secs(2);
    while !sys.calls()[calls_lost..].contains(&DriverCall::Close) {
        assert!(Instant::now() < deadline, "the handle was not closed when the root device went");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(logged("the driver's root device went"));
    thread::sleep(Duration::from_millis(300));
    assert_eq!(files_written(&dir), written, "nothing was saved while the root device was gone");
    let calls_before = sys.calls().len();

    assert!(sys.restore_root_device(), "with the handle closed the root device starts");
    let back = state_where(&h, "every virtual strip and B bus online again", |s| virtual_online(s, true));
    let after = sys.calls()[calls_before..].to_vec();
    assert_eq!(after.first(), Some(&DriverCall::Open), "a new handle first: {after:?}");
    assert!(matches!(after.get(1), Some(DriverCall::Hello { .. })));
    let epochs = sys.hello_epochs();
    assert_eq!(epochs.len(), 2);
    assert_eq!(epochs[0], epochs[1], "Hello carries the existing epoch");
    let mut again = creates(&after);
    let mut first = before.clone();
    again.sort_by_key(|c| c.1.clone());
    first.sort_by_key(|c| c.1.clone());
    assert_eq!(again, first, "the same keys and labels");
    let ids_after: Vec<String> = sys.driver_endpoints().iter().map(|e| ep(&e.key)).collect();
    assert_eq!(ids_after.len(), ids_before.len());
    assert!(ids_before.iter().all(|i| ids_after.contains(i)), "the same endpoint ids");
    let starts = sys.audio_changes().iter().filter(|c| matches!(c, AudioChange::Start { .. })).count();
    assert_eq!(starts, 1, "the audio thread keeps its clock");
    assert!(logged("the driver's root device started again"));
    thread::sleep(Duration::from_millis(300));
    assert_eq!(files_written(&dir), written, "nothing was saved because of it");
    // Another device node starting changes nothing.
    let n = sys.calls().len();
    sys.start_other_root_device();
    h.cmd_tx.send(EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false }).unwrap();
    let more = back.strips.len() + 1;
    state_where(&h, "one strip more", |s| s.strips.len() == more && virtual_online(s, true));
    assert!(!sys.calls()[n..].contains(&DriverCall::Close));
    // A real change after it is saved as usual.
    let deadline = Instant::now() + Duration::from_secs(2);
    while files_written(&dir) == written {
        assert!(Instant::now() < deadline, "the added strip was not saved");
        thread::sleep(Duration::from_millis(10));
    }
    shutdown(h);
}

#[test]
fn every_strip_goes_offline_when_the_first_endpoint_of_a_gone_root_device_leaves_the_list() {
    // On the test VM the endpoints leave Windows' list one by one, and the
    // handle closes at the first: every virtual strip and B bus goes offline
    // then, not only the one already unlisted.
    let sys = machine();
    let h = start(&sys, &scratch("native-root-one-by-one"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    sys.lose_root_device_listing(1);
    state_where(&h, "every virtual strip and B bus offline", |s| virtual_online(s, false));
    let downs = sys.audio_changes().iter().filter(|c| matches!(c, AudioChange::EndpointDown { .. })).count();
    assert_eq!(downs, 5, "the audio thread let go of all five");
    assert!(!sys.handle_open());
    sys.unlist_the_rest();
    assert!(sys.restore_root_device());
    state_where(&h, "every virtual strip and B bus online again", |s| virtual_online(s, true));
    shutdown(h);
}

#[test]
fn while_the_root_device_is_gone_nothing_is_sent_to_the_driver() {
    // An added strip waits offline; one line says why; the strip comes up
    // with the others when the device returns.
    let sys = machine();
    let h = start(&sys, &scratch("native-root-gone-add"));
    let first = next_state(&h, Duration::from_secs(10)).unwrap();
    sys.lose_root_device();
    state_where(&h, "every virtual strip and B bus offline", |s| virtual_online(s, false));
    thread::sleep(Duration::from_millis(100));
    let n = sys.calls().len();
    for _ in 0..2 {
        h.cmd_tx.send(EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false }).unwrap();
    }
    let more = first.strips.len() + 2;
    let st = state_where(&h, "two strips more", |s| s.strips.len() == more);
    assert!(virtual_online(&st, false));
    thread::sleep(Duration::from_millis(100));
    assert!(sys.calls()[n..].is_empty(), "no call on a closed handle: {:?}", &sys.calls()[n..]);
    // One line while the device is gone: the first held-back Create (one of
    // the dropped endpoints, made again at once) writes it; the added strips
    // add none.
    assert!(logged("is not created while the driver's root device is gone"));
    assert_eq!(logged_count("endpoint cachyq.strip.5 is not created"), 0, "one line, not one per strip");
    assert_eq!(logged_count("endpoint cachyq.strip.6 is not created"), 0, "one line, not one per strip");
    assert!(sys.restore_root_device());
    let back = state_where(&h, "everything online again", |s| s.strips.len() == more && virtual_online(s, true));
    assert_eq!(back.strips.len(), more);
    shutdown(h);
}

#[test]
fn an_enable_while_the_handle_is_open_leaves_the_root_device_failed_in_the_fake() {
    // The fake follows the test VM: an open control handle keeps the root
    // device from starting again (problem 31).
    let sys = FakeSystem::new();
    let mut seams = sys.seams("/nonexistent");
    seams.driver.open().unwrap();
    sys.lose_root_device();
    assert!(!sys.restore_root_device());
    assert!(sys.root_start_failed());
    seams.driver.close();
    assert!(sys.restore_root_device());
}

#[test]
fn a_root_device_returning_more_than_an_hour_after_start_up_takes_the_old_epoch() {
    // WIN-28's second run, tier U: the app started more than an hour before
    // the disable; Hello on the new handle carries the old epoch, which the
    // driver takes however old (chapter 70 §1.5, §2.1).
    let sys = machine();
    let h = start(&sys, &scratch("native-root-back-late"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    let ids_before: Vec<String> = sys.driver_endpoints().iter().map(|e| ep(&e.key)).collect();
    sys.advance_clock(2 * 3600 * FAKE_QPC_HZ);
    sys.lose_root_device();
    state_where(&h, "every virtual strip and B bus offline", |s| virtual_online(s, false));
    sys.restore_root_device();
    state_where(&h, "every virtual strip and B bus online again", |s| virtual_online(s, true));
    let epochs = sys.hello_epochs();
    assert_eq!(epochs.len(), 2);
    assert_eq!(epochs[0], epochs[1], "Hello carries the existing epoch");
    assert!(sys.clock_now() - epochs[1] > 3600 * FAKE_QPC_HZ, "the epoch is more than an hour old");
    let ids_after: Vec<String> = sys.driver_endpoints().iter().map(|e| ep(&e.key)).collect();
    assert_eq!(ids_after.len(), ids_before.len());
    assert!(ids_before.iter().all(|i| ids_after.contains(i)), "the same endpoint ids");
    shutdown(h);
}

#[test]
fn a_failed_reopen_leaves_the_strips_offline_with_one_line() {
    let sys = machine();
    let h = start(&sys, &scratch("native-root-back-failed"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    sys.lose_root_device();
    let gone = state_where(&h, "every virtual strip and B bus offline", |s| virtual_online(s, false));
    sys.refuse_open(Some(OpenError::Missing));
    sys.restore_root_device();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !logged("the driver's control device could not be opened again") {
        assert!(Instant::now() < deadline, "no line about the failed reopen");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(logged_count("the driver's control device could not be opened again"), 1);
    // The mixer runs on, offline.
    h.cmd_tx.send(EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false }).unwrap();
    let more = gone.strips.len() + 1;
    let st = state_where(&h, "one strip more", |s| s.strips.len() == more);
    assert!(virtual_online(&st, false));
    shutdown(h);
}

#[test]
fn a_panic_on_the_control_thread_stops_the_audio_thread_before_the_handle_closes() {
    let sys = machine();
    let h = start_with(&sys, &scratch("native-panic"), quick(), false);
    next_state(&h, Duration::from_secs(10)).unwrap();
    sys.panic_on_next_session_read();
    wait_end(&h, Duration::from_secs(5), false);
    assert!(!sys.handle_open(), "the handle is closed on the way out");
    assert_eq!(sys.audio_stopped_before_close(), Some(true), "the audio thread let go first");
}

#[test]
fn the_shutdown_command_stops_the_audio_thread_before_the_handle_closes() {
    let sys = machine();
    let h = start(&sys, &scratch("native-stop-order"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    shutdown(h);
    assert_eq!(sys.audio_stopped_before_close(), Some(true));
}

#[test]
fn block_0_is_due_a_tenth_of_a_second_after_hello() {
    // W7's review, finding 7: with block 0 one period away, Hello, the audio
    // thread's start and its scheduler registration easily make the first
    // block late on every start.
    let sys = machine();
    let before = sys.clock_now();
    let h = start(&sys, &scratch("native-epoch"));
    next_state(&h, Duration::from_secs(10)).unwrap();
    let (epoch, hz) = sys.block_epoch("cachyq.strip.2").expect("an endpoint");
    assert_eq!(epoch - before, hz / 10, "the fake counter stood still; block 0 is 100 ms after Hello");
    shutdown(h);
}
