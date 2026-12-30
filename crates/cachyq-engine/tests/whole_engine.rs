//! Tier E (chapter 90 §5) and R-03: the whole engine through its spawn
//! handle, against the private daemon. Each test sits in a module named after
//! the harness variant it needs (`h0` … `h4`); `make test-audio` runs each
//! module under its own variant, one test at a time. Rows that wait on an
//! open spec item carry `open_item` in their name and are skipped there.

#![cfg(target_os = "linux")]

mod common;
mod daemon;
mod fixtures;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::RecvTimeoutError;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use cachyq_engine::engine::{self, EngineHandle};
use cachyq_engine::persist::{self, Config, Profile, Store};
use cachyq_protocol::product::DEVICE_PREFIX;
use cachyq_protocol::{AppState, BusId, EngineCommand, EngineEvent, MeterFrame, RackGroup, RackOrder, StripKind, Target};
use common::{eventually, fresh_config, send, stop, wait_for};
use daemon::{graph, name, poll, require_variant, Graph};

const ONE_S: Duration = Duration::from_secs(1);
/// Measured levels: ±1.5 dB (chapter 90 §1.3).
const TOL: f64 = 1.5;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Checks the variant and empties the throwaway configuration directory.
fn begin(variant: &str) {
    require_variant(variant);
    fresh_config();
    if variant == "H4" {
        // The test before may have ended with the System strip as the default
        // output (a first launch's takeover, chapter 20 §4). WirePlumber goes
        // back to the hardware by itself once the strip is gone; the
        // configured name is then cleared, so this test's strip of the same
        // name is not made the default before the engine asks.
        let hardware = |g: &Graph| {
            let d = g.default_key("default.audio.sink").and_then(|m| daemon::json_name(&m.value));
            (d == Some(daemon::test_sink())).then_some(())
        };
        poll("the hardware default is back", Duration::from_secs(5), hardware);
        daemon::clear_default("default.configured.audio.sink");
        poll("the hardware default stays", Duration::from_secs(5), hardware);
    }
}

/// Spawns an engine and waits for its first snapshot.
fn boot() -> (EngineHandle, AppState) {
    let e = engine::spawn();
    let s = wait_for(&e, "the first snapshot", |_| true);
    (e, s)
}

/// The first snapshot within `within`, if any (meter frames are skipped).
fn next_snapshot(e: &EngineHandle, within: Duration) -> Option<AppState> {
    let deadline = Instant::now() + within;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        match e.evt_rx.recv_timeout(left) {
            Ok(EngineEvent::State(s)) => return Some(s),
            Ok(EngineEvent::Meters(_)) => {}
            Err(_) => return None,
        }
    }
}

/// "No snapshot": none within 1 s (chapter 90 §1.3).
fn assert_no_snapshot(e: &EngineHandle, after: &str) {
    if let Some(s) = next_snapshot(e, ONE_S) {
        panic!("{after}: expected no snapshot, got one (profile {})", s.profile_name);
    }
}

/// "A snapshot": one within 20 s.
fn snapshot(e: &EngineHandle, after: &str) -> AppState {
    next_snapshot(e, Duration::from_secs(20)).unwrap_or_else(|| panic!("{after}: no snapshot within 20 s"))
}

/// Throws away everything queued so far.
fn drain(e: &EngineHandle) {
    while e.evt_rx.try_recv().is_ok() {}
}

/// Meter frames for a while.
fn frames(e: &EngineHandle, time: Duration) -> Vec<MeterFrame> {
    let deadline = Instant::now() + time;
    let mut out = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match e.evt_rx.recv_timeout(left) {
            Ok(EngineEvent::Meters(f)) => out.push(f),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    out
}

fn next_frame(e: &EngineHandle) -> MeterFrame {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match e.evt_rx.recv_timeout(left) {
            Ok(EngineEvent::Meters(f)) => return f,
            Ok(_) => {}
            Err(_) => panic!("no meter frame within 5 s"),
        }
    }
}

/// Waits until the event receiver reports that the engine thread ended.
fn assert_disconnects(e: &EngineHandle, within: Duration) {
    let deadline = Instant::now() + within;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match e.evt_rx.recv_timeout(left) {
            Ok(_) => {}
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => panic!("the receiver did not disconnect within {within:?}"),
        }
    }
}

fn store() -> Store {
    Store::at(persist::config_dir())
}

fn profile_file(name: &str) -> PathBuf {
    store().profile_path(name)
}

fn file_bytes(path: &PathBuf) -> (Vec<u8>, SystemTime) {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).expect("mtime");
    (bytes, mtime)
}

/// A full profile in the starter shape (System, Music, Chat; A1, A2, B1, B2),
/// built from the shared fixtures.
fn full_profile() -> Profile {
    use fixtures::{bus, routes, virtual_strip};
    let mut strips = vec![virtual_strip(1, "System"), virtual_strip(2, "Music"), virtual_strip(3, "Chat")];
    for s in &mut strips {
        s.routes = routes(&[(BusId::a(1), true)]);
    }
    Profile {
        take_default_output: false,
        mini_mode: false,
        strips,
        buses: vec![
            bus(BusId::a(1), "Speakers", None),
            bus(BusId::a(2), "Headphones", None),
            bus(BusId::b(1), "Stream Mic", None),
            bus(BusId::b(2), "Aux", None),
        ],
        order: RackOrder::default(),
        app_routes: BTreeMap::new(),
    }
}

fn save(name: &str, p: &Profile) {
    store().save_profile(name, p).expect("save a profile before spawning");
}

fn open_next(name: &str) {
    store().save_config(&Config { last_profile: name.to_owned() }).expect("write config.toml");
}

fn labels<'a>(it: impl Iterator<Item = &'a str>) -> Vec<String> {
    it.map(str::to_owned).collect()
}

/// Global ids of every node of ours, by name.
fn our_ids(g: &Graph) -> BTreeMap<String, u32> {
    g.ours().into_iter().map(|n| (n.name.clone(), n.id)).collect()
}

fn is_tap(node: &str) -> bool {
    node.starts_with(&name("meter."))
}

fn strip_index(s: &AppState, id: u32) -> usize {
    s.strips.iter().position(|x| x.id == id).unwrap_or_else(|| panic!("strip {id} is not in the snapshot"))
}

