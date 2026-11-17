//! Group F, engine side: profiles, the configuration file, names, the legacy
//! app-route migration and the configuration directory (chapter 90 §3.7;
//! chapter 30 §5–§6). F-17 … F-26 belong to the shell crate.

mod fixtures;

use std::collections::BTreeMap;
use std::fs;

use cachyq_engine::app_routes::AppRoutes;
use cachyq_engine::persist::*;
use cachyq_protocol::*;
use fixtures::*;

fn full_profile() -> Profile {
    let a1 = BusId::a(1);
    let b1 = BusId::b(1);
    let mut mic = hardware_strip(1, "Mic", Some("alsa_input.usb-mic"));
    mic.gain_db = -13.5;
    mic.online = false; // hardware strips load offline
    mic.routes = routes(&[(b1, true), (a1, false)]);
    mic.gate.enabled = true;
    mic.gate.threshold_db = -33.0;
    mic.eq.bands.extend((0..4).map(|i| band(BandKind::Peak, 1000.0 + 100.0 * i as f64, 1.0, 1.0)));
    assert_eq!(mic.eq.bands.len(), 12);

    let mut mini = virtual_strip(2, "Mini");
    mini.mini = true;
    mini.routes = routes(&[(a1, true)]);
    mini.app_gains = BTreeMap::from([("brave".to_string(), -9.5)]);

    Profile {
        take_default_output: true,
        mini_mode: true,
        strips: vec![mic, mini],
        buses: vec![bus(a1, "Speakers", Some("alsa_output.pci")), bus(b1, "Stream Mic", None)],
        order: RackOrder {
            groups: vec![RackGroup::Buses, RackGroup::Virtual],
            strips: vec![2, 1],
            buses: vec![b1, a1],
            folded_strips: vec![2],
            folded_buses: vec![b1],
        },
        app_routes: AppRoutes::from([("Output/Audio:Some Game With Spaces".to_string(), node("strip.2"))]),
    }
}

/// The example of chapter 30 §5.4, with the placeholder filled in.
fn example_text() -> String {
    r#"take_default_output = false
mini_mode = false

[[strips]]
id = 1
kind = "virtual"
label = "System"
online = true
gainDb = 0.0
mute = false
solo = false
mini = false

[strips.routes]
A1 = true

[strips.gate]
enabled = false
thresholdDb = -40.0
attackMs = 20.0
releaseMs = 100.0
holdMs = 50.0

[strips.comp]
enabled = false
thresholdDb = -18.0
ratio = 4.0
attackMs = 20.0
releaseMs = 100.0
makeupDb = 0.0

[strips.eq]
enabled = false

[[strips.eq.bands]]
kind = "low_shelf"
freqHz = 100.0
gainDb = 0.0
q = 0.7

[strips.appGains]

[[buses]]
id = "A1"
label = "Speakers"
targetHwKey = "alsa_output.pci-speakers"
online = true
gainDb = 0.0
mute = false

[buses.limiter]
enabled = true
thresholdDb = -1.0
releaseMs = 20.0

[order]
groups = []
strips = []
buses = []
foldedStrips = []
foldedBuses = []

[app_routes]
"Output/Audio:bin:firefox" = "PREFIXstrip.1"
"#
    .replace("PREFIX", cachyq_protocol::product::NODE_PREFIX)
}

#[test]
fn f01_a_full_profile_round_trips() {
    let store = Store::at(scratch("f01"));
    let p = full_profile();
    store.save_profile("Full", &p).unwrap();
    assert_eq!(store.load_profile("Full").unwrap(), p);
    assert_eq!(profile_from_toml(&profile_to_toml(&p)).unwrap(), p);
}

