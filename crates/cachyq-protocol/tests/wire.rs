//! Group W: the wire format between engine, shell and interface
//! (chapter 90 §3.1; chapter 30 §1–§3, §5.6). W-08's interface half is in
//! `src/lib/utils/fader.test.ts`; W-10 is in the engine's parameter tests.

use std::collections::BTreeMap;

use cachyq_protocol::*;
use serde_json::{json, Value};

fn to_json<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("serialises")
}

fn from_json<T: serde::de::DeserializeOwned>(v: Value) -> T {
    serde_json::from_value(v).expect("deserialises")
}

/// Every object key anywhere in `v`.
fn all_keys(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                out.push(k.clone());
                all_keys(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| all_keys(x, out)),
        _ => {}
    }
}

fn keys_of(v: &Value) -> Vec<&str> {
    let mut k: Vec<&str> = v.as_object().expect("an object").keys().map(String::as_str).collect();
    k.sort_unstable();
    k
}

fn sorted(mut k: Vec<&'static str>) -> Vec<&'static str> {
    k.sort_unstable();
    k
}

fn band(kind: BandKind, freq_hz: f64, gain_db: f64, q: f64) -> EqBand {
    EqBand { kind, freq_hz, gain_db, q }
}

fn gate() -> GateParams {
    GateParams { enabled: false, threshold_db: -40.0, attack_ms: 20.0, release_ms: 100.0, hold_ms: 50.0 }
}
fn comp() -> CompParams {
    CompParams { enabled: false, threshold_db: -18.0, ratio: 4.0, attack_ms: 20.0, release_ms: 100.0, makeup_db: 0.0 }
}
fn limiter() -> LimiterParams {
    LimiterParams { enabled: true, threshold_db: -1.0, release_ms: 20.0 }
}
fn eq() -> EqParams {
    EqParams { enabled: false, bands: vec![band(BandKind::LowShelf, 100.0, 0.0, 0.7), band(BandKind::Peak, 400.0, 0.0, 1.0)] }
}

fn sample_state() -> AppState {
    let a1 = BusId::a(1);
    AppState {
        strips: vec![StripState {
            id: 1,
            kind: StripKind::Hardware,
            label: "Mic".into(),
            hw_key: Some("alsa_input.usb".into()),
            online: true,
            gain_db: -3.0,
            mute: false,
            solo: false,
            routes: BTreeMap::from([(a1, true)]),
            gate: gate(),
            comp: comp(),
            eq: eq(),
            mini: false,
            app_gains: BTreeMap::from([("firefox".to_string(), -6.0)]),
        }],
        buses: vec![BusState {
            id: a1,
            label: "Speakers".into(),
            target_hw_key: Some("alsa_output.pci".into()),
            waits_for_default: false,
            online: true,
            gain_db: 0.0,
            mute: false,
            limiter: limiter(),
        }],
        devices: vec![Device {
            node_name: "alsa_input.usb".into(),
            description: "USB Mic".into(),
            media_class: "Audio/Source".into(),
            serial: 42,
            channels: 2,
        }],
        streams: vec![ProgramStream {
            id: 57,
            kind: StreamKind::Record,
            app: "OBS".into(),
            title: "".into(),
            target: None,
        }],
        apps: vec![AvailableApp {
            id: "obs".into(),
            label: "OBS".into(),
            playing: false,
            recording: true,
            playback_target: None,
            record_target: Some("cachyq.bus.b1".into()),
        }],
        quiet_apps: vec!["bin:discord".into()],
        profile_name: "Default".into(),
        profiles: vec!["Default".into()],
        take_default_output: true,
        mini_mode: true,
        order: RackOrder {
            groups: vec![RackGroup::Buses],
            strips: vec![1],
            buses: vec![a1],
            folded_strips: vec![1],
            folded_buses: vec![a1],
        },
    }
}

#[test]
fn w01_state_serialises_with_camel_case_keys() {
    let v = to_json(&sample_state());
    assert_eq!(
        keys_of(&v),
        sorted(vec![
            "strips", "buses", "devices", "streams", "apps", "quietApps", "profileName", "profiles", "takeDefaultOutput",
            "miniMode", "order"
        ])
    );
    assert_eq!(
        keys_of(&v["strips"][0]),
        sorted(vec![
            "id", "kind", "label", "hwKey", "online", "gainDb", "mute", "solo", "routes", "gate", "comp", "eq",
            "mini", "appGains"
        ])
    );
    let bus = v["buses"][0].as_object().unwrap();
    assert!(bus.contains_key("targetHwKey") && bus.contains_key("limiter"), "bus keys: {bus:?}");
    assert_eq!(keys_of(&v["devices"][0]), sorted(vec!["nodeName", "description", "mediaClass", "serial", "channels"]));
    assert_eq!(keys_of(&v["streams"][0]), sorted(vec!["id", "kind", "app", "title", "target"]));
    assert_eq!(v["streams"][0]["kind"], json!("record"));
    let app = v["apps"][0].as_object().unwrap();
    assert!(app.contains_key("playbackTarget") && app.contains_key("recordTarget"), "app keys: {app:?}");
    assert_eq!(keys_of(&v["order"]), sorted(vec!["groups", "strips", "buses", "foldedStrips", "foldedBuses"]));

    let mut keys = Vec::new();
    all_keys(&v, &mut keys);
    // Map keys (bus ids, app ids) are data, not field names.
    let snake: Vec<&String> = keys.iter().filter(|k| k.contains('_')).collect();
    assert!(snake.is_empty(), "snake-case keys on the wire: {snake:?}");
}

#[test]
fn w02_enumerations_are_lower_snake_case_strings() {
    assert_eq!(to_json(&StripKind::Virtual), json!("virtual"));
    assert_eq!(to_json(&StripKind::Hardware), json!("hardware"));
    assert_eq!(to_json(&BandKind::LowShelf), json!("low_shelf"));
    assert_eq!(to_json(&BandKind::Peak), json!("peak"));
    assert_eq!(to_json(&BandKind::HighShelf), json!("high_shelf"));
    assert_eq!(to_json(&RackGroup::Hardware), json!("hardware"));
    assert_eq!(to_json(&RackGroup::Virtual), json!("virtual"));
    assert_eq!(to_json(&RackGroup::Buses), json!("buses"));
    assert_eq!(to_json(&StreamKind::Playback), json!("playback"));
    assert_eq!(to_json(&StreamKind::Record), json!("record"));
}

#[test]
fn w03_targets_are_keyed_objects() {
    assert_eq!(to_json(&Target::Strip(3)), json!({"strip": 3}));
    assert_eq!(to_json(&Target::Bus(BusId::a(1))), json!({"bus": "A1"}));
    assert_eq!(from_json::<Target>(json!({"strip": 3})), Target::Strip(3));
    assert_eq!(from_json::<Target>(json!({"bus": "A1"})), Target::Bus(BusId::a(1)));
    assert_eq!(from_json::<Target>(json!({"strip": 7})), Target::Strip(7));
    assert_eq!(from_json::<Target>(json!({"bus": "B2"})), Target::Bus(BusId::b(2)));
}

#[test]
fn w04_bus_ids_parse_print_and_sort() {
    assert_eq!(to_json(&BusId::a(3)), json!("A3"));
    assert_eq!(from_json::<BusId>(json!("A3")), BusId::a(3));
    assert_eq!(from_json::<BusId>(json!("B3")), BusId::b(3));
    assert_eq!("B3".parse::<BusId>(), Ok(BusId::b(3)));
    assert_eq!(BusId::a(3).to_string(), "A3");
    for bad in ["C1", "A0", "A9", "A99", "", "A", "a1", "B 1"] {
        assert!(bad.parse::<BusId>().is_err(), "{bad:?} must be rejected");
        assert!(serde_json::from_value::<BusId>(json!(bad)).is_err(), "{bad:?} must not decode");
    }
    let routes: BTreeMap<BusId, bool> = from_json(json!({"A1": true, "B3": false}));
    assert_eq!(routes, BTreeMap::from([(BusId::a(1), true), (BusId::b(3), false)]));

    let mut ids = vec![BusId::b(3), BusId::b(1), BusId::a(3), BusId::a(2), BusId::a(1), BusId::b(2)];
    ids.sort();
    let names: Vec<String> = ids.iter().map(|b| b.to_string()).collect();
    assert_eq!(names, ["A1", "A2", "A3", "B1", "B2", "B3"]);
}

#[test]
fn w05_absent_optional_fields_decode_as_empty() {
    let empty: RackOrder = from_json(json!({}));
    assert_eq!(empty, RackOrder::default());
    let partial: RackOrder = from_json(json!({"groups": ["buses"], "strips": [2], "buses": ["A1"]}));
    assert_eq!(partial.groups, vec![RackGroup::Buses]);
    assert_eq!(partial.strips, vec![2]);
    assert_eq!(partial.buses, vec![BusId::a(1)]);
    assert!(partial.folded_strips.is_empty() && partial.folded_buses.is_empty());

    let state: AppState = from_json(json!({
        "strips": [], "buses": [], "devices": [], "profileName": "Default", "takeDefaultOutput": false
    }));
    assert!(state.streams.is_empty() && state.apps.is_empty() && state.quiet_apps.is_empty() && state.profiles.is_empty());
    assert!(!state.mini_mode);
    assert_eq!(state.order, RackOrder::default());
}

#[test]
fn w06_meter_frames_round_trip() {
    let frame = MeterFrame {
        seq: 9,
        strips: vec![[-6.0, -6.5, -9.0, -9.2]],
        buses: vec![[0.0, 0.0, 0.0, 0.0]],
        apps: vec![AppMeter { strip: 5, app: "brave".into(), levels: [-12.0; 4] }],
    };
    let v = to_json(&frame);
    assert_eq!(v["apps"][0], json!({"strip": 5, "app": "brave", "levels": [-12.0, -12.0, -12.0, -12.0]}));
    assert_eq!(from_json::<MeterFrame>(v), frame);
    let without: MeterFrame = from_json(json!({"seq": 9, "strips": [[-6.0, -6.5, -9.0, -9.2]], "buses": [[0, 0, 0, 0]]}));
    assert!(without.apps.is_empty());
    assert_eq!(without.seq, 9);
}

fn every_command() -> Vec<EngineCommand> {
    use EngineCommand::*;
    let a1 = BusId::a(1);
    let b2 = BusId::b(2);
    vec![
        SetGain { target: Target::Strip(1), db: -3.5 },
        SetGain { target: Target::Bus(a1), db: 2.0 },
        SetMute { target: Target::Bus(b2), on: true },
        SetSolo { strip: 2, on: true },
        SetRoute { strip: 2, bus: b2, on: false },
        SetGate { strip: 1, gate: gate() },
        SetComp { strip: 1, comp: comp() },
        SetEq { strip: 1, eq: eq() },
        SetLimiter { bus: a1, limiter: limiter() },
        SetStripDevice { strip: 3, device: Some("alsa_input.usb".into()) },
        SetStripDevice { strip: 3, device: None },
        SetBusTarget { bus: a1, device: Some("alsa_output.hdmi".into()) },
        SetBusTarget { bus: a1, device: None },
        SetDefaultOutput { on: true },
        SetMetersEnabled { on: false },
        SetLabel { target: Target::Strip(1), label: "Vox".into() },
        AddStrip { kind: StripKind::Virtual, mini: true },
        AddStrip { kind: StripKind::Hardware, mini: false },
        RemoveStrip { strip: 4 },
        AddBusPair,
        AddBus { bus: BusId::b(3) },
        RemoveBusPair { n: 2 },
        RemoveBus { bus: b2 },
        SetAppGain { strip: 4, app: "firefox".into(), db: -6.0 },
        ResetStrip { strip: 1 },
        SetOrder {
            order: RackOrder {
                groups: vec![RackGroup::Buses, RackGroup::Hardware, RackGroup::Virtual],
                strips: vec![3, 1],
                buses: vec![b2, a1],
                folded_strips: vec![3],
                folded_buses: vec![a1],
            },
        },
        MoveStream { stream: 57, target: "cachyq.strip.1".into() },
        ReleaseStream { stream: 57 },
        AssignApp { app: "firefox".into(), kind: StreamKind::Playback, target: Some("cachyq.strip.1".into()) },
        AssignApp { app: "obs".into(), kind: StreamKind::Record, target: None },
        LoadProfile { name: "Gaming".into() },
        SaveProfileAs { name: "Podcast".into() },
        NewProfile { name: "".into(), mini: true },
        DeleteProfile { name: "Old".into() },
        RenameProfile { from: "Old".into(), to: "New".into() },
        SetMiniMode { on: true },
        RestartEngine,
        ResetMixer,
        Shutdown,
    ]
}

#[test]
fn w07_every_command_round_trips() {
    for cmd in every_command() {
        let v = to_json(&cmd);
        let back: EngineCommand = from_json(v.clone());
        assert_eq!(back, cmd, "round trip of {v}");
        // One naming scheme (chapter 30 §1): camel-case fields, bare bus ids.
        let mut keys = Vec::new();
        all_keys(&v, &mut keys);
        assert!(keys.iter().all(|k| !k.contains('_')), "snake-case key in {v}");
        let text = v.to_string();
        assert!(!text.contains("\"letter\""), "a bus id is the bare string \"A1\": {text}");
    }
}

#[test]
fn w08_a_silent_gain_is_finite_and_decodes() {
    // The interface sends a finite value at or below −71 dB for −∞
    // (chapter 30 §1). The shell's set-gain arguments are a target and a
    // number; −∞ in JSON is null, which a number field refuses.
    #[derive(serde::Deserialize, Debug)]
    struct SetGainArgs {
        target: Target,
        db: f64,
    }
    let args: SetGainArgs = from_json(json!({"target": {"strip": 1}, "db": -72.0}));
    assert_eq!(args.target, Target::Strip(1));
    assert!(args.db.is_finite() && args.db <= -71.0);
    assert!(serde_json::from_value::<SetGainArgs>(json!({"target": {"strip": 1}, "db": null})).is_err());
}

#[test]
fn w09_default_records() {
    let g = GateParams::default();
    assert_eq!(g, GateParams { enabled: false, threshold_db: -40.0, attack_ms: 20.0, release_ms: 100.0, hold_ms: 50.0 });
    let c = CompParams::default();
    assert_eq!(
        c,
        CompParams { enabled: false, threshold_db: -18.0, ratio: 4.0, attack_ms: 20.0, release_ms: 100.0, makeup_db: 0.0 }
    );
    let l = LimiterParams::default();
    assert_eq!(l, LimiterParams { enabled: true, threshold_db: -1.0, release_ms: 20.0 });

    let e = EqParams::default();
    assert!(!e.enabled);
    let expected = vec![
        band(BandKind::LowShelf, 100.0, 0.0, 0.7),
        band(BandKind::Peak, 400.0, 0.0, 1.0),
        band(BandKind::Peak, 2500.0, 0.0, 1.0),
        band(BandKind::HighShelf, 8000.0, 0.0, 0.7),
        band(BandKind::LowShelf, 300.0, 0.0, 0.7),
        band(BandKind::Peak, 400.0, 0.0, 0.8),
        band(BandKind::Peak, 3000.0, 0.0, 0.8),
        band(BandKind::HighShelf, 3500.0, 0.0, 0.7),
    ];
    assert_eq!(e.bands, expected);
    assert_eq!(default_eq_bands(), expected);
    assert!(e.bands[0].freq_hz < e.bands[1].freq_hz);
    assert!(e.bands[1].freq_hz < e.bands[2].freq_hz);
    assert!(e.bands[2].freq_hz < e.bands[3].freq_hz);
}

#[test]
fn w11_ui_preferences_on_the_wire() {
    let prefs = UiPrefs {
        theme: Theme { knob_pointer: Some("#FFFFFF".into()), ..Theme::default() },
        eq_presets: vec![EqPreset { name: "Podcast".into(), bands: vec![band(BandKind::LowShelf, 100.0, 0.0, 0.7)] }],
        ..UiPrefs::default()
    };
    let v = to_json(&prefs);
    assert_eq!(keys_of(&v), sorted(vec!["theme", "eqPresets", "easyRoute"]));
    assert_eq!(keys_of(&v["easyRoute"]), sorted(vec!["on", "strips"]));
    assert_eq!(
        keys_of(&v["theme"]),
        sorted(vec![
            "knobColor", "knobPointer", "ledColors", "buttonA", "buttonB", "buttonMute", "buttonSolo", "buttonDyn",
            "buttonEq", "buttonColor", "meterBottom", "meterTop", "mainColor", "mainDim", "columns"
        ])
    );
    // Thirteen keys, and every column look has all ten of its fields (chapter 90 W-11).
    assert_eq!(keys_of(&v["theme"]).len(), 15);
    let mut with_column = prefs.clone();
    with_column.theme.columns.insert("in:Mic".into(), Look { button_dyn: Some("#00FF00".into()), ..Look::default() });
    let v2 = to_json(&with_column);
    assert_eq!(
        keys_of(&v2["theme"]["columns"]["in:Mic"]),
        sorted(vec![
            "knobColor", "knobPointer", "ledColors", "buttonA", "buttonB", "buttonMute", "buttonSolo", "buttonDyn",
            "buttonEq", "buttonColor"
        ])
    );
    assert_eq!(v2["theme"]["columns"]["in:Mic"]["buttonEq"], Value::Null);
    assert_eq!(v["theme"]["knobColor"], Value::Null);
    assert_eq!(v["theme"]["knobPointer"], json!("#FFFFFF"));
    assert!(v["eqPresets"][0]["bands"][0].get("freqHz").is_some(), "preset bands use freqHz: {v}");

    let stock: UiPrefs = from_json(json!({}));
    assert_eq!(stock, UiPrefs::default());
}