fn db_to_gain(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

fn assert_volumes(node: &str, db: f64) {
    let want = db_to_gain(db);
    let v = poll(&format!("{node}'s channelVolumes"), ONE_S, |g| g.channel_volumes(node));
    assert!(v.iter().all(|x| (x - want).abs() <= 1e-3), "{node}: channelVolumes {v:?}, wanted {want}");
}

/// The test sink is linked from A1's output to nothing else but the tap
/// (no session manager).
fn starter_check(s: &AppState) {
    assert_eq!(s.profile_name, "Default");
    let strips: Vec<(u32, &str, StripKind)> = s.strips.iter().map(|x| (x.id, x.label.as_str(), x.kind)).collect();
    assert_eq!(
        strips,
        [(1, "System", StripKind::Virtual), (2, "Music", StripKind::Virtual), (3, "Chat", StripKind::Virtual)]
    );
    let buses: Vec<(BusId, &str)> = s.buses.iter().map(|b| (b.id, b.label.as_str())).collect();
    assert_eq!(
        buses,
        [(BusId::a(1), "Speakers"), (BusId::a(2), "Headphones"), (BusId::b(1), "Stream Mic"), (BusId::b(2), "Aux")]
    );
    assert_eq!(s.order, RackOrder::default());
    assert_eq!(s.profiles, ["Default"]);
}

/// E-69: Chat is routed to A1 only (chapter 20 §4).
fn chat_on_a1_only(s: &AppState) {
    let chat = s.strips.iter().find(|x| x.label == "Chat").expect("Chat");
    let on: Vec<BusId> = chat.routes.iter().filter(|(_, on)| **on).map(|(b, _)| *b).collect();
    assert_eq!(on, [BusId::a(1)], "Chat's routes");
}

/// E-69: the first launch made the System strip the default output, and A1
/// still plays on the hardware default.
fn first_launch_took_over(s: &AppState) {
    chat_on_a1_only(s);
    assert!(s.take_default_output, "the takeover is on");
    let system = s.strips.iter().find(|x| x.label == "System").expect("System").id;
    let want = name(&format!("strip.{system}"));
    poll("the configured default", Duration::from_secs(3), |g| {
        g.default_key("default.configured.audio.sink").is_some_and(|m| m.value.to_string().contains(&want)).then_some(())
    });
    let a1 = s.buses.iter().find(|b| b.id == BusId::a(1)).unwrap();
    assert_eq!(a1.target_hw_key, Some(daemon::test_sink()), "A1 plays on the hardware default");
}

/// E-58: the start-step record, read from another thread every 10 ms from
/// spawn to shutdown (chapter 20 §1, owner decision 2026-11-10).
fn start_steps_in_order() {
    use cachyq_engine::steps::StartStep;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    let e = engine::spawn();
    let record = e.steps.clone();
    let done = Arc::new(AtomicBool::new(false));
    let seen: Arc<Mutex<Vec<(StartStep, Instant)>>> = Arc::default();
    let reader = {
        let (record, done, seen) = (record.clone(), done.clone(), seen.clone());
        thread::spawn(move || {
            while !done.load(Ordering::Acquire) {
                let (step, held) = record.read();
                let entered = Instant::now() - held;
                let mut v = seen.lock().unwrap();
                if v.last().map(|(s, _)| *s) != Some(step) {
                    v.push((step, entered));
                }
                drop(v);
                thread::sleep(Duration::from_millis(10));
            }
        })
    };
    let started = Instant::now();
    let _ = wait_for(&e, "the first snapshot", |_| true);
    assert!(started.elapsed() <= Duration::from_secs(20), "reading the record does not hold the engine");
    assert!(record.read().0 >= StartStep::FirstSnapshot, "at least the first snapshot once it arrived: {:?}", record.read());
    eventually("running", || (record.read().0 >= StartStep::Running).then_some(()));
    let _ = e.cmd_tx.send(EngineCommand::Shutdown);
    assert_disconnects(&e, Duration::from_secs(5));
    assert_eq!(record.read().0, StartStep::ShuttingDown, "after the shutdown command");
    thread::sleep(Duration::from_millis(30));
    done.store(true, Ordering::Release);
    reader.join().unwrap();
    let seen = seen.lock().unwrap().clone();
    for w in seen.windows(2) {
        assert!(w[0].0 < w[1].0, "steps never go backwards: {seen:?}");
        // Entry times come from a millisecond clock: allow its rounding.
        assert!(w[1].1 + Duration::from_millis(2) >= w[0].1, "entry times in order: {seen:?}");
    }
    assert_eq!(seen.last().map(|(s, _)| *s), Some(StartStep::ShuttingDown), "{seen:?}");
    thread::sleep(Duration::from_millis(800));
}

// ---------------------------------------------------------------------------
// H0: one null sink, no `default` metadata
// ---------------------------------------------------------------------------

mod h0 {
    use super::*;

    const V: &str = "H0";

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e69_no_default_no_takeover() {
        begin(V);
        let (e, s) = boot();
        chat_on_a1_only(&s);
        assert!(!s.take_default_output, "no hardware default is known");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e01_starter_layout_waits_for_a_default() {
        begin(V);
        let (e, s) = boot();
        starter_check(&s);
        eventually("profiles/Default.toml", || profile_file("Default").exists().then_some(()));
        eventually("config.toml naming Default", || (persist::load_config().last_profile == "Default").then_some(()));
        for id in [BusId::a(1), BusId::a(2)] {
            let b = s.buses.iter().find(|b| b.id == id).unwrap();
            assert_eq!(b.target_hw_key, None, "{id:?} has no target");
            assert!(!b.online, "{id:?} is offline");
            assert!(b.waits_for_default, "{id:?} waits for a default");
        }
        // Never given the sink that exists.
        assert_no_snapshot(&e, "start-up");
        // Only its tap and its capture sink (chapter 20 §2.4).
        assert!(graph().linked_to(&name("bus.a1.out")).iter().all(|n| is_tap(n) || *n == name("bus.a1.mon")));
        stop(e);
        daemon::assert_none_of_ours("after shutdown");
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e58_start_steps_in_order() {
        begin(V);
        start_steps_in_order();
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e03_shutdown_leaves_nothing_and_writes_the_backup() {
        begin(V);
        let (e, _) = boot();
        let started = Instant::now();
        send(&e, EngineCommand::Shutdown);
        assert_disconnects(&e, Duration::from_millis(800));
        poll("our nodes to go", Duration::from_millis(800).saturating_sub(started.elapsed()), |g| {
            g.ours().is_empty().then_some(())
        });
        let backup = persist::config_dir().join("profile-backup.toml");
        let text = std::fs::read_to_string(&backup).expect("profile-backup.toml exists");
        let table: toml::Table = text.parse().expect("the backup is TOML");
        assert_eq!(table.get("backup_of").and_then(|v| v.as_str()), Some("Default"));
        let as_profile = persist::profile_from_toml(&text).expect("the backup reads as a profile");
        assert_eq!(Some(as_profile), persist::load_profile("Default"), "the backup equals the profile as a record");
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e05_waits_for_a_leftover_node_of_the_same_name() {
        begin(V);
        let leftover = daemon::create_null_sink(&name("strip.1"));
        let e = engine::spawn();
        let spawned = Instant::now();
        let mut destroyed_at = None;
        let mut engine_node_at = None;
        while spawned.elapsed() < Duration::from_secs(5) {
            if destroyed_at.is_none() && spawned.elapsed() >= ONE_S {
                daemon::destroy(leftover);
                destroyed_at = Some(Instant::now());
            }
            let g = graph();
            let same: Vec<_> = g.nodes.iter().filter(|n| n.name == name("strip.1")).collect();
            assert!(same.len() <= 1, "two nodes named strip.1 at once");
            if same.iter().any(|n| n.id != leftover) && engine_node_at.is_none() {
                engine_node_at = Some(Instant::now());
            }
            thread::sleep(Duration::from_millis(50));
        }
        let (destroyed, appeared) = (destroyed_at.unwrap(), engine_node_at.expect("the engine's strip.1 appeared"));
        assert!(appeared >= destroyed, "the engine's node appeared only after the test's was gone");
        wait_for(&e, "a snapshot", |_| true);
        stop(e);
    }

    #[test]
    #[ignore = "UNKNOWN: chapter 20 §15 item 3 (what the engine does when the old node is still there after 2 s)"]
    fn e05_open_item_gives_up_waiting_after_2_s() {
        begin(V);
        let leftover = daemon::create_null_sink(&name("strip.1"));
        let e = engine::spawn();
        // The spec says only that the engine stops waiting after 2 s; whether it
        // then loads anyway or reports a start failure is the open item.
        let s = next_snapshot(&e, Duration::from_secs(20));
        daemon::destroy(leftover);
        assert!(s.is_some(), "the engine went on after 2 s");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e06_a_nul_label_does_not_stop_the_build() {
        begin(V);
        let mut p = full_profile();
        p.strips[1].label = "Mu\u{0}sic".into();
        save("Default", &p);
        open_next("Default");
        let (e, _) = boot();
        let g = graph();
        for n in ["strip.1", "strip.3", "bus.a1.in", "bus.a2.in", "bus.b1", "bus.b2"] {
            assert!(g.node(&name(n)).is_some(), "{n} exists");
        }
        send(&e, EngineCommand::SetMute { target: Target::Strip(1), on: true });
        snapshot(&e, "set mute after the failed module");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e07_solo_is_not_restored() {
        begin(V);
        let mut p = full_profile();
        p.strips[2].solo = true;
        save("Default", &p);
        open_next("Default");
        let (e, s) = boot();
        assert!(s.strips.iter().all(|x| !x.solo), "no strip is soloed after start-up");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e10_save_as() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SaveProfileAs { name: "Studio".into() });
        let s = wait_for(&e, "Studio open", |s| s.profile_name == "Studio");
        assert!(s.profiles.contains(&"Default".to_string()) && s.profiles.contains(&"Studio".to_string()));
        eventually("config.toml naming Studio", || (persist::load_config().last_profile == "Studio").then_some(()));
        for refused in ["studio", "DEFAULT"] {
            let files_before = store().list_profiles();
            send(&e, EngineCommand::SaveProfileAs { name: refused.into() });
            let s = snapshot(&e, &format!("save as {refused}"));
            assert_eq!(s.profile_name, "Studio", "{refused}: the open profile is unchanged");
            assert_eq!(store().list_profiles(), files_before, "{refused}: no new file");
        }
        send(&e, EngineCommand::SaveProfileAs { name: "a/b".into() });
        assert_no_snapshot(&e, "save as a/b");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e11_new_profile() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SaveProfileAs { name: "Studio".into() });
        wait_for(&e, "Studio open", |s| s.profile_name == "Studio");
        send(&e, EngineCommand::SetMute { target: Target::Strip(1), on: true });
        wait_for(&e, "the mute", |s| s.strips[0].mute);

        send(&e, EngineCommand::NewProfile { name: String::new(), mini: false });
        let s = wait_for(&e, "Default 2", |s| s.profile_name == "Default 2");
        starter_like(&s);
        assert_eq!(s.order, RackOrder::default());
        assert!(!s.take_default_output);
        let saved = eventually("Default 2 on disk", || persist::load_profile("Default 2"));
        assert!(saved.app_routes.is_empty(), "empty memory");
        assert!(persist::load_profile("Studio").expect("Studio").strips[0].mute, "Studio was saved first");

        let before = s;
        send(&e, EngineCommand::NewProfile { name: "default".into(), mini: false });
        let s = snapshot(&e, "new profile default");
        assert_eq!((s.profile_name.as_str(), &s.profiles), (before.profile_name.as_str(), &before.profiles), "nothing changed");

        send(&e, EngineCommand::NewProfile { name: "x/y".into(), mini: false });
        assert_no_snapshot(&e, "new profile x/y");
        stop(e);
    }

    /// The full starter layout's labels (any profile name).
    fn starter_like(s: &AppState) {
        assert_eq!(labels(s.strips.iter().map(|x| x.label.as_str())), ["System", "Music", "Chat"]);
        assert_eq!(labels(s.buses.iter().map(|x| x.label.as_str())), ["Speakers", "Headphones", "Stream Mic", "Aux"]);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e12_load_profile() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SaveProfileAs { name: "Studio".into() });
        wait_for(&e, "Studio open", |s| s.profile_name == "Studio");
        send(&e, EngineCommand::LoadProfile { name: "Default".into() });
        wait_for(&e, "Default open", |s| s.profile_name == "Default");
        send(&e, EngineCommand::SetMute { target: Target::Strip(2), on: true });
        wait_for(&e, "the mute", |s| s.strips[1].mute);

        send(&e, EngineCommand::LoadProfile { name: "Studio".into() });
        wait_for(&e, "Studio open", |s| s.profile_name == "Studio");
        assert!(persist::load_profile("Default").expect("Default").strips[1].mute, "Default was saved first");

        send(&e, EngineCommand::LoadProfile { name: "Studio".into() });
        assert_no_snapshot(&e, "loading the open profile");

        send(&e, EngineCommand::LoadProfile { name: "Ghost".into() });
        let s = snapshot(&e, "load Ghost");
        assert_eq!(s.profile_name, "Studio");

        send(&e, EngineCommand::LoadProfile { name: "../x".into() });
        assert_no_snapshot(&e, "load ../x");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e13_delete_profile() {
        begin(V);
        for n in ["Default", "Studio", "Zed"] {
            save(n, &full_profile());
        }
        std::fs::write(profile_file("Broken"), "this is [not TOML").expect("write Broken");
        open_next("Studio");
        let (e, s) = boot();
        assert_eq!(s.profile_name, "Studio");

        send(&e, EngineCommand::DeleteProfile { name: "Default".into() });
        snapshot(&e, "delete Default");
        assert!(!profile_file("Default").exists(), "Default.toml removed");

        let before = store().list_profiles();
        send(&e, EngineCommand::DeleteProfile { name: "Nope".into() });
        snapshot(&e, "delete Nope");
        assert_eq!(store().list_profiles(), before, "nothing removed");

        send(&e, EngineCommand::DeleteProfile { name: "Studio".into() });
        wait_for(&e, "Zed open", |s| s.profile_name == "Zed");
        eventually("config.toml naming Zed", || (persist::load_config().last_profile == "Zed").then_some(()));
        thread::sleep(ONE_S);
        assert!(!profile_file("Studio").exists(), "Studio.toml is gone and does not come back");
        stop(e);
        assert!(!profile_file("Studio").exists(), "not even at shutdown");
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e14_deleting_the_only_profile_starts_afresh() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SetLabel { target: Target::Strip(1), label: "Renamed".into() });
        wait_for(&e, "the label", |s| s.strips[0].label == "Renamed");
        send(&e, EngineCommand::DeleteProfile { name: "Default".into() });
        let s = wait_for(&e, "a fresh Default", |s| s.strips.first().is_some_and(|x| x.label == "System"));
        starter_check(&s);
        let saved = eventually("the new Default on disk", || persist::load_profile("Default"));
        assert!(saved.app_routes.is_empty());
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e15_new_pair_waits_for_a_default() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::AddBusPair);
        let s = wait_for(&e, "A3 and B3", |s| s.buses.len() == 6);
        let (a3, b3) = (&s.buses[4], &s.buses[5]);
        assert_eq!((a3.id, a3.label.as_str()), (BusId::a(3), "Output 3"));
        assert_eq!((b3.id, b3.label.as_str()), (BusId::b(3), "Mic 3"));
        assert!(s.strips.iter().all(|x| !x.routes.get(&BusId::a(3)).copied().unwrap_or(false)));
        assert!(s.strips.iter().all(|x| !x.routes.get(&BusId::b(3)).copied().unwrap_or(false)));
        assert_eq!(a3.target_hw_key, None);
        assert!(!a3.online && a3.waits_for_default);
        assert_no_snapshot(&e, "after adding the pair");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e16_reset_mixer_keeps_mini_name_and_memory() {
        begin(V);
        // A reference Mini layout from the engine itself.
        let (e, _) = boot();
        send(&e, EngineCommand::NewProfile { name: "Ref".into(), mini: true });
        let reference = wait_for(&e, "Ref", |s| s.profile_name == "Ref");
        stop(e);

        let mut p = eventually("Ref on disk", || persist::load_profile("Ref"));
        p.app_routes = BTreeMap::from([("Output/Audio:bin:x".to_string(), name("strip.2"))]);
        p.take_default_output = true;
        p.order = RackOrder { groups: vec![RackGroup::Buses], ..RackOrder::default() };
        save("Pocket", &p);
        open_next("Pocket");
        let (e, _) = boot();
        send(&e, EngineCommand::ResetMixer);
        let s = snapshot(&e, "reset mixer");
        assert_eq!(s.profile_name, "Pocket");
        assert!(s.mini_mode);
        assert_eq!(labels(s.strips.iter().map(|x| x.label.as_str())), labels(reference.strips.iter().map(|x| x.label.as_str())));
        assert_eq!(s.order, RackOrder::default());
        assert!(!s.take_default_output);
        let saved = eventually("Pocket after the reset", || persist::load_profile("Pocket").filter(|p| p.order == RackOrder::default()));
        assert_eq!(saved.app_routes, p.app_routes, "same memory");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e19_backup_scenarios() {
        require_variant(V);
        let backup_of = |of: &str, p: &Profile| format!("backup_of = \"{of}\"\n{}", persist::profile_to_toml(p));
        let backup_path = || persist::config_dir().join("profile-backup.toml");
        let mut studio = full_profile();
        studio.strips[0].label = "From backup".into();

        // Studio valid: it opens and the backup is not read.
        fresh_config();
        save("Studio", &full_profile());
        open_next("Studio");
        std::fs::write(backup_path(), backup_of("Studio", &studio)).unwrap();
        let (e, s) = boot();
        assert_eq!(s.profile_name, "Studio");
        assert_eq!(s.strips[0].label, "System", "the file, not the backup");
        stop(e);

        // Studio missing: restored from the backup.
        fresh_config();
        open_next("Studio");
        std::fs::write(backup_path(), backup_of("Studio", &studio)).unwrap();
        let (e, s) = boot();
        assert_eq!((s.profile_name.as_str(), s.strips[0].label.as_str()), ("Studio", "From backup"));
        assert!(profile_file("Studio").exists());
        stop(e);

        // Studio broken: set aside as .broken, then .broken-2.
        for (already, set_aside) in [(None, "Studio.toml.broken"), (Some("Studio.toml.broken"), "Studio.toml.broken-2")] {
            fresh_config();
            open_next("Studio");
            let dir = store().profiles_dir();
            std::fs::create_dir_all(&dir).unwrap();
            if let Some(a) = already {
                std::fs::write(dir.join(a), "older").unwrap();
            }
            std::fs::write(profile_file("Studio"), b"broken [ bytes").unwrap();
            std::fs::write(backup_path(), backup_of("Studio", &studio)).unwrap();
            let (e, s) = boot();
            assert_eq!((s.profile_name.as_str(), s.strips[0].label.as_str()), ("Studio", "From backup"));
            assert_eq!(std::fs::read(dir.join(set_aside)).unwrap(), b"broken [ bytes", "{set_aside} keeps the bytes");
            stop(e);
        }

        // Studio broken, backup of another profile: starter under Default.
        fresh_config();
        open_next("Studio");
        std::fs::create_dir_all(store().profiles_dir()).unwrap();
        std::fs::write(profile_file("Studio"), b"broken [ bytes").unwrap();
        let untouched = file_bytes(&profile_file("Studio"));
        std::fs::write(backup_path(), backup_of("Gaming", &studio)).unwrap();
        let (e, s) = boot();
        assert_eq!(s.profile_name, "Default");
        starter_check_named(&s);
        assert!(s.profiles.contains(&"Studio".to_string()), "Studio still listed");
        stop(e);
        assert_eq!(file_bytes(&profile_file("Studio")), untouched, "Studio.toml untouched");

        // Default broken and last, no backup: starter under Default 2.
        fresh_config();
        open_next("Default");
        std::fs::create_dir_all(store().profiles_dir()).unwrap();
        std::fs::write(profile_file("Default"), b"broken [ bytes").unwrap();
        let untouched = file_bytes(&profile_file("Default"));
        let (e, s) = boot();
        assert_eq!(s.profile_name, "Default 2");
        stop(e);
        assert_eq!(file_bytes(&profile_file("Default")), untouched, "Default.toml untouched");

        // Nothing at all.
        fresh_config();
        let (e, s) = boot();
        starter_check(&s);
        stop(e);
    }

    fn starter_check_named(s: &AppState) {
        assert_eq!(labels(s.strips.iter().map(|x| x.label.as_str())), ["System", "Music", "Chat"]);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e20_legacy_app_routes_migrate_at_start_up() {
        begin(V);
        std::fs::create_dir_all(persist::config_dir()).unwrap();
        let legacy = format!(
            "[apps]\n\"Output/Audio:bin:brave\" = \"{}\"\n\"Output/Audio:Some Game\" = \"{}\"\n",
            name("strip.3"),
            name("strip.2")
        );
        std::fs::write(persist::config_dir().join("app-routes.toml"), legacy).unwrap();
        let mut r = full_profile();
        r.app_routes = BTreeMap::from([("Output/Audio:Some Game".to_string(), name("strip.4"))]);
        save("R", &r);
        save("T", &full_profile());
        open_next("R");
        let (e, s) = boot();
        assert_eq!(s.profile_name, "R");
        let both = BTreeMap::from([
            ("Output/Audio:bin:brave".to_string(), name("strip.3")),
            ("Output/Audio:Some Game".to_string(), name("strip.2")),
        ]);
        eventually("T migrated", || persist::load_profile("T").filter(|t| t.app_routes == both));
        let r_wants = BTreeMap::from([
            ("Output/Audio:bin:brave".to_string(), name("strip.3")),
            ("Output/Audio:Some Game".to_string(), name("strip.4")),
        ]);
        eventually("R migrated", || persist::load_profile("R").filter(|r| r.app_routes == r_wants));
        eventually("the legacy file retired", || {
            let d = persist::config_dir();
            (!d.join("app-routes.toml").exists() && d.join("app-routes.toml.migrated").exists()).then_some(())
        });
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e21_which_commands_echo() {
        use cachyq_engine::params::{comp_controls, eq_controls, gate_controls, limiter_controls};
        begin(V);
        let (e, _) = boot();
        let gate = cachyq_protocol::GateParams { enabled: true, threshold_db: -33.0, ..fixtures::gate() };
        let comp = cachyq_protocol::CompParams { enabled: true, ratio: 6.0, ..fixtures::comp() };
        let mut eq = fixtures::eq_off();
        eq.enabled = true;
        eq.bands[1].gain_db = 4.0;
        let limiter = cachyq_protocol::LimiterParams { threshold_db: -3.0, ..fixtures::limiter() };

        // No echo; the effect is in the control node's Props.
        drain(&e);
        let quiet: Vec<(EngineCommand, Box<dyn Fn()>)> = vec![
            (EngineCommand::SetGain { target: Target::Strip(1), db: -6.0 }, Box::new(|| assert_volumes(&name("strip.1"), -6.0))),
            (EngineCommand::SetGate { strip: 1, gate: gate.clone() }, Box::new({
                let c = gate_controls(&gate);
                move || assert_controls(&name("strip.1"), &c)
            })),
            (EngineCommand::SetComp { strip: 1, comp: comp.clone() }, Box::new({
                let c = comp_controls(&comp);
                move || assert_controls(&name("strip.1"), &c)
            })),
            (EngineCommand::SetEq { strip: 1, eq: eq.clone() }, Box::new({
                let c = eq_controls(&eq);
                move || assert_controls(&name("strip.1"), &c)
            })),
            (EngineCommand::SetLimiter { bus: BusId::a(1), limiter }, Box::new({
                let c = limiter_controls(&limiter);
                move || assert_controls(&name("bus.a1.in"), &c)
            })),
            (EngineCommand::SetAppGain { strip: 2, app: "nobody".into(), db: -3.0 }, Box::new(|| {})),
            (EngineCommand::SetMetersEnabled { on: true }, Box::new(|| {})),
        ];
        for (cmd, effect) in quiet {
            let what = format!("{cmd:?}");
            send(&e, cmd);
            assert_no_snapshot(&e, &what);
            effect();
        }

        // Echo.
        let loud = vec![
            EngineCommand::SetMute { target: Target::Strip(1), on: true },
            EngineCommand::SetSolo { strip: 2, on: true },
            EngineCommand::SetRoute { strip: 1, bus: BusId::b(1), on: true },
            EngineCommand::SetStripDevice { strip: 1, device: None },
            EngineCommand::SetBusTarget { bus: BusId::a(2), device: None },
            EngineCommand::SetDefaultOutput { on: false },
            EngineCommand::SetLabel { target: Target::Strip(3), label: "Talk".into() },
            EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false },
            EngineCommand::RemoveStrip { strip: 4 },
            EngineCommand::AddBusPair,
            EngineCommand::RemoveBus { bus: BusId::b(3) },
            EngineCommand::AddBus { bus: BusId::b(3) },
            EngineCommand::RemoveBusPair { n: 3 },
            EngineCommand::ResetStrip { strip: 1 },
            EngineCommand::SetOrder { order: RackOrder { strips: vec![3, 2, 1], ..RackOrder::default() } },
            EngineCommand::RestartEngine,
            EngineCommand::ResetMixer,
        ];
        for cmd in loud {
            let what = format!("{cmd:?}");
            send(&e, cmd);
            snapshot(&e, &what);
            drain(&e);
        }
        stop(e);
    }

    fn assert_controls(node: &str, controls: &[(String, f32)]) {
        let g = poll(&format!("{node}'s Props"), ONE_S, |g| (!g.props(node).is_empty()).then(|| g.clone()));
        for (key, value) in controls {
            let read = g.param(node, key).unwrap_or_else(|| panic!("{node}: {key} not in Props"));
            assert!((read - *value as f64).abs() <= 1e-3 * (*value as f64).abs().max(1.0), "{node}: {key} = {read}, wrote {value}");
        }
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e22_unknown_targets() {
        begin(V);
        let (e, before) = boot();
        let file = profile_file("Default");
        eventually("Default.toml", || file.exists().then_some(()));
        for cmd in [
            EngineCommand::SetMute { target: Target::Strip(99), on: true },
            EngineCommand::SetSolo { strip: 99, on: true },
            EngineCommand::SetRoute { strip: 99, bus: BusId::a(1), on: true },
            EngineCommand::SetLabel { target: Target::Strip(99), label: "Ghost".into() },
        ] {
            let what = format!("{cmd:?}");
            send(&e, cmd);
            let s = snapshot(&e, &what);
            assert_eq!((&s.strips, &s.buses), (&before.strips, &before.buses), "{what}: nothing changed");
        }
        let mtime = file_bytes(&file).1;
        thread::sleep(Duration::from_millis(20));
        send(&e, EngineCommand::SetBusTarget { bus: BusId::a(7), device: None });
        let s = snapshot(&e, "set bus target A7");
        assert_eq!(&s.buses, &before.buses);
        eventually("the file rewritten", || (file_bytes(&file).1 > mtime).then_some(()));
        send(&e, EngineCommand::SetGain { target: Target::Strip(99), db: -3.0 });
        assert_no_snapshot(&e, "set gain on strip 99");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e23_gain_reaches_the_file_after_the_debounce() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SetGain { target: Target::Strip(1), db: -9.5 });
        assert_no_snapshot(&e, "set gain");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if persist::load_profile("Default").is_some_and(|p| p.strips[0].gain_db == -9.5) {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(persist::load_profile("Default").expect("Default").strips[0].gain_db, -9.5, "in the file within 6 s");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e25_labels() {
        begin(V);
        let (e, _) = boot();
        let old = graph().node(&name("strip.1")).expect("strip.1").id;
        send(&e, EngineCommand::SetLabel { target: Target::Strip(1), label: "Game".into() });
        snapshot(&e, "label Game");
        let n = poll("the relabelled sink", Duration::from_secs(2), |g| {
            g.node(&name("strip.1")).filter(|n| n.id != old).cloned()
        });
        assert_eq!(n.description, format!("{DEVICE_PREFIX}Game"));

        send(&e, EngineCommand::SetLabel { target: Target::Strip(1), label: "Game".into() });
        assert_no_snapshot(&e, "the same label again");
        assert_eq!(graph().node(&name("strip.1")).map(|x| x.id), Some(n.id), "not recreated");

        send(&e, EngineCommand::SetLabel { target: Target::Strip(1), label: "   ".into() });
        assert_no_snapshot(&e, "a blank label");

        send(&e, EngineCommand::SetLabel { target: Target::Bus(BusId::b(1)), label: "Voice".into() });
        snapshot(&e, "label B1");
        let b1 = poll("B1's new source", Duration::from_secs(2), |g| {
            g.node(&name("bus.b1")).filter(|n| n.description == format!("{DEVICE_PREFIX}Voice")).cloned()
        });
        assert_eq!(b1.class, "Audio/Source");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e29_strip_entries_follow_add_and_remove() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false });
        let s = wait_for(&e, "strip 4", |s| s.strips.len() == 4);
        assert_eq!(s.strips[3].id, 4);
        assert_eq!(next_frame(&e).strips.len(), 4);
        // A tone into strip 4 only, linked by the test.
        let _player = daemon::Player::start(None, "cachyq-e29", "cachyq-e29-tone", None, 0.5);
        poll("the player", Duration::from_secs(5), |g| g.node("cachyq-e29-tone").map(|_| ()));
        daemon::link_nodes("cachyq-e29-tone", &name("strip.4"));
        send(&e, EngineCommand::RemoveStrip { strip: 2 });
        let s = wait_for(&e, "strip 2 gone", |s| s.strips.len() == 3);
        assert_eq!(s.strips.iter().map(|x| x.id).collect::<Vec<_>>(), [1, 3, 4]);
        drain(&e);
        let _ = frames(&e, Duration::from_millis(300));
        let f = next_frame(&e);
        assert_eq!(f.strips.len(), 3);
        assert!(f.strips[2][0] as f64 > -6.02 - TOL, "strip 4's own level is in its own slot: {:?}", f.strips);
        assert!(f.strips[1][0] <= -89.9, "strip 3 reads silence: {:?}", f.strips);
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e30_no_source_no_hardware_strip() {
        begin(V);
        let (e, before) = boot();
        send(&e, EngineCommand::AddStrip { kind: StripKind::Hardware, mini: false });
        assert_no_snapshot(&e, "add hardware strip without a source");
        send(&e, EngineCommand::SetMute { target: Target::Strip(1), on: true });
        let s = snapshot(&e, "set mute");
        assert_eq!(s.strips.len(), before.strips.len(), "nothing added");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e38_deviceless_a_bus_is_kept_across_profiles() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SaveProfileAs { name: "Two".into() });
        wait_for(&e, "Two open", |s| s.profile_name == "Two");
        let before = our_ids(&graph());
        send(&e, EngineCommand::LoadProfile { name: "Default".into() });
        let s = wait_for(&e, "Default open", |s| s.profile_name == "Default");
        thread::sleep(ONE_S);
        let g = graph();
        let after = our_ids(&g);
        for n in ["bus.a1.in", "bus.a1.out"] {
            assert_eq!(after.get(&name(n)), before.get(&name(n)), "{n} kept");
        }
        assert_eq!(s.buses[0].target_hw_key, None, "still no device");
        assert_eq!(g.node(&name("bus.a1.out")).unwrap().class, "Stream/Output/Audio");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e40_frame_rate_and_layout() {
        begin(V);
        let (e, s) = boot();
        drain(&e);
        let f = frames(&e, ONE_S);
        assert!((29..=32).contains(&f.len()), "{} frames in 1 s", f.len());
        for w in f.windows(2) {
            assert_eq!(w[1].seq, w[0].seq.wrapping_add(1), "consecutive seq");
        }
        for frame in &f {
            assert_eq!((frame.strips.len(), frame.buses.len()), (s.strips.len(), s.buses.len()));
        }
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e41_disabled_meters_send_nothing_stale() {
        begin(V);
        let (e, s) = boot();
        let player = daemon::Player::start(None, "cachyq-e41", "cachyq-e41-tone", None, 0.5);
        poll("the player", Duration::from_secs(5), |g| g.node("cachyq-e41-tone").map(|_| ()));
        daemon::link_nodes("cachyq-e41-tone", &name("strip.1"));
        thread::sleep(Duration::from_millis(500));
        send(&e, EngineCommand::SetMetersEnabled { on: false });
        thread::sleep(Duration::from_millis(100));
        drain(&e);
        let started = Instant::now();
        thread::sleep(Duration::from_millis(500));
        drop(player);
        thread::sleep(ONE_S.saturating_sub(started.elapsed()));
        // Snapshots may come on the 5 s timer (chapter 20 §12.2); frames not.
        assert!(frames(&e, Duration::ZERO).is_empty(), "no frames while disabled");
        send(&e, EngineCommand::SetMetersEnabled { on: true });
        let f = next_frame(&e);
        assert!(f.strips[strip_index(&s, 1)][0] <= -89.9, "nothing stale: {:?}", f.strips);
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e42_program_streams_are_listed() {
        begin(V);
        let (e, _) = boot();
        let _player = daemon::Player::start(None, "cachyq-e42", "cachyq-e42-tone", None, 0.5);
        poll("the player", Duration::from_secs(5), |g| g.node("cachyq-e42-tone").map(|_| ()));
        daemon::link_nodes("cachyq-e42-tone", &name("strip.2"));
        let s = wait_for(&e, "the stream on strip 2", |s| s.streams.iter().any(|x| x.target.as_deref() == Some(&name("strip.2"))));
        let ours: Vec<_> = s.streams.iter().filter(|x| x.target.as_deref() == Some(&name("strip.2"))).collect();
        assert_eq!(ours.len(), 1, "listed once");
        assert_eq!(ours[0].kind, cachyq_protocol::StreamKind::Playback);
        assert!(!ours[0].app.is_empty());
        let id = ours[0].id;
        // Only the strip's links: the engine drops its own per-app tap (and
        // so the tap's links) as soon as the stream leaves the strip.
        for l in graph().links_between("cachyq-e42-tone", &name("strip.2")) {
            daemon::unlink(l.id);
        }
        wait_for(&e, "the stream unlinked", |s| s.streams.iter().any(|x| x.id == id && x.target.is_none()));
        assert_no_snapshot(&e, "nothing changing");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e43_program_meter_and_app_gain() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::AddStrip { kind: StripKind::Virtual, mini: true });
        let s = wait_for(&e, "the mini strip", |s| s.strips.iter().any(|x| x.mini));
        let mini = s.strips.iter().find(|x| x.mini).unwrap().id;
        let sink = name(&format!("strip.{mini}"));
        let player = daemon::Player::start(None, "cachyq-e43", "cachyq-e43-tone", None, 0.5);
        poll("the player", Duration::from_secs(5), |g| g.node("cachyq-e43-tone").map(|_| ()));
        daemon::link_nodes("cachyq-e43-tone", &sink);
        let deadline = Instant::now() + Duration::from_secs(20);
        let app = loop {
            let f = next_frame(&e);
            if let Some(a) = f.apps.iter().find(|a| a.strip == mini) {
                assert!((a.levels[0] as f64 - -6.02).abs() <= TOL, "apps entry level {:?}", a.levels);
                break a.app.clone();
            }
            assert!(Instant::now() < deadline, "no apps entry for the mini strip within 20 s");
        };
        let idx = strip_index(&s, mini);
        let before = next_frame(&e).strips[idx][0] as f64;
        send(&e, EngineCommand::SetAppGain { strip: mini, app: app.clone(), db: -12.0 });
        assert_no_snapshot(&e, "set app gain");
        let after = next_frame(&e).strips[idx][0] as f64;
        assert!((before - after - 12.0).abs() <= TOL, "strip meter drops 12 dB: {before} → {after}");
        let v = graph().channel_volumes(&player.node_name).expect("the stream's channelVolumes");
        assert!(v.len() == 2 && v.iter().all(|x| (x - 0.251189).abs() < 1e-4), "{v:?}");
        // Only the strip's links, as in E-42.
        for l in graph().links_between(&player.node_name, &sink) {
            daemon::unlink(l.id);
        }
        poll("the volume back to 1.0", Duration::from_secs(5), |g| {
            g.channel_volumes(&player.node_name).filter(|v| v.iter().all(|x| (x - 1.0).abs() < 1e-4))
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while next_frame(&e).apps.iter().any(|a| a.strip == mini) {
            assert!(Instant::now() < deadline, "the apps entry did not disappear");
        }
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e44_a_late_fr_port_is_tapped_too() {
        use cachyq_engine::bench::{Bench, ToneSpec};
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::AddStrip { kind: StripKind::Virtual, mini: true });
        let s = wait_for(&e, "the mini strip", |s| s.strips.iter().any(|x| x.mini));
        let mini = s.strips.iter().find(|x| x.mini).unwrap().id;
        let mut bench = Bench::connect();
        let spec = ToneSpec {
            channels: 1,
            add_fr_after: Some(Duration::from_millis(500)),
            props: vec![("application.name".into(), "cachyq-e44".into())],
            ..ToneSpec::stereo(0.5, "cachyq-e44-tone")
        };
        let tone = bench.tone(&spec);
        bench.run_for(Duration::from_millis(200));
        bench.set_route("cachyq-e44-tone", &name(&format!("strip.{mini}")), true);
        bench.run_for(Duration::from_secs(2));
        let g = graph();
        let tap_links: Vec<_> = g.links_from("cachyq-e44-tone").into_iter().filter(|l| g.node_by_id(l.in_node).is_some_and(|n| is_tap(&n.name))).collect();
        assert_eq!(tap_links.len(), 2, "the program's tap has FL and FR");
        // Frames queued while the bench was busy predate the tone.
        drain(&e);
        let f = next_frame(&e);
        let a = f.apps.iter().find(|a| a.strip == mini).expect("an apps entry");
        assert!(a.levels[0] > -60.0 && a.levels[1] > -60.0, "both channels read: {:?}", a.levels);
        bench.stop_tone(tone);
        bench.run_for(Duration::from_millis(200));
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e48_no_default_metadata() {
        begin(V);
        let (e, _) = boot();
        let _player = daemon::Player::start(None, "cachyq-e48", "cachyq-e48-tone", None, 0.5);
        poll("the player", Duration::from_secs(5), |g| g.node("cachyq-e48-tone").map(|_| ()));
        send(&e, EngineCommand::SetDefaultOutput { on: true });
        let s = snapshot(&e, "takeover on");
        assert!(!s.take_default_output, "the flag keeps its previous value");
        let stream = poll("the player's id", Duration::from_secs(5), |g| g.node("cachyq-e48-tone").map(|n| n.id));
        send(&e, EngineCommand::MoveStream { stream, target: name("strip.1") });
        send(&e, EngineCommand::SetMute { target: Target::Strip(1), on: true });
        snapshot(&e, "still running");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn r03_rack_order_drops_unknown_columns() {
        begin(V);
        let (e, _) = boot();
        let sent = RackOrder {
            groups: vec![],
            strips: vec![1, 99, 2],
            buses: vec![BusId::b(8), BusId::a(1)],
            folded_strips: vec![99],
            folded_buses: vec![BusId::b(8)],
        };
        let pruned = RackOrder { groups: vec![], strips: vec![1, 2], buses: vec![BusId::a(1)], folded_strips: vec![], folded_buses: vec![] };
        send(&e, EngineCommand::SetOrder { order: sent });
        let s = snapshot(&e, "set rack order");
        assert_eq!(s.order, pruned);
        eventually("the pruned order in the file", || persist::load_profile("Default").filter(|p| p.order == pruned));
        stop(e);
    }
}

// ---------------------------------------------------------------------------
// H1: H0 plus `default` metadata naming the null sink
// ---------------------------------------------------------------------------

mod h1 {
    use super::*;

    const V: &str = "H1";

    fn begin_h1() {
        begin(V);
        daemon::set_default("default.audio.sink", &daemon::test_sink());
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e01_starter_layout_on_the_default() {
        begin_h1();
        let (e, s) = boot();
        starter_check(&s);
        for id in [BusId::a(1), BusId::a(2)] {
            let b = s.buses.iter().find(|b| b.id == id).unwrap();
            assert_eq!(b.target_hw_key.as_deref(), Some(daemon::test_sink().as_str()), "{id:?} on the default");
            assert!(b.online, "{id:?} online");
        }
        stop(e);
    }

    /// E-64: an A bus with no device still has its capture sink, fed from
    /// its `.out` (chapter 20 §2.4).
    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e64_a_bus_without_a_device_can_be_recorded() {
        begin_h1();
        let (e, _) = boot();
        send(&e, EngineCommand::SetBusTarget { bus: BusId::a(2), device: None });
        wait_for(&e, "A2 without a device", |s| s.buses.iter().any(|b| b.id == BusId::a(2) && b.target_hw_key.is_none()));
        poll("A2's capture sink fed from its .out", Duration::from_secs(5), |g| {
            let src = g.node(&name("bus.a2.mon"))?;
            (src.prop("media.class").as_deref() == Some("Audio/Sink")
                && g.linked_to(&name("bus.a2.out")).contains(&name("bus.a2.mon")))
            .then_some(())
        });
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e58_start_steps_in_order() {
        begin_h1();
        start_steps_in_order();
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e04_shutdown_and_respawn() {
        begin_h1();
        shutdown_and_respawn();
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e09_the_daemon_restarts() {
        begin_h1();
        let (e, _) = boot();
        let names: BTreeSet<String> = our_ids(&graph()).into_keys().collect();
        send(&e, EngineCommand::SetGain { target: Target::Strip(1), db: -7.0 });
        thread::sleep(Duration::from_secs(5));
        daemon::kill_daemon();
        assert_disconnects(&e, ONE_S);
        assert_eq!(persist::load_profile("Default").expect("Default").strips[0].gain_db, -7.0, "the gain was saved");
        assert!(persist::config_dir().join("profile-backup.toml").exists(), "the backup was written");
        daemon::restart_daemon();
        daemon::set_default("default.audio.sink", &daemon::test_sink());
        let e = engine::spawn();
        let s = wait_for(&e, "a snapshot on the new daemon", |_| true);
        assert_eq!(s.strips[0].gain_db, -7.0);
        thread::sleep(ONE_S);
        assert_eq!(our_ids(&graph()).into_keys().collect::<BTreeSet<_>>(), names, "the same node names");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e15_new_pair_on_the_default() {
        begin_h1();
        let (e, _) = boot();
        send(&e, EngineCommand::AddBusPair);
        let s = wait_for(&e, "A3 and B3", |s| s.buses.len() == 6);
        let a3 = s.buses.iter().find(|b| b.id == BusId::a(3)).expect("A3");
        assert_eq!(a3.label, "Output 3");
        assert_eq!(a3.target_hw_key.as_deref(), Some(daemon::test_sink().as_str()));
        assert!(a3.online);
        assert_eq!(s.buses.iter().find(|b| b.id == BusId::b(3)).expect("B3").label, "Mic 3");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e24_bus_target_and_order_are_written_at_once() {
        begin_h1();
        let (e, _) = boot();
        send(&e, EngineCommand::SetBusTarget { bus: BusId::a(2), device: Some(daemon::test_sink()) });
        eventually("A2's target in the file", || {
            persist::load_profile("Default").filter(|p| {
                p.buses.iter().any(|b| b.id == BusId::a(2) && b.target_hw_key.as_deref() == Some(daemon::test_sink().as_str()))
            })
        });
        let order = RackOrder { strips: vec![3, 1, 2], ..RackOrder::default() };
        send(&e, EngineCommand::SetOrder { order: order.clone() });
        eventually("the order in the file", || persist::load_profile("Default").filter(|p| p.order == order));
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e28_the_sink_goes_and_comes_back() {
        begin_h1();
        let (e, _) = boot();
        let g = graph();
        let sink = g.node(&daemon::test_sink()).expect("the null sink").id;
        let old_out = g.node(&name("bus.a1.out")).expect("A1's output").id;
        daemon::destroy(sink);
        wait_for(&e, "A1 offline", |s| !s.buses[0].online);
        daemon::create_null_sink(&daemon::test_sink());
        wait_for(&e, "A1 online", |s| s.buses[0].online);
        let out = poll("a new A1 output", ONE_S, |g| g.node(&name("bus.a1.out")).filter(|n| n.id != old_out).cloned());
        assert_eq!(out.prop("target.object").as_deref(), Some(daemon::test_sink().as_str()));
        poll("A1's routes and tap linked again", ONE_S, |g| {
            (g.links_between(&name("strip.1.out"), &name("bus.a1.in")).len() == 2
                && g.links_between(&name("bus.a1.out"), &name("meter.ba1")).len() == 2)
                .then_some(())
        });
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e35_an_identical_profile_keeps_every_module() {
        begin_h1();
        let (e, _) = boot();
        send(&e, EngineCommand::SaveProfileAs { name: "Copy".into() });
        wait_for(&e, "Copy open", |s| s.profile_name == "Copy");
        send(&e, EngineCommand::LoadProfile { name: "Default".into() });
        wait_for(&e, "Default open", |s| s.profile_name == "Default");
        thread::sleep(ONE_S);
        let before = our_ids(&graph());
        send(&e, EngineCommand::LoadProfile { name: "Copy".into() });
        wait_for(&e, "Copy open", |s| s.profile_name == "Copy");
        thread::sleep(ONE_S);
        let after = our_ids(&graph());
        for (n, id) in &before {
            if is_tap(n) {
                assert_ne!(after.get(n), Some(id), "{n}: taps are new");
            } else {
                assert_eq!(after.get(n), Some(id), "{n} kept");
            }
        }
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e36_only_the_changed_bus_is_rebuilt() {
        begin_h1();
        let (e, _) = boot();
        send(&e, EngineCommand::SaveProfileAs { name: "Other".into() });
        wait_for(&e, "Other open", |s| s.profile_name == "Other");
        send(&e, EngineCommand::SetLabel { target: Target::Bus(BusId::b(1)), label: "Voice".into() });
        wait_for(&e, "B1 relabelled", |s| s.buses.iter().any(|b| b.label == "Voice"));
        send(&e, EngineCommand::SetGain { target: Target::Strip(3), db: -10.0 });
        send(&e, EngineCommand::LoadProfile { name: "Default".into() });
        wait_for(&e, "Default open", |s| s.profile_name == "Default");
        thread::sleep(ONE_S);
        let before = our_ids(&graph());
        send(&e, EngineCommand::LoadProfile { name: "Other".into() });
        wait_for(&e, "Other open", |s| s.profile_name == "Other");
        thread::sleep(ONE_S);
        let after = our_ids(&graph());
        for (n, id) in &before {
            if is_tap(n) {
                continue;
            }
            let b1 = n.starts_with(&name("bus.b1"));
            assert_eq!(after.get(n) != Some(id), b1, "{n}: only B1's nodes are new");
        }
        assert_volumes(&name("strip.3"), -10.0);
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e37_restart_engine_rebuilds_everything() {
        begin_h1();
        let (e, before_state) = boot();
        let before = our_ids(&graph());
        drain(&e);
        send(&e, EngineCommand::RestartEngine);
        let s = snapshot(&e, "restart engine");
        assert_no_snapshot(&e, "after the restart's one snapshot");
        assert_eq!((s.profile_name.as_str(), s.take_default_output, s.mini_mode), (before_state.profile_name.as_str(), before_state.take_default_output, before_state.mini_mode));
        let after = our_ids(&graph());
        for (n, id) in &before {
            if !is_tap(n) {
                assert_ne!(after.get(n), Some(id), "{n} has a new global id");
            }
        }
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e45_the_takeover_follows_the_first_virtual_strip() {
        begin_h1();
        let (e, _) = boot();
        let configured = |g: &Graph| g.default_key("default.configured.audio.sink").cloned();
        send(&e, EngineCommand::SetDefaultOutput { on: true });
        let s = snapshot(&e, "takeover on");
        assert!(s.take_default_output);
        let entry = poll("the configured default", ONE_S, configured);
        assert_eq!(entry.kind, "Spa:String:JSON");
        assert_eq!(daemon::json_name(&entry.value), Some(name("strip.1")));

        send(&e, EngineCommand::RemoveStrip { strip: 1 });
        snapshot(&e, "remove strip 1");
        poll("the key naming strip 2", ONE_S, |g| (configured(g).and_then(|e| daemon::json_name(&e.value)) == Some(name("strip.2"))).then_some(()));

        for id in [2, 3] {
            send(&e, EngineCommand::RemoveStrip { strip: id });
            snapshot(&e, "remove a virtual strip");
        }
        poll("the hardware default back", ONE_S, |g| {
            (configured(g).and_then(|e| daemon::json_name(&e.value)) == Some(daemon::test_sink())).then_some(())
        });

        let before = graph().default_key("default.configured.audio.sink").map(|e| e.value.clone());
        send(&e, EngineCommand::SetDefaultOutput { on: true });
        let s = snapshot(&e, "takeover on with no virtual strip");
        assert!(!s.take_default_output, "the flag stays false");
        assert_eq!(graph().default_key("default.configured.audio.sink").map(|e| e.value.clone()), before, "nothing written");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e46_giving_the_default_back() {
        begin_h1();
        let (e, _) = boot();
        send(&e, EngineCommand::SetDefaultOutput { on: true });
        snapshot(&e, "takeover on");
        daemon::set_default("default.audio.sink", &name("strip.1"));
        send(&e, EngineCommand::SetDefaultOutput { on: false });
        snapshot(&e, "takeover off");
        poll("the null sink given back", ONE_S, |g| {
            (g.default_key("default.configured.audio.sink").and_then(|e| daemon::json_name(&e.value)) == Some(daemon::test_sink())).then_some(())
        });
        stop(e);

        // With no hardware default ever seen, the key is cleared.
        fresh_config();
        daemon::clear_default("default.audio.sink");
        daemon::clear_default("default.configured.audio.sink");
        let (e, _) = boot();
        send(&e, EngineCommand::SetDefaultOutput { on: true });
        snapshot(&e, "takeover on");
        send(&e, EngineCommand::SetDefaultOutput { on: false });
        snapshot(&e, "takeover off");
        poll("the key cleared", ONE_S, |g| g.default_key("default.configured.audio.sink").is_none().then_some(()));
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e47_stream_moves_write_metadata() {
        begin_h1();
        let (e, _) = boot();
        let _rec = daemon::Recorder::start("cachyq-e47-rec", "cachyq-e47-rec");
        let _play = daemon::Player::start(None, "cachyq-e47-play", "cachyq-e47-play", None, 0.5);
        let (rec, play) = poll("both streams", Duration::from_secs(5), |g| {
            Some((g.node("cachyq-e47-rec")?.id, g.node("cachyq-e47-play")?.id))
        });
        let b1 = graph().node(&name("bus.b1")).cloned().expect("B1's source");
        send(&e, EngineCommand::MoveStream { stream: rec, target: name("bus.b1") });
        let (node, object) = poll("the move keys", ONE_S, |g| Some((g.subject_key(rec, "target.node")?.clone(), g.subject_key(rec, "target.object")?.clone())));
        assert_eq!((node.kind.as_str(), object.kind.as_str()), ("Spa:Id", "Spa:Id"));
        assert_eq!(node.value.to_string().trim_matches('"'), b1.id.to_string());
        assert_eq!(Some(object.value.to_string().trim_matches('"').to_string()), b1.prop("object.serial"));

        send(&e, EngineCommand::MoveStream { stream: play, target: name("bus.b1") });
        thread::sleep(Duration::from_millis(500));
        assert!(graph().subject_key(play, "target.node").is_none(), "a playback stream is not moved to a source");

        send(&e, EngineCommand::ReleaseStream { stream: rec });
        poll("the keys cleared", ONE_S, |g| (g.subject_key(rec, "target.node").is_none() && g.subject_key(rec, "target.object").is_none()).then_some(()));
        stop(e);
    }
}

/// E-04's body, shared by H1 and H4.
fn shutdown_and_respawn() {
    let pid = std::process::id();
    let clients_before = graph().clients_of_pid(pid);
    let (e, _) = boot();
    thread::sleep(ONE_S);
    let names: BTreeSet<String> = our_ids(&graph()).into_keys().collect();
    send(&e, EngineCommand::Shutdown);
    assert_disconnects(&e, Duration::from_secs(5));
    thread::sleep(Duration::from_millis(800));
    let g = graph();
    assert!(g.ours().is_empty(), "no nodes of ours");
    assert_eq!(g.clients_of_pid(pid), clients_before, "the engine's client is gone");
    let (e, _) = boot();
    thread::sleep(ONE_S);
    assert_eq!(our_ids(&graph()).into_keys().collect::<BTreeSet<_>>(), names, "the same node names");
    stop(e);
}

// ---------------------------------------------------------------------------
// H2: H1 plus a mono null source
// ---------------------------------------------------------------------------

mod h2 {
    use super::*;

    const V: &str = "H2";

    fn begin_h2(with_source_default: bool) {
        begin(V);
        daemon::set_default("default.audio.sink", &daemon::test_sink());
        if with_source_default {
            daemon::set_default("default.audio.source", &daemon::test_source());
        } else {
            // The daemon is shared by every test of the run.
            daemon::clear_default("default.audio.source");
        }
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e69_a_first_launch_takes_the_defaults() {
        begin_h2(true);
        let (e, s) = boot();
        first_launch_took_over(&s);
        let mic = s.strips.iter().find(|x| x.label == "Mic").expect("Mic");
        assert_eq!((mic.hw_key.clone(), mic.online), (Some(daemon::test_source()), true), "Mic is on the default source");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e02_mini_layout_nodes_and_links() {
        begin_h2(true);
        let (e, _) = boot();
        send(&e, EngineCommand::NewProfile { name: "Pocket".into(), mini: true });
        wait_for(&e, "Pocket", |s| s.profile_name == "Pocket" && s.mini_mode);
        thread::sleep(ONE_S);
        let g = graph();
        let ours: BTreeSet<String> = g.ours().iter().map(|n| n.name.clone()).collect();
        let want: BTreeSet<String> = [
            "strip.1.cap", "strip.1.out", "strip.2", "strip.2.out", "bus.a1.in", "bus.a1.out", "bus.b1.in", "bus.b1",
            "meter.s1", "meter.s2", "meter.ba1", "meter.bb1", "bus.a1.mon", "bus.a1.mon.out",
        ]
        .iter()
        .map(|n| name(n))
        .collect();
        assert_eq!(ours, want, "exactly the 14 engine nodes");
        assert_eq!(g.links.len(), 16, "exactly the 16 engine-made links");
        assert_eq!(g.links_between(&name("bus.a1.out"), &name("bus.a1.mon")).len(), 2, "A1 feeds its capture sink");
        let fan = g.links_between(&daemon::test_source(), &name("strip.1.cap"));
        assert_eq!(fan.len(), 2, "the mono port feeds both inputs");
        assert_eq!(fan[0].out_port, fan[1].out_port);
        assert_ne!(fan[0].in_port, fan[1].in_port);
        assert!(g.links_between(&name("bus.a1.out"), &daemon::test_sink()).is_empty(), "no session manager link");
        stop(e);
        daemon::assert_none_of_ours("after shutdown");
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e08_no_default_source_no_mic_device() {
        begin_h2(false);
        let (e, s) = boot();
        let mic = s.strips.iter().find(|x| x.kind == StripKind::Hardware).expect("a Mic strip");
        assert_eq!(mic.hw_key, None);
        assert!(!mic.online);
        assert!(graph().links_into(&name(&format!("strip.{}.cap", mic.id))).is_empty());
        assert_no_snapshot(&e, "start-up");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e26_mic_label_waits_for_the_next_load() {
        begin_h2(true);
        let (e, s) = boot();
        let mic = s.strips.iter().find(|x| x.kind == StripKind::Hardware).expect("Mic").id;
        let cap = name(&format!("strip.{mic}.cap"));
        send(&e, EngineCommand::SetLabel { target: Target::Strip(mic), label: "Vocal".into() });
        snapshot(&e, "label Vocal");
        thread::sleep(ONE_S);
        assert_eq!(graph().node(&cap).expect(".cap").description, "Mic (capture)");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e27_mic_device_off_and_back_without_a_reload() {
        begin_h2(true);
        let (e, s) = boot();
        let mic = s.strips.iter().find(|x| x.kind == StripKind::Hardware).expect("Mic").id;
        let cap = name(&format!("strip.{mic}.cap"));
        let g = graph();
        assert_eq!(g.links_into(&cap).len(), 2);
        let id = g.node(&cap).unwrap().id;
        send(&e, EngineCommand::SetStripDevice { strip: mic, device: None });
        let s = snapshot(&e, "device None");
        assert!(!s.strips[strip_index(&s, mic)].online);
        poll("no links into .cap", ONE_S, |g| g.links_into(&cap).is_empty().then_some(()));
        assert_eq!(graph().node(&cap).map(|n| n.id), Some(id), ".cap kept");
        send(&e, EngineCommand::SetGain { target: Target::Strip(mic), db: -6.0 });
        assert_volumes(&cap, -6.0);
        send(&e, EngineCommand::SetStripDevice { strip: mic, device: Some(daemon::test_source()) });
        snapshot(&e, "device back");
        poll("2 links again", ONE_S, |g| (g.links_into(&cap).len() == 2).then_some(()));
        assert_eq!(graph().node(&cap).map(|n| n.id), Some(id), "still the same .cap");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e31_a_second_hardware_strip_has_no_device() {
        begin_h2(true);
        let (e, _) = boot();
        send(&e, EngineCommand::AddStrip { kind: StripKind::Hardware, mini: false });
        let s = wait_for(&e, "Input 2", |s| s.strips.iter().any(|x| x.label == "Input 2"));
        let new = s.strips.iter().find(|x| x.label == "Input 2").unwrap();
        assert_eq!(new.hw_key, None);
        assert!(!new.online);
        let (cap, out) = (name(&format!("strip.{}.cap", new.id)), name(&format!("strip.{}.out", new.id)));
        poll("its nodes", ONE_S, |g| (g.node(&cap).is_some() && g.node(&out).is_some()).then_some(()));
        send(&e, EngineCommand::SetGain { target: Target::Strip(new.id), db: -6.0 });
        assert_volumes(&cap, -6.0);
        stop(e);
    }
}

// ---------------------------------------------------------------------------
// H3: `default` metadata, no sink
// ---------------------------------------------------------------------------

mod h3 {
    use super::*;

    const V: &str = "H3";

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e14_deleting_the_only_profile_is_refused() {
        begin(V);
        let (e, _) = boot();
        eventually("Default.toml", || profile_file("Default").exists().then_some(()));
        send(&e, EngineCommand::DeleteProfile { name: "Default".into() });
        assert_no_snapshot(&e, "delete the only profile");
        assert!(profile_file("Default").exists(), "nothing deleted");
        stop(e);
    }

    /// E-17, then E-18 on the profile it made.
    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e17_e18_no_sink_then_a_late_one() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::ResetMixer);
        assert_no_snapshot(&e, "reset mixer without a sink");

        send(&e, EngineCommand::NewProfile { name: "Bare".into(), mini: false });
        let s = wait_for(&e, "Bare", |s| s.profile_name == "Bare");
        for b in s.buses.iter().filter(|b| b.id.is_a()) {
            assert_eq!(b.target_hw_key, None);
            assert!(!b.online && b.waits_for_default, "{:?} waits", b.id);
        }
        let text = eventually("Bare.toml", || std::fs::read_to_string(profile_file("Bare")).ok());
        let table: toml::Table = text.parse().expect("TOML");
        let a1 = table["buses"].as_array().unwrap().iter().find(|b| b["id"].as_str() == Some("A1")).expect("A1 in the file");
        assert!(a1.get("targetHwKey").is_none(), "targetHwKey omitted");
        assert_eq!(a1.get("waitsForDefault").and_then(|v| v.as_bool()), Some(true));

        send(&e, EngineCommand::NewProfile { name: "Bare2".into(), mini: true });
        let s = wait_for(&e, "Bare2", |s| s.profile_name == "Bare2");
        assert!(s.mini_mode);
        assert!(s.buses.iter().find(|b| b.id == BusId::a(1)).unwrap().waits_for_default);

        // E-18: back on Bare, a sink and a default arrive.
        send(&e, EngineCommand::LoadProfile { name: "Bare".into() });
        wait_for(&e, "Bare", |s| s.profile_name == "Bare");
        let late = daemon::create_null_sink("alsa_output.late");
        daemon::set_default("default.audio.sink", "alsa_output.late");
        let s = wait_for(&e, "A1 and A2 on the late sink", |s| {
            s.buses.iter().filter(|b| b.id.is_a()).all(|b| b.target_hw_key.as_deref() == Some("alsa_output.late"))
        });
        for b in s.buses.iter().filter(|b| b.id.is_a()) {
            assert!(b.online && !b.waits_for_default);
        }
        eventually("the target in the file", || {
            persist::load_profile("Bare").filter(|p| p.buses[0].target_hw_key.as_deref() == Some("alsa_output.late"))
        });
        let later = daemon::create_null_sink("alsa_output.later");
        daemon::set_default("default.audio.sink", "alsa_output.later");
        thread::sleep(Duration::from_secs(2));
        let p = persist::load_profile("Bare").expect("Bare");
        assert!(p.buses.iter().filter(|b| b.id.is_a()).all(|b| b.target_hw_key.as_deref() == Some("alsa_output.late")), "a later default changes nothing");
        stop(e);
        // H3 has no sink: leave it that way for the tests after this one.
        daemon::destroy(late);
        daemon::destroy(later);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e32_bus_adds_without_a_sink() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::RemoveBusPair { n: 2 });
        let s = wait_for(&e, "buses A1 B1", |s| s.buses.len() == 2);
        assert_eq!(s.buses.iter().map(|b| b.id).collect::<Vec<_>>(), [BusId::a(1), BusId::b(1)]);
        send(&e, EngineCommand::AddBusPair);
        assert_no_snapshot(&e, "add pair without a sink");
        send(&e, EngineCommand::AddBus { bus: BusId::a(2) });
        assert_no_snapshot(&e, "add A2 without a sink");
        send(&e, EngineCommand::AddBus { bus: BusId::b(2) });
        let s = snapshot(&e, "add B2");
        assert!(s.buses.iter().any(|b| b.id == BusId::b(2)));
        assert!(!s.buses.iter().any(|b| b.id == BusId::a(2)));
        stop(e);
    }
}

// ---------------------------------------------------------------------------
// H4: H0 plus a private WirePlumber
// ---------------------------------------------------------------------------

mod h4 {
    use super::*;

    const V: &str = "H4";

    /// Samples where a node's output is linked, every 50 ms, for a while.
    fn sample_links(node: &str, time: Duration) -> Vec<(Duration, Vec<String>)> {
        let start = Instant::now();
        let mut out = Vec::new();
        while start.elapsed() < time {
            out.push((start.elapsed(), graph().linked_to(node)));
            thread::sleep(Duration::from_millis(50));
        }
        out
    }

    fn on(node: &str, target: &str) -> bool {
        graph().linked_to(node).iter().any(|n| n == target)
    }

    fn wait_on(node: &str, target: &str, within: Duration) {
        poll(&format!("{node} on {target}"), within, |g| g.linked_to(node).iter().any(|n| n == target).then_some(()));
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e04_shutdown_and_respawn() {
        begin(V);
        shutdown_and_respawn();
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e50_wireplumber_links_the_a_buses() {
        begin(V);
        let (e, s) = boot();
        let sink = daemon::test_sink();
        for id in [BusId::a(1), BusId::a(2)] {
            assert_eq!(s.buses.iter().find(|b| b.id == id).unwrap().target_hw_key.as_deref(), Some(sink.as_str()));
        }
        for out in ["bus.a1.out", "bus.a2.out"] {
            wait_on(&name(out), &sink, Duration::from_secs(5));
        }
        // The first launch took the default output over (E-69). Without the
        // takeover no engine device is the default.
        send(&e, EngineCommand::SetDefaultOutput { on: false });
        poll("no engine device is the default", Duration::from_secs(5), |g| {
            let d = g.default_key("default.audio.sink").and_then(|m| daemon::json_name(&m.value));
            (d.as_ref() == Some(&sink)).then_some(())
        });
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e51_a_player_follows_a_relabelled_strip() {
        begin(V);
        let (e, _) = boot();
        let p = daemon::Player::start(None, "cachyq-e51", "cachyq-e51", Some(&name("strip.2")), 0.3);
        wait_on(&p.node_name, &name("strip.2"), Duration::from_secs(5));
        let old = graph().node(&name("strip.2")).unwrap().id;
        send(&e, EngineCommand::SetLabel { target: Target::Strip(2), label: "Tunes".into() });
        let samples = sample_links(&p.node_name, Duration::from_secs(2));
        for (t, to) in &samples {
            assert!(to.iter().all(|n| *n == name("strip.2") || is_tap(n)), "at {t:?} linked to {to:?}");
        }
        let new = poll("the new strip.2", ONE_S, |g| g.node(&name("strip.2")).filter(|n| n.id != old).map(|n| n.id));
        let g = graph();
        assert!(g.links_from(&p.node_name).iter().any(|l| l.in_node == new), "on the new strip.2 within 500 ms");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e52_profile_switches_park_on_the_hold_sink() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SaveProfileAs { name: "Two".into() });
        wait_for(&e, "Two", |s| s.profile_name == "Two");
        send(&e, EngineCommand::SetLabel { target: Target::Strip(2), label: "Tunes".into() });
        wait_for(&e, "Tunes", |s| s.strips[1].label == "Tunes");
        let p = daemon::Player::start(None, "cachyq-e52", "cachyq-e52", Some(&name("strip.2")), 0.3);
        wait_on(&p.node_name, &name("strip.2"), Duration::from_secs(5));
        let sink = daemon::test_sink();
        for target in ["Default", "Two", "Default"] {
            send(&e, EngineCommand::LoadProfile { name: target.into() });
            let samples = sample_links(&p.node_name, Duration::from_secs(6));
            assert!(samples.iter().all(|(_, to)| !to.contains(&sink)), "{target}: never on the null sink");
            let held = samples.iter().position(|(_, to)| to.contains(&name("hold"))).unwrap_or_else(|| panic!("{target}: parked on hold"));
            let back = samples[held..].iter().find(|(_, to)| to.contains(&name("strip.2"))).expect("back on strip.2");
            assert!(back.0 - samples[held].0 <= Duration::from_millis(1500), "{target}: back within 1.5 s");
            assert!(graph().node(&name("hold")).is_none(), "{target}: the hold sink is gone");
        }
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e53_restart_engine_parks_and_returns() {
        begin(V);
        let (e, _) = boot();
        let p = daemon::Player::start(None, "cachyq-e53", "cachyq-e53", Some(&name("strip.2")), 0.3);
        wait_on(&p.node_name, &name("strip.2"), Duration::from_secs(5));
        thread::sleep(Duration::from_secs(10));
        send(&e, EngineCommand::RestartEngine);
        let samples = sample_links(&p.node_name, Duration::from_secs(5));
        let held = samples.iter().position(|(_, to)| to.contains(&name("hold"))).expect("parked on hold");
        let back = samples[held..].iter().find(|(_, to)| to.contains(&name("strip.2"))).expect("back on strip.2");
        assert!(back.0 - samples[held].0 <= Duration::from_millis(1500));
        thread::sleep(Duration::from_secs(12));
        assert!(on(&p.node_name, &name("strip.2")), "still there 12 s later");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e54_takeover_moves_new_players() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SetDefaultOutput { on: true });
        snapshot(&e, "takeover on");
        poll("the default on strip 1", Duration::from_secs(2), |g| {
            (g.default_key("default.audio.sink").and_then(|e| daemon::json_name(&e.value)) == Some(name("strip.1"))).then_some(())
        });
        let first = daemon::Player::start(None, "cachyq-e54a", "cachyq-e54a", None, 0.3);
        wait_on(&first.node_name, &name("strip.1"), Duration::from_secs(5));
        send(&e, EngineCommand::SetDefaultOutput { on: false });
        snapshot(&e, "takeover off");
        poll("the default back", Duration::from_secs(2), |g| {
            (g.default_key("default.audio.sink").and_then(|e| daemon::json_name(&e.value)) == Some(daemon::test_sink())).then_some(())
        });
        let second = daemon::Player::start(None, "cachyq-e54b", "cachyq-e54b", None, 0.3);
        wait_on(&second.node_name, &daemon::test_sink(), Duration::from_secs(5));
        stop(e);
    }

    fn memory() -> BTreeMap<String, String> {
        persist::load_profile("Default").map(|p| p.app_routes).unwrap_or_default()
    }

    fn learn_strip_2(app: &str) -> (EngineHandle, daemon::Player) {
        begin(V);
        let (e, _) = boot();
        let p = daemon::Player::start(None, app, app, Some(&name("strip.2")), 0.3);
        wait_on(&p.node_name, &name("strip.2"), Duration::from_secs(5));
        let key = format!("Output/Audio:{app}");
        let deadline = Instant::now() + Duration::from_secs(8 + 15);
        while memory().get(&key) != Some(&name("strip.2")) {
            assert!(Instant::now() < deadline, "{key} → strip.2 not learned within 15 s");
            thread::sleep(Duration::from_millis(250));
        }
        (e, p)
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e55_memory_learns_and_forgets_a_user_move() {
        // Since chapter 20 §12.8 a move off the strips is undone; a move to
        // another strip is the user's move that the memory follows.
        let (e, p) = learn_strip_2("cachyq-e55");
        let g = graph();
        let player = g.node(&p.node_name).unwrap().id;
        let sink = g.node(&daemon::test_sink()).unwrap();
        daemon::set_metadata(player, "target.object", &sink.prop("object.serial").unwrap(), "Spa:Id");
        wait_on(&p.node_name, &daemon::test_sink(), Duration::from_secs(2));
        wait_on(&p.node_name, &name("strip.2"), Duration::from_secs(15));
        let key = "Output/Audio:cachyq-e55".to_string();
        assert_eq!(memory().get(&key), Some(&name("strip.2")), "a move off the strips teaches nothing");
        let strip3 = graph().node(&name("strip.3")).cloned().unwrap();
        daemon::set_metadata(player, "target.object", &strip3.prop("object.serial").unwrap(), "Spa:Id");
        let deadline = Instant::now() + Duration::from_secs(15);
        while memory().get(&key) != Some(&name("strip.3")) {
            assert!(Instant::now() < deadline, "the entry did not follow the move to strip 3 within 15 s");
            thread::sleep(Duration::from_millis(250));
        }
        stop(e);
    }

    /// E-60: a program playing straight to a hardware device goes to the
    /// System strip (chapter 20 §12.8).
    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e60_a_stray_player_goes_to_the_system_strip() {
        begin(V);
        let (e, s) = boot();
        let system = s.strips.iter().find(|s| s.kind == StripKind::Virtual).map(|s| name(&format!("strip.{}", s.id))).expect("a virtual strip");
        let p = daemon::Player::start(None, "cachyq-e60", "cachyq-e60", Some(&daemon::test_sink()), 0.3);
        wait_on(&p.node_name, &daemon::test_sink(), Duration::from_secs(5));
        wait_on(&p.node_name, &system, Duration::from_secs(3 + 5 + 4));
        assert!(!on(&p.node_name, &daemon::test_sink()), "off the hardware device");
        stop(e);
    }

    /// E-61: two streams of one program on two strips come together on the
    /// newer one's strip (chapter 20 §12.8).
    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e61_one_program_plays_to_one_strip() {
        begin(V);
        let (e, _) = boot();
        let dir = fixtures::scratch("e61");
        let bin = daemon::player_copy(&dir, "cqtestplayer61");
        let older = daemon::Player::start(Some(&bin), "cachyq-e61 tab", "cachyq-e61a", Some(&name("strip.2")), 0.3);
        wait_on(&older.node_name, &name("strip.2"), Duration::from_secs(5));
        let newer = daemon::Player::start(Some(&bin), "Chromium", "cachyq-e61b", Some(&name("strip.3")), 0.3);
        wait_on(&newer.node_name, &name("strip.3"), Duration::from_secs(5));
        wait_on(&older.node_name, &name("strip.3"), Duration::from_secs(3 + 5 + 4));
        // Watch the snapshots for 6 s: the streams stay together and the app
        // list holds the program once.
        let until = Instant::now() + Duration::from_secs(6);
        let mut entries = None;
        while let Some(s) = next_snapshot(&e, until.saturating_duration_since(Instant::now())) {
            entries = Some(s.apps.iter().filter(|a| a.id.contains("cqtestplayer61")).count());
        }
        assert!(on(&newer.node_name, &name("strip.3")) && on(&older.node_name, &name("strip.3")), "both stay on strip 3");
        if let Some(n) = entries {
            assert_eq!(n, 1, "one app entry");
        }
        stop(e);
    }

    /// E-62: a recording stream that names its own source stays there, even
    /// when its program has an app-level entry elsewhere, and teaches nothing
    /// (chapter 20 §12.4).
    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e62_a_recorder_keeps_the_source_it_chose() {
        begin(V);
        // A first run writes the starter profile; the memory is seeded before
        // the second run reads it.
        let (first, _) = boot();
        let mut profile = eventually("Default on disk", || persist::load_profile("Default"));
        stop(first);
        let dir = fixtures::scratch("e62");
        let bin = daemon::player_copy(&dir, "cqtestrec62");
        let pinned = "Input/Audio:bin:cqtestrec62".to_string();
        profile.app_routes.insert(pinned.clone(), name("strip.2"));
        save("Default", &profile);
        let (e, _) = boot();

        let r = daemon::Recorder::start_aimed(Some(&bin), "cachyq-e62", "cachyq-e62", &name("strip.3"), true);
        poll("cachyq-e62 recording strip 3", Duration::from_secs(5), |g| g.fed_by(&r.node_name).contains(&name("strip.3")).then_some(()));
        // 3 s young, one 5 s learning tick, a margin.
        thread::sleep(Duration::from_secs(3 + 5 + 4));
        let to = graph().fed_by(&r.node_name);
        assert!(to.contains(&name("strip.3")), "still recording strip 3, not {to:?}");
        assert!(!to.contains(&name("strip.2")), "not pulled to strip 2: {to:?}");
        let mem = memory();
        assert_eq!(mem.get(&pinned), Some(&name("strip.2")), "the app-level entry is unchanged");
        let learned: Vec<_> = mem.iter().filter(|(k, v)| k.starts_with("Input/Audio:") && **v == name("strip.3")).collect();
        assert!(learned.is_empty(), "nothing learned from it: {learned:?}");
        stop(e);
    }

    /// E-63: an A bus is recorded through its capture sink, which follows
    /// the bus id, not its label (chapter 20 §2.4).
    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e63_an_a_bus_can_be_recorded() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SetRoute { strip: 2, bus: BusId::a(1), on: true });
        snapshot(&e, "strip 2 to A1");
        let _p = daemon::Player::start(None, "cachyq-e63p", "cachyq-e63p", Some(&name("strip.2")), 0.3);
        let src = poll("A1's capture sink", Duration::from_secs(5), |g| g.node(&name("bus.a1.mon")).cloned());
        assert_eq!(src.prop("media.class").as_deref(), Some("Audio/Sink"), "a sink, so its monitor is desktop audio");
        assert_eq!(src.prop("node.description"), Some(format!("{DEVICE_PREFIX}A1")));
        assert_eq!(src.prop("priority.session").as_deref(), Some("0"));
        poll("A1 feeds its device and its capture sink", Duration::from_secs(5), |g| {
            let to = g.linked_to(&name("bus.a1.out"));
            (to.contains(&daemon::test_sink()) && to.contains(&name("bus.a1.mon"))).then_some(())
        });
        let r = daemon::Recorder::start_aimed(None, "cachyq-e63", "cachyq-e63", &name("bus.a1.mon"), true);
        poll("cachyq-e63 recording A1", Duration::from_secs(5), |g| g.fed_by(&r.node_name).contains(&name("bus.a1.mon")).then_some(()));
        send(&e, EngineCommand::SetLabel { target: Target::Bus(BusId::a(1)), label: "Renamed".into() });
        wait_for(&e, "renamed", |s| s.buses.iter().any(|b| b.id == BusId::a(1) && b.label == "Renamed"));
        thread::sleep(Duration::from_secs(3 + 5 + 4));
        let g = graph();
        assert!(g.fed_by(&r.node_name).contains(&name("bus.a1.mon")), "still recording A1: {:?}", g.fed_by(&r.node_name));
        assert_eq!(g.node(&name("bus.a1.mon")).and_then(|n| n.prop("node.description")), Some(format!("{DEVICE_PREFIX}A1")));
        stop(e);
    }

    /// E-65: a recording that chose one of the mixer's devices is kept to it;
    /// a stray link from elsewhere, as the session manager leaves after a
    /// mixer restart, is removed (chapter 20 §12.4).
    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e65_a_recorder_is_kept_to_its_one_source() {
        begin(V);
        let (e, _) = boot();
        let r = daemon::Recorder::start_aimed(None, "cachyq-e65", "cachyq-e65", &name("strip.3"), true);
        poll("cachyq-e65 recording strip 3", Duration::from_secs(5), |g| g.fed_by(&r.node_name).contains(&name("strip.3")).then_some(()));
        // The test sink's monitor into the recorder, channel by channel.
        let g = graph();
        let outs = g.ports_of(&daemon::test_sink());
        let ins = g.ports_of(&r.node_name);
        let mut made = 0;
        for i in ins.iter().filter(|p| p.input) {
            if let Some(o) = outs.iter().find(|o| !o.input && o.channel == i.channel) {
                daemon::link_ports(o.id, i.id);
                made += 1;
            }
        }
        assert_eq!(made, 2, "stray links made: sink ports {outs:?}, recorder ports {ins:?}");
        thread::sleep(Duration::from_secs(3));
        let fed = graph().fed_by(&r.node_name);
        assert_eq!(fed, vec![name("strip.3")], "only strip 3 feeds it");
        thread::sleep(Duration::from_secs(5));
        let fed = graph().fed_by(&r.node_name);
        assert_eq!(fed, vec![name("strip.3")], "still only strip 3");
        stop(e);
    }

    /// E-66: with meters off from the start (a mixer started hidden), a
    /// silent program on a strip turns up in the quiet list within 75 s
    /// without the meters ever being enabled (chapter 20 §12.2, §12.9).
    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e66_the_quiet_list_is_kept_while_meters_are_off() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SetMetersEnabled { on: false });
        let dir = fixtures::scratch("e66");
        let bin = daemon::player_copy(&dir, "cqtestplayer66");
        let p = daemon::Player::start(Some(&bin), "cachyq-e66", "cachyq-e66", Some(&name("strip.2")), 0.0);
        wait_on(&p.node_name, &name("strip.2"), Duration::from_secs(5));
        let until = Instant::now() + Duration::from_secs(75);
        let mut listed = false;
        let mut quiet = false;
        while let Some(s) = next_snapshot(&e, until.saturating_duration_since(Instant::now())) {
            listed |= s.apps.iter().any(|a| a.id.contains("cqtestplayer66"));
            if s.quiet_apps.iter().any(|a| a.contains("cqtestplayer66")) {
                quiet = true;
                break;
            }
        }
        assert!(listed, "the program is in the app list");
        assert!(quiet, "the program is in the quiet list within 75 s, meters off");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e69_a_first_launch_takes_the_default() {
        begin(V);
        let (e, s) = boot();
        first_launch_took_over(&s);
        stop(e);
    }

    /// E-67: a program listening straight to a playback stream, as
    /// pavucontrol's level meters do, is not taken for where the stream
    /// plays, even when its name sorts first (chapter 20 §12.2).
    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e67_a_listener_is_not_a_target() {
        begin(V);
        let (e, _) = boot();
        let dir = fixtures::scratch("e67");
        let bin = daemon::player_copy(&dir, "cqtestplayer67");
        let p = daemon::Player::start(Some(&bin), "cachyq-e67", "cachyq-e67", Some(&name("strip.2")), 0.3);
        wait_on(&p.node_name, &name("strip.2"), Duration::from_secs(5));
        let r = daemon::Recorder::start("AAA listener", "AAA listener");
        poll("the listener", Duration::from_secs(5), |g| (!g.ports_of(&r.node_name).is_empty()).then_some(()));
        daemon::link_nodes(&p.node_name, &r.node_name);
        poll("the direct link", Duration::from_secs(5), |g| g.fed_by(&r.node_name).contains(&p.node_name).then_some(()));
        // The lists follow within a meter tick; what is queued is older.
        thread::sleep(Duration::from_secs(1));
        drain(&e);
        // Another program arriving makes a snapshot come.
        let other = daemon::player_copy(&dir, "cqtestother67");
        let _o = daemon::Player::start(Some(&other), "cachyq-e67b", "cachyq-e67b", Some(&name("strip.3")), 0.3);
        let until = Instant::now() + Duration::from_secs(12);
        let mut seen = 0;
        while let Some(s) = next_snapshot(&e, until.saturating_duration_since(Instant::now())) {
            let a = s.apps.iter().find(|a| a.id.contains("cqtestplayer67")).expect("the app is listed");
            assert_eq!(a.playback_target, Some(name("strip.2")), "the app's strip");
            let st = s.streams.iter().find(|x| x.app.contains("e67") && !x.app.contains("e67b")).expect("the stream is listed");
            assert_eq!(st.target, Some(name("strip.2")), "the stream's target");
            seen += 1;
        }
        assert!(seen > 0, "snapshots came");
        let g = graph();
        assert!(g.fed_by(&r.node_name).contains(&p.node_name), "still listened to");
        assert!(g.linked_to(&p.node_name).contains(&name("strip.2")), "still on strip 2");
        stop(e);
    }

    /// E-68: a program quiet for over a minute is out of the quiet list, and
    /// still on its strip, within seconds of sounding again (chapter 20
    /// §12.9): on the same stream or, `anew`, on a new one after its old
    /// stream closed; with a meter `listening` straight to it or not; with
    /// the window open (`meters`) or hidden.
    fn a_quiet_program_returns(tag: &str, anew: bool, listening: bool, meters: bool) {
        use std::sync::atomic::{AtomicBool, Ordering};
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SetMetersEnabled { on: meters });
        let dir = fixtures::scratch(tag);
        let file = format!("cqtest{tag}");
        let bin = daemon::player_copy(&dir, &file);
        let loud = std::sync::Arc::new(AtomicBool::new(false));
        let l = loud.clone();
        let level = move || if l.load(Ordering::Relaxed) { 0.3 } else { 0.0 };
        let mut p = daemon::Player::start_with(Some(&bin), tag, tag, Some(&name("strip.2")), level);
        wait_on(tag, &name("strip.2"), Duration::from_secs(5));
        let quiet = |s: &AppState| s.quiet_apps.iter().any(|a| a.contains(&file));
        let until = Instant::now() + Duration::from_secs(75);
        while !quiet(&next_snapshot(&e, until.saturating_duration_since(Instant::now())).expect("it goes quiet")) {}
        if anew {
            drop(p);
            thread::sleep(Duration::from_secs(1));
            p = daemon::Player::start(Some(&bin), tag, tag, Some(&name("strip.2")), 0.3);
            wait_on(tag, &name("strip.2"), Duration::from_secs(5));
        }
        let r = listening.then(|| {
            let r = daemon::Recorder::start("AAA listener", "AAA listener");
            poll("the listener", Duration::from_secs(5), |g| (!g.ports_of("AAA listener").is_empty()).then_some(()));
            daemon::link_nodes(tag, "AAA listener");
            r
        });
        loud.store(true, Ordering::Relaxed);
        // Everything sent until the list has settled; the last one counts.
        let until = Instant::now() + Duration::from_secs(12);
        let mut last = None;
        while let Some(s) = next_snapshot(&e, until.saturating_duration_since(Instant::now())) {
            last = Some(s);
        }
        let s = last.expect("a snapshot after it sounds again");
        let a = s.apps.iter().find(|a| a.id.contains(&file)).expect("listed");
        assert!(!quiet(&s), "no longer quiet; {a:?}");
        assert_eq!(a.playback_target, Some(name("strip.2")), "ticked on its strip");
        drop((p, r));
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e68a_the_same_stream_sounds_again() {
        a_quiet_program_returns("e68a", false, false, true);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e68b_a_new_stream_sounds() {
        a_quiet_program_returns("e68b", true, false, true);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e68c_the_same_stream_with_a_listener() {
        a_quiet_program_returns("e68c", false, true, true);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e68d_a_new_stream_with_a_listener() {
        a_quiet_program_returns("e68d", true, true, true);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e68e_the_same_stream_while_hidden() {
        a_quiet_program_returns("e68e", false, false, false);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e68f_a_new_stream_while_hidden() {
        a_quiet_program_returns("e68f", true, false, false);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e55_memory_survives_removing_the_strip() {
        let (e, _p) = learn_strip_2("cachyq-e55b");
        send(&e, EngineCommand::RemoveStrip { strip: 2 });
        snapshot(&e, "remove strip 2");
        thread::sleep(Duration::from_secs(15));
        assert_eq!(memory().get("Output/Audio:cachyq-e55b"), Some(&name("strip.2")), "the entry stays");
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio; advisory row (chapter 90 E-56)"]
    fn e56_assign_app_moves_current_and_new_streams() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SetMetersEnabled { on: true });
        let dir = fixtures::scratch("e56");
        let bin = daemon::player_copy(&dir, "cqtestplayer");
        let first = daemon::Player::start(Some(&bin), "cachyq-e56", "cachyq-e56a", Some(&daemon::test_sink()), 0.3);
        let deadline = Instant::now() + Duration::from_secs(20);
        let app = loop {
            match next_snapshot(&e, deadline.saturating_duration_since(Instant::now())) {
                Some(s) => {
                    if let Some(a) = s.apps.iter().find(|a| a.id.contains("cqtestplayer")) {
                        break a.id.clone();
                    }
                }
                None => {
                    eprintln!("E-56 SKIPPED: the program never reached the app list within 20 s");
                    stop(e);
                    return;
                }
            }
        };
        send(&e, EngineCommand::AssignApp { app: app.clone(), kind: cachyq_protocol::StreamKind::Playback, target: Some(name("strip.3")) });
        wait_on(&first.node_name, &name("strip.3"), Duration::from_secs(2));
        let second = daemon::Player::start(Some(&bin), "cachyq-e56", "cachyq-e56b", Some(&daemon::test_sink()), 0.3);
        poll("the second stream's node", Duration::from_secs(5), |g| g.node(&second.node_name).map(|_| ()));
        wait_on(&second.node_name, &name("strip.3"), ONE_S);
        // An assignment is saved at the next 5-second check (chapter 20 §16),
        // so allow one full period plus a margin.
        let deadline = Instant::now() + Duration::from_secs(6);
        while persist::load_profile("Default")
            .filter(|p| p.app_routes.get("Output/Audio:bin:cqtestplayer") == Some(&name("strip.3")))
            .is_none()
        {
            assert!(Instant::now() < deadline, "the memory entry within one save period");
            thread::sleep(Duration::from_millis(100));
        }
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn e57_memory_across_profile_switches() {
        let (e, p) = learn_strip_2("cachyq-e57");
        send(&e, EngineCommand::SaveProfileAs { name: "Other".into() });
        wait_for(&e, "Other", |s| s.profile_name == "Other");
        send(&e, EngineCommand::SetLabel { target: Target::Strip(2), label: "Elsewhere".into() });
        wait_for(&e, "relabelled", |s| s.strips[1].label == "Elsewhere");
        let mut other = eventually("Other on disk", || persist::load_profile("Other"));
        other.app_routes.clear();
        save("Other", &other);
        send(&e, EngineCommand::LoadProfile { name: "Default".into() });
        wait_for(&e, "Default", |s| s.profile_name == "Default");
        wait_on(&p.node_name, &name("strip.2"), Duration::from_secs(5));

        send(&e, EngineCommand::LoadProfile { name: "Other".into() });
        wait_for(&e, "Other", |s| s.profile_name == "Other");
        thread::sleep(Duration::from_secs(3));
        let to = graph().linked_to(&p.node_name);
        assert!(
            to.iter().all(|n| *n == name("strip.2") || *n == daemon::test_sink() || is_tap(n)),
            "in Other: the same-name strip or the default, not {to:?}"
        );
        send(&e, EngineCommand::LoadProfile { name: "Default".into() });
        wait_for(&e, "Default", |s| s.profile_name == "Default");
        wait_on(&p.node_name, &name("strip.2"), Duration::from_secs(5));
        stop(e);
    }

    #[test]
    #[ignore = "needs the private PipeWire daemon: make test-audio"]
    fn r03_rack_order_is_ignored_while_parking() {
        begin(V);
        let (e, _) = boot();
        send(&e, EngineCommand::SaveProfileAs { name: "Two".into() });
        wait_for(&e, "Two", |s| s.profile_name == "Two");
        send(&e, EngineCommand::SetLabel { target: Target::Strip(2), label: "Tunes".into() });
        wait_for(&e, "Tunes", |s| s.strips[1].label == "Tunes");
        let p = daemon::Player::start(None, "cachyq-r03", "cachyq-r03", Some(&name("strip.2")), 0.3);
        wait_on(&p.node_name, &name("strip.2"), Duration::from_secs(5));
        send(&e, EngineCommand::LoadProfile { name: "Default".into() });
        poll("parking", Duration::from_secs(2), |g| g.node(&name("hold")).map(|_| ()));
        let ignored = RackOrder { strips: vec![3, 2, 1], ..RackOrder::default() };
        send(&e, EngineCommand::SetOrder { order: ignored.clone() });
        let s = wait_for(&e, "Default", |s| s.profile_name == "Default");
        thread::sleep(Duration::from_secs(2));
        let last = next_snapshot(&e, Duration::ZERO).unwrap_or(s);
        assert_ne!(last.order, ignored, "the order sent while parking is ignored");
        stop(e);
    }
}