#[test]
fn f02_file_layout() {
    let mut p = full_profile();
    p.strips.push(virtual_strip(3, "Chat")); // virtual, empty app gains
    p.order = RackOrder::default();
    let text = profile_to_toml(&p);
    let v: toml::Value = toml::from_str(&text).expect("valid TOML");
    let top = v.as_table().unwrap();
    for k in ["take_default_output", "mini_mode", "strips", "buses", "order", "app_routes"] {
        assert!(top.contains_key(k), "missing top-level {k} in\n{text}");
    }
    let chat = &v["strips"][2];
    assert!(chat.get("hwKey").is_none(), "a virtual strip has no hwKey line");
    assert!(chat.get("appGains").map(|t| t.as_table().unwrap().is_empty()).unwrap_or(false), "empty appGains table");
    for k in ["gainDb", "online", "routes", "gate", "comp", "eq", "mini"] {
        assert!(chat.get(k).is_some(), "strip key {k} in camel case");
    }
    assert!(v["strips"][0]["id"].is_integer(), "id is an integer");
    assert!(v["strips"][0]["gainDb"].is_float(), "gainDb is a float");
    assert!(v["strips"][0]["gate"]["thresholdDb"].is_float());
    assert!(v["buses"][0]["limiter"]["releaseMs"].is_float());
    let order = v["order"].as_table().unwrap();
    for k in ["groups", "strips", "buses", "foldedStrips", "foldedBuses"] {
        assert!(order.contains_key(k), "[order] lists {k} even when empty");
    }
    let last_table = text.lines().filter(|l| l.starts_with('[')).last().unwrap();
    assert_eq!(last_table.trim(), "[app_routes]", "[app_routes] is written last");

    profile_from_toml(&example_text()).expect("the chapter's example parses");
}

#[test]
fn f03_no_transient_identity_in_files() {
    let p = full_profile();
    let text = profile_to_toml(&p);
    for word in ["serial", "global", "object.id", "object.serial"] {
        assert!(!text.contains(word), "{word} in\n{text}");
    }
    assert!(text.contains("hwKey = \"alsa_input.usb-mic\""));
    assert!(text.contains("targetHwKey = \"alsa_output.pci\""));
}

fn remove_line(text: &str, section_marker: &str, key: &str) -> String {
    // Removes the first `key = …` line after the first line equal to
    // `section_marker` (or from the top when the marker is empty).
    let mut out = Vec::new();
    let mut armed = section_marker.is_empty();
    let mut done = false;
    for line in text.lines() {
        if !armed && line == section_marker {
            armed = true;
        }
        if armed && !done && line.split('=').next().map(str::trim) == Some(key) {
            done = true;
            continue;
        }
        out.push(line);
    }
    assert!(done, "no {key} after {section_marker:?}");
    out.join("\n") + "\n"
}

fn remove_table(text: &str, header: &str) -> String {
    // Removes the table that starts at the line `header`, up to the next
    // table header.
    let mut out = Vec::new();
    let mut skipping = false;
    let mut found = false;
    for line in text.lines() {
        if line.starts_with('[') {
            skipping = line == header;
            found |= skipping;
        }
        if !skipping {
            out.push(line);
        }
    }
    assert!(found, "no {header}");
    out.join("\n") + "\n"
}

#[test]
fn f04_required_keys_and_tolerated_edits() {
    let base = example_text();
    let unreadable = |t: String, what: &str| {
        assert!(matches!(profile_from_toml(&t), Err(LoadError::Unreadable(_))), "{what} must make the file unreadable");
    };
    for key in ["id", "kind", "label", "online", "gainDb", "mute", "solo"] {
        unreadable(remove_line(&base, "[[strips]]", key), &format!("strip without {key}"));
    }
    unreadable(remove_table(&base, "[strips.routes]"), "strip without routes");
    unreadable(remove_table(&base, "[strips.gate]"), "strip without gate");
    unreadable(remove_table(&base, "[strips.comp]"), "strip without comp");
    for key in ["id", "label", "online", "gainDb", "mute"] {
        unreadable(remove_line(&base, "[[buses]]", key), &format!("bus without {key}"));
    }
    unreadable(remove_table(&base, "[buses.limiter]"), "bus without limiter");
    unreadable(base.replacen("gainDb = 0.0", "gainDb = \"x\"", 1), "gainDb a string");
    unreadable(base.replacen("kind = \"virtual\"", "kind = \"aux\"", 1), "unknown strip kind");
    unreadable(base.replacen("A1 = true", "A9 = true", 1), "routes key A9");

    let loads = |t: String, what: &str| -> Profile {
        profile_from_toml(&t).unwrap_or_else(|e| panic!("{what} must load: {e:?}"))
    };
    loads(base.replacen("mini = false", "mini = false\ncolour = \"red\"", 1), "extra key");
    let p = loads(remove_line(&base, "[[strips]]", "mini"), "no mini");
    assert!(!p.strips[0].mini);
    let p = loads(remove_table(&remove_table(&base, "[strips.eq]"), "[[strips.eq.bands]]"), "no eq");
    assert_eq!(p.strips[0].eq, eq_off());
    let p = loads(remove_table(&base, "[strips.appGains]"), "no appGains");
    assert!(p.strips[0].app_gains.is_empty());
    let p = loads(remove_table(&base, "[order]"), "no order");
    assert_eq!(p.order, RackOrder::default());
    let p = loads(remove_table(&base, "[app_routes]"), "no app_routes");
    assert!(p.app_routes.is_empty());
    let p = loads(remove_line(&base, "", "take_default_output"), "no takeover flag");
    assert!(!p.take_default_output);
    let p = loads(remove_line(&base, "", "mini_mode"), "no Mini flag");
    assert!(!p.mini_mode);
    let with_hw = base.replacen("kind = \"virtual\"", "kind = \"hardware\"", 1);
    let p = loads(with_hw, "hardware strip without hwKey");
    assert_eq!(p.strips[0].hw_key, None);
}

fn with_bands(bands: Vec<EqBand>, enabled: bool) -> Profile {
    let mut p = full_profile();
    p.strips[0].eq = EqParams { enabled, bands };
    p
}

fn loaded_bands(bands: Vec<EqBand>, enabled: bool) -> EqParams {
    let text = profile_to_toml(&with_bands(bands, enabled));
    profile_from_toml(&text).unwrap().strips[0].eq.clone()
}

#[test]
fn f05_older_eq_shapes() {
    let d = default_bands();
    // Four bands, band 1 edited: the colour defaults are appended.
    let mut four = d[..4].to_vec();
    four[1] = band(BandKind::Peak, 900.0, -4.5, 2.0);
    let eq = loaded_bands(four.clone(), false);
    assert_eq!(eq.bands.len(), 8);
    assert_eq!(&eq.bands[..4], &four[..]);
    assert_eq!(&eq.bands[4..], &d[4..]);
    // Six bands: rows 6 and 7 appended.
    let six = d[..6].to_vec();
    assert_eq!(loaded_bands(six, false).bands, d);
    // Twenty bands: the first sixteen.
    let twenty: Vec<EqBand> = (0..20).map(|i| band(BandKind::Peak, 100.0 + i as f64, 0.0, 1.0)).collect();
    assert_eq!(loaded_bands(twenty.clone(), true).bands, twenty[..16].to_vec());
    // Eight current bands: unchanged.
    assert_eq!(loaded_bands(d.clone(), true).bands, d);
    // Two bands: repaired to eight, still on.
    let two = vec![band(BandKind::LowShelf, 120.0, 2.0, 0.7), band(BandKind::Peak, 500.0, -3.0, 1.5)];
    let eq = loaded_bands(two.clone(), true);
    assert!(eq.enabled);
    let mut expected = two;
    expected.push(band(BandKind::Peak, 2500.0, 0.0, 1.0));
    expected.push(band(BandKind::HighShelf, 8000.0, 0.0, 0.7));
    expected.extend_from_slice(&d[4..]);
    assert_eq!(eq.bands, expected);
    // Zero bands: the defaults, with the flag as stored.
    let eq = loaded_bands(vec![], true);
    assert_eq!(eq.bands, d);
    assert!(eq.enabled);
}

#[test]
fn f06_load_time_cleaning() {
    let (a1, b1) = (BusId::a(1), BusId::b(1));
    let mut solo = virtual_strip(1, "System");
    solo.solo = true;
    solo.online = false; // a virtual strip saved offline
    let mut hw = hardware_strip(2, "Mic", Some("alsa_input.x"));
    hw.online = true; // saved online
    let mut speakers = bus(a1, "Speakers", Some("alsa_output.x"));
    speakers.online = false;
    let p = Profile {
        take_default_output: false,
        mini_mode: false,
        strips: vec![solo, hw],
        buses: vec![speakers],
        order: RackOrder {
            groups: vec![],
            strips: vec![9, 2, 1, 2],
            buses: vec![b1, a1],
            folded_strips: vec![9, 2, 2],
            folded_buses: vec![b1, a1, a1],
        },
        app_routes: AppRoutes::new(),
    };
    // Written by hand (the save path prunes too), then loaded.
    let text = profile_to_toml(&Profile { order: RackOrder::default(), ..p.clone() })
        .replace(
            "[order]\ngroups = []\nstrips = []\nbuses = []\nfoldedStrips = []\nfoldedBuses = []",
            "[order]\ngroups = []\nstrips = [9, 2, 1, 2]\nbuses = [\"B1\", \"A1\"]\nfoldedStrips = [9, 2, 2]\nfoldedBuses = [\"B1\", \"A1\", \"A1\"]",
        );
    let loaded = profile_from_toml(&text).unwrap();
    assert!(!loaded.strips[0].solo, "solo cleared");
    assert!(loaded.strips[0].online, "virtual strips load online");
    assert!(!loaded.strips[1].online, "hardware strips load offline");
    assert!(loaded.buses[0].online, "buses load online");
    assert_eq!(loaded.order.strips, vec![2, 1]);
    assert_eq!(loaded.order.buses, vec![a1]);
    assert_eq!(loaded.order.folded_strips, vec![2]);
    assert_eq!(loaded.order.folded_buses, vec![a1]);
}

#[test]
fn f07_devices_survive_save_and_load() {
    let store = Store::at(scratch("f07"));
    let (a1, a2, b1) = (BusId::a(1), BusId::a(2), BusId::b(1));
    let mut gone = hardware_strip(3, "Old mic", Some("alsa_input.gone"));
    gone.online = false;
    let p = Profile {
        take_default_output: false,
        mini_mode: false,
        strips: vec![hardware_strip(1, "Mic", Some("alsa_input.usb-x")), virtual_strip(2, "System"), gone],
        buses: vec![
            bus(a1, "Speakers", Some("alsa_output.usb-y")),
            bus(a2, "Headphones", Some("alsa_output.pci-z")),
            bus(b1, "Stream Mic", None),
        ],
        order: RackOrder::default(),
        app_routes: AppRoutes::new(),
    };
    store.save_profile("Devices", &p).unwrap();
    let back = store.load_profile("Devices").unwrap();
    assert_eq!(back.strips[0].hw_key.as_deref(), Some("alsa_input.usb-x"));
    assert_eq!(back.buses[0].target_hw_key.as_deref(), Some("alsa_output.usb-y"));
    assert_eq!(back.buses[1].target_hw_key.as_deref(), Some("alsa_output.pci-z"));
    assert_eq!(back.buses[2].target_hw_key, None);
    assert_eq!(back.strips[2].hw_key.as_deref(), Some("alsa_input.gone"));
    assert!(!back.strips[2].online);
}

#[test]
fn f08_each_profile_keeps_its_own_memory() {
    let store = Store::at(scratch("f08"));
    let mut p = full_profile();
    p.app_routes = AppRoutes::from([
        ("Output/Audio:bin:brave".to_string(), node("strip.3")),
        ("Input/Audio:WEBRTC VoiceEngine".to_string(), node("bus.b1")),
    ]);
    let mut q = full_profile();
    q.app_routes = AppRoutes::from([("Output/Audio:Some Game".to_string(), node("strip.1"))]);
    store.save_profile("P", &p).unwrap();
    store.save_profile("Q", &q).unwrap();
    assert_eq!(store.load_profile("P").unwrap().app_routes, p.app_routes);
    assert_eq!(store.load_profile("Q").unwrap().app_routes, q.app_routes);
    let bare = remove_table(&example_text(), "[app_routes]");
    assert!(profile_from_toml(&bare).unwrap().app_routes.is_empty());
}

/// F-32: a profile saved while a program's binary carried the kernel's
/// " (deleted)" mark, or under a helper's binary, loads under the clean
/// program id (chapter 20 §12.1, chapter 30 §5.5).
#[test]
fn f32_stale_program_ids_load_clean() {
    let store = Store::at(scratch("f32"));
    let mut p = full_profile();
    p.app_routes = AppRoutes::from([
        ("Output/Audio:bin:brave (deleted)".to_string(), node("strip.3")),
        ("Input/Audio:bin:steamwebhelper".to_string(), node("bus.b2")),
        ("Input/Audio:bin:steam".to_string(), node("bus.b1")),
        ("Output/Audio:Brave".to_string(), node("strip.3")),
    ]);
    let mini = p.strips.iter_mut().find(|s| s.mini).unwrap();
    mini.app_gains = BTreeMap::from([("brave (deleted)".to_string(), -9.5), ("steamwebhelper".to_string(), -4.0)]);
    store.save_profile("Old", &p).unwrap();
    let back = store.load_profile("Old").unwrap();
    assert_eq!(
        back.app_routes,
        AppRoutes::from([
            ("Output/Audio:bin:brave".to_string(), node("strip.3")),
            ("Input/Audio:bin:steam".to_string(), node("bus.b1")),
            ("Output/Audio:Brave".to_string(), node("strip.3")),
        ]),
        "the entry already under the clean id wins"
    );
    let mini = back.strips.iter().find(|s| s.mini).unwrap();
    assert_eq!(mini.app_gains, BTreeMap::from([("brave".to_string(), -9.5), ("steam".to_string(), -4.0)]));
}

#[test]
fn f09_legacy_app_routes_migrate_once() {
    let dir = scratch("f09");
    let store = Store::at(&dir);
    let legacy = format!(
        "[apps]\n\"Output/Audio:bin:brave\" = \"{}\"\n\"Output/Audio:Some Game\" = \"{}\"\n",
        node("strip.3"),
        node("strip.2")
    );
    fs::write(dir.join("app-routes.toml"), legacy).unwrap();
    let mut r = full_profile();
    r.app_routes = AppRoutes::from([("Output/Audio:Some Game".to_string(), node("strip.4"))]);
    let mut t = full_profile();
    t.app_routes = AppRoutes::new();
    store.save_profile("R", &r).unwrap();
    store.save_profile("T", &t).unwrap();

    // R is the one being opened.
    let mut memory = r.app_routes.clone();
    let m = store.migrate_legacy_routes("R", &mut memory);
    assert!(m.found);
    assert_eq!(m.updated, vec!["T".to_string()]);
    assert_eq!(
        store.load_profile("T").unwrap().app_routes,
        AppRoutes::from([
            ("Output/Audio:bin:brave".to_string(), node("strip.3")),
            ("Output/Audio:Some Game".to_string(), node("strip.2")),
        ])
    );
    assert_eq!(
        memory,
        AppRoutes::from([
            ("Output/Audio:bin:brave".to_string(), node("strip.3")),
            ("Output/Audio:Some Game".to_string(), node("strip.4")),
        ]),
        "the opened profile's own entry wins"
    );
    r.app_routes = memory;
    store.save_profile("R", &r).unwrap();
    store.retire_legacy_routes().unwrap();
    assert!(!dir.join("app-routes.toml").exists());
    assert!(dir.join("app-routes.toml.migrated").exists());

    let mut again = r.app_routes.clone();
    let m2 = store.migrate_legacy_routes("R", &mut again);
    assert!(!m2.found && m2.updated.is_empty());
    assert_eq!(again, r.app_routes);

    // Without [apps], or not TOML at all: empty, and still retired.
    for (i, text) in ["# nothing here\n", "[apps\n= broken"].iter().enumerate() {
        let d = scratch(&format!("f09-empty-{i}"));
        let s = Store::at(&d);
        fs::write(d.join("app-routes.toml"), text).unwrap();
        let mut mem = AppRoutes::new();
        let m = s.migrate_legacy_routes("Default", &mut mem);
        assert!(m.found && mem.is_empty());
        s.retire_legacy_routes().unwrap();
        assert!(d.join("app-routes.toml.migrated").exists());
    }
}

#[test]
fn f10_config_file() {
    let dir = scratch("f10");
    let store = Store::at(&dir);
    assert_eq!(store.load_config().last_profile, "Default");
    fs::write(dir.join("config.toml"), "this is = = not toml").unwrap();
    assert_eq!(store.load_config().last_profile, "Default");
    fs::write(dir.join("config.toml"), "last_profile = \"Gaming\"\nother = 1\n").unwrap();
    assert_eq!(store.load_config().last_profile, "Gaming");
    store.save_profile("Studio", &full_profile()).unwrap();
    assert_eq!(store.load_config().last_profile, "Studio", "every profile save rewrites config.toml");
}

#[test]
fn f11_writes_are_atomic() {
    let dir = scratch("f11");
    let target = dir.join("Studio.toml");
    fs::write(&target, "old").unwrap();
    let mut seen = None;
    write_atomic_with(&target, b"new content", |tmp| {
        seen = Some((tmp.to_path_buf(), fs::read_to_string(tmp).unwrap(), fs::read_to_string(&target).unwrap()));
    })
    .unwrap();
    let (tmp, tmp_text, target_text) = seen.expect("callback ran");
    assert_eq!(tmp, dir.join("Studio.toml.tmp"));
    assert_eq!(tmp_text, "new content");
    assert_eq!(target_text, "old", "the target is untouched until the rename");
    assert_eq!(fs::read_to_string(&target).unwrap(), "new content");
    assert!(!tmp.exists());

    let store = Store::at(scratch("f11-store"));
    store.save_profile("Studio", &full_profile()).unwrap();
    fs::write(store.profiles_dir().join("Studio.toml.tmp"), "garbage [[[").unwrap();
    assert_eq!(store.list_profiles(), vec!["Studio".to_string()]);
    assert_eq!(store.load_profile("Studio").unwrap(), full_profile());
}

#[test]
fn f12_listing() {
    let store = Store::at(scratch("f12"));
    let pd = store.profiles_dir();
    fs::create_dir_all(&pd).unwrap();
    for f in ["Studio.toml", "alpha.toml", "Beta.toml", ".hidden.toml", "x.toml.tmp", "y.toml.broken", "notes.txt"] {
        fs::write(pd.join(f), "").unwrap();
    }
    assert_eq!(store.list_profiles(), vec!["alpha", "Beta", "Studio"]);
    assert!(Store::at(scratch("f12-none")).list_profiles().is_empty());
}

#[test]
fn f13_name_validity() {
    let valid = |n: &str| valid_profile_name(n);
    assert!(valid(&"a".repeat(64)));
    assert!(!valid(&"a".repeat(65)));
    assert!(valid(&"ü".repeat(32)));
    assert!(!valid(&"ü".repeat(33)));
    for bad in ["", " Studio", "Studio ", "   ", ".secret", "..", "x/y", "x\\y", "two\tparts", "end\0", "../up", "../config", ".hidden", "nul\0"] {
        assert!(!valid(bad), "{bad:?} is invalid");
    }
    for good in ["Studio", "Late show – guests", "mix 1.5", "Ünïcode", "Default", "Gaming", "v2.1"] {
        assert!(valid(good), "{good:?} is valid");
    }
}

#[test]
fn f14_uniqueness_ignoring_case() {
    let existing = vec!["Gaming".to_string(), "Podcast".to_string()];
    assert!(!name_taken("Studio", &existing));
    assert!(name_taken("podcast", &existing));
    assert!(name_taken("Gaming", &existing));
    assert!(name_taken("GAMING", &existing));
    assert!(name_taken("PODCAST", &existing));
    assert!(name_taken("ÜNÏCODE", &["Ünïcode".to_string()]));
    assert!(!name_taken("STRASSE", &["Straße".to_string()]), "lower-casing, not case folding");
}

#[test]
fn f15_default_names() {
    let names = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(next_default_name(&names(&[])), "Default");
    assert_eq!(next_default_name(&names(&["Gaming", "Podcast"])), "Default");
    assert_eq!(next_default_name(&names(&["Default"])), "Default 2");
    assert_eq!(next_default_name(&names(&["Default", "Default 2"])), "Default 3");
    assert_eq!(next_default_name(&names(&["Default", "Default 2", "Default 4"])), "Default 3");
    assert_eq!(next_default_name(&names(&["DEFAULT"])), "Default 2");
    assert_eq!(next_default_name(&names(&["Default", "Default 3"])), "Default 2");
    assert!(valid_profile_name(&next_default_name(&names(&["Default"]))));
}

#[test]
fn f16_renaming_at_file_level() {
    let store = Store::at(scratch("f16"));
    let mut studio = full_profile();
    studio.strips[0].gain_db = -9.5;
    studio.app_routes = AppRoutes::from([("Output/Audio:Brave".to_string(), node("strip.1"))]);
    store.save_profile("Studio", &studio).unwrap();
    store.save_profile("Live", &full_profile()).unwrap();

    for clash in ["Studio", "studio", "STUDIO"] {
        assert_eq!(store.rename_profile("Live", clash), Err(RenameError::AlreadyExists), "{clash}");
    }
    for bad in ["", "  ", " lead", "trail ", ".hidden", "a/b", "..", "x\\y", "tab\there"] {
        assert_eq!(store.rename_profile("Live", bad), Err(RenameError::Invalid), "{bad:?}");
    }
    assert_eq!(store.rename_profile("../Live", "Other"), Err(RenameError::Invalid));
    assert_eq!(store.rename_profile("Nope", "Other"), Err(RenameError::NotFound));
    assert_eq!(store.list_profiles(), vec!["Live", "Studio"], "nothing moved");
    assert_eq!(store.rename_profile("Live", "Live"), Ok("Live".to_string()));

    let only_case = Store::at(scratch("f16-case"));
    only_case.save_profile("live", &full_profile()).unwrap();
    assert_eq!(only_case.rename_profile("live", "Live"), Ok("Live".to_string()), "a case-only rename");
    assert_eq!(only_case.list_profiles(), vec!["Live"]);

    assert_eq!(store.rename_profile("Studio", "New name"), Ok("New name".to_string()));
    let moved = store.load_profile("New name").unwrap();
    assert_eq!(moved.strips[0].gain_db, -9.5);
    assert_eq!(moved.app_routes, studio.app_routes);
    assert_eq!(store.load_profile("Studio"), Err(LoadError::Missing));
    assert_eq!(store.list_profiles(), vec!["Live", "New name"]);
}

#[test]
fn f24_configuration_directory() {
    let app = cachyq_protocol::product::APP;
    assert_eq!(config_dir_from(Some("/x"), Some("/h")).unwrap(), std::path::PathBuf::from(format!("/x/{app}")));
    assert_eq!(config_dir_from(None, Some("/h")).unwrap(), std::path::PathBuf::from(format!("/h/.config/{app}")));
    assert_eq!(config_dir_from(None, None), Err(NoConfigDir));
}
