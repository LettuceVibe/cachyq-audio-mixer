//! Group N: node names, module arguments, the keep rule, the placeholder sink
//! and the device list (chapter 90 §3.2; chapter 20 §2–§4, §6, §11).
//! N-11 loads a module, so it is a tier-A test (`tests/audio.rs`).

mod fixtures;

use cachyq_engine::devices::{hardware_devices, NodeInfo};
use cachyq_engine::keep::{kept_modules, Kept};
use cachyq_engine::modargs::{bus_args, bus_capture_args, hold_sink_props, strip_args};
use cachyq_engine::names::*;
use cachyq_protocol::product::{APP_NAME, DEVICE_PREFIX};
use cachyq_protocol::*;
use fixtures::*;
use serde_json::Value;

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_else(|| panic!("not a scalar: {v}"))
}

#[test]
fn n01_node_names() {
    let v3 = strip_nodes(3, StripKind::Virtual);
    assert_eq!(v3.base, node("strip.3"));
    assert_eq!(v3.control, node("strip.3"));
    assert_eq!(v3.output, node("strip.3.out"));
    let h1 = strip_nodes(1, StripKind::Hardware);
    assert_eq!(h1.control, node("strip.1.cap"));
    assert_eq!(h1.output, node("strip.1.out"));
    let a1 = bus_nodes(BusId::a(1));
    assert_eq!(a1.base, node("bus.a1"));
    assert_eq!(a1.input, node("bus.a1.in"));
    assert_eq!(a1.meter_point, node("bus.a1.out"));
    let b2 = bus_nodes(BusId::b(2));
    assert_eq!(b2.input, node("bus.b2.in"));
    assert_eq!(b2.meter_point, node("bus.b2"));
    let (s1, s2) = (strip_nodes(1, StripKind::Virtual), strip_nodes(2, StripKind::Virtual));
    for a in [&s1.base, &s1.control, &s1.output] {
        for b in [&s2.base, &s2.control, &s2.output] {
            assert_ne!(a, b);
        }
    }
}

#[test]
fn n02_a_bus_meter_point_follows_the_letter() {
    // Names never depend on the target; an A bus without a device has the same.
    assert_eq!(bus_nodes(BusId::a(1)).meter_point, node("bus.a1.out"));
}

#[test]
fn n03_tap_names() {
    assert_eq!(strip_tap(3), node("meter.s3"));
    assert_eq!(bus_tap(BusId::a(1)), node("meter.ba1"));
    assert_eq!(bus_tap(BusId::b(2)), node("meter.bb2"));
    assert_eq!(app_tap(57), node("meter.app57"));
}

fn five_shapes() -> Vec<(&'static str, Value)> {
    vec![
        ("virtual strip", spa_json(&strip_args(&virtual_strip(3, "Music")))),
        ("hardware strip", spa_json(&strip_args(&hardware_strip(2, "Mic", Some("alsa_input.usb"))))),
        ("A bus with device", spa_json(&bus_args(&bus(BusId::a(1), "Speakers", Some("alsa_output.hdmi"))))),
        ("A bus without device", spa_json(&bus_args(&bus(BusId::a(1), "Speakers", None)))),
        ("B bus", spa_json(&bus_args(&bus(BusId::b(1), "Stream Mic", None)))),
    ]
}

fn label_of(shape: &str) -> &'static str {
    match shape {
        "virtual strip" => "Music",
        "hardware strip" => "Mic",
        "B bus" => "Stream Mic",
        _ => "Speakers",
    }
}

#[test]
fn n04_every_shape_has_both_blocks() {
    for (shape, args) in five_shapes() {
        for side in ["capture.props", "playback.props"] {
            let block = args.get(side).unwrap_or_else(|| panic!("{shape}: no {side}"));
            assert_eq!(s(&block["state.restore-props"]), "false", "{shape} {side}");
            assert_eq!(s(&block["node.virtual"]), "true", "{shape} {side}");
        }
        assert_eq!(s(&args["node.description"]), label_of(shape), "{shape}");
        assert_eq!(s(&args["media.name"]), label_of(shape), "{shape}");
    }
}

#[test]
fn n05_virtual_strip_arguments() {
    let a = spa_json(&strip_args(&virtual_strip(3, "Music")));
    let cap = &a["capture.props"];
    assert_eq!(s(&cap["node.name"]), node("strip.3"));
    assert_eq!(s(&cap["media.class"]), "Audio/Sink");
    assert_eq!(s(&cap["node.description"]), format!("{DEVICE_PREFIX}Music"));
    assert_eq!(positions(&cap["audio.position"]), ["FL", "FR"]);
    let play = &a["playback.props"];
    assert_eq!(s(&play["node.name"]), node("strip.3.out"));
    assert_eq!(s(&play["media.class"]), "Stream/Output/Audio");
    assert_eq!(s(&play["node.autoconnect"]), "false");
    assert_eq!(s(&play["node.dont-reconnect"]), "true");
}

#[test]
fn n06_hardware_strip_arguments() {
    let text = strip_args(&hardware_strip(2, "Mic", Some("alsa_input.usb-device-x")));
    assert!(!text.contains("alsa_input.usb-device-x"), "the device is a route, not an argument");
    let a = spa_json(&text);
    let cap = &a["capture.props"];
    assert_eq!(s(&cap["node.name"]), node("strip.2.cap"));
    assert_eq!(s(&cap["media.class"]), "Stream/Input/Audio");
    assert_eq!(s(&cap["node.autoconnect"]), "false");
    assert!(cap.get("target.object").is_none());
    assert_eq!(s(&cap["stream.capture.sink"]), "false");
    assert_eq!(s(&cap["node.dont-reconnect"]), "true");
    assert_eq!(s(&cap["node.description"]), "Mic (capture)");
    let play = &a["playback.props"];
    assert_eq!(s(&play["node.name"]), node("strip.2.out"));
    assert_eq!(s(&play["node.autoconnect"]), "false");
}

#[test]
fn n07_a_bus_with_a_device() {
    let a = spa_json(&bus_args(&bus(BusId::a(1), "Speakers", Some("alsa_output.hdmi"))));
    let cap = &a["capture.props"];
    assert_eq!(s(&cap["node.name"]), node("bus.a1.in"));
    assert_eq!(s(&cap["media.class"]), "Stream/Input/Audio");
    assert_eq!(s(&cap["node.autoconnect"]), "false");
    let play = &a["playback.props"];
    assert_eq!(s(&play["node.name"]), node("bus.a1.out"));
    assert_eq!(s(&play["media.class"]), "Stream/Output/Audio");
    assert_eq!(s(&play["target.object"]), "alsa_output.hdmi");
    assert_eq!(s(&play["node.dont-reconnect"]), "true");
    assert!(play.get("node.autoconnect").is_none(), "autoconnect is left to its default");
}

#[test]
fn n08_a_bus_without_a_device() {
    let a = spa_json(&bus_args(&bus(BusId::a(1), "Speakers", None)));
    let play = &a["playback.props"];
    assert_eq!(s(&play["node.name"]), node("bus.a1.out"));
    assert_eq!(s(&play["media.class"]), "Stream/Output/Audio");
    assert!(play.get("target.object").is_none());
    assert_eq!(s(&play["node.autoconnect"]), "false");
}

#[test]
fn n09_b_bus_arguments() {
    let a = spa_json(&bus_args(&bus(BusId::b(1), "Stream Mic", None)));
    let play = &a["playback.props"];
    assert_eq!(s(&play["node.name"]), node("bus.b1"));
    assert_eq!(s(&play["media.class"]), "Audio/Source");
    assert_eq!(s(&play["node.description"]), format!("{DEVICE_PREFIX}Stream Mic"));
    assert_eq!(positions(&play["audio.position"]), ["FL", "FR"]);
    assert!(play.get("target.object").is_none());
}

const LV2: &str = "http://lsp-plug.in/plugins/lv2/";

fn graph(args: &Value) -> &Value {
    args.get("filter.graph").unwrap_or_else(|| panic!("no filter.graph in {args}"))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|x| s(x).to_string()).collect()
}

#[test]
fn n10_plugin_graphs() {
    let a = spa_json(&strip_args(&virtual_strip(3, "Music")));
    let g = graph(&a);
    let nodes = g["nodes"].as_array().unwrap();
    let names: Vec<&str> = nodes.iter().map(|n| s(&n["name"])).collect();
    assert_eq!(names, ["gate", "comp", "eq"]);
    let plugins: Vec<&str> = nodes.iter().map(|n| s(&n["plugin"])).collect();
    assert_eq!(
        plugins,
        [format!("{LV2}gate_stereo"), format!("{LV2}compressor_stereo"), format!("{LV2}para_equalizer_x16_stereo")]
    );
    for n in nodes {
        assert_eq!(s(&n["type"]), "lv2");
    }
    assert_eq!(strings(&g["inputs"]), ["gate:in_l", "gate:in_r"]);
    assert_eq!(strings(&g["outputs"]), ["eq:out_l", "eq:out_r"]);
    let mut links: Vec<(String, String)> =
        g["links"].as_array().unwrap().iter().map(|l| (s(&l["output"]).to_string(), s(&l["input"]).to_string())).collect();
    links.sort();
    let mut want = vec![
        ("gate:out_l".to_string(), "comp:in_l".to_string()),
        ("gate:out_r".to_string(), "comp:in_r".to_string()),
        ("comp:out_l".to_string(), "eq:in_l".to_string()),
        ("comp:out_r".to_string(), "eq:in_r".to_string()),
    ];
    want.sort();
    assert_eq!(links, want);

    for b in [bus(BusId::a(1), "Speakers", Some("alsa_output.x")), bus(BusId::b(1), "Stream Mic", None)] {
        let a = spa_json(&bus_args(&b));
        let g = graph(&a);
        let nodes = g["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(s(&nodes[0]["name"]), "lim");
        assert_eq!(s(&nodes[0]["plugin"]), format!("{LV2}limiter_stereo"));
        assert_eq!(strings(&g["inputs"]), ["lim:in_l", "lim:in_r"]);
    }
}

#[test]
fn n12_the_keep_rule() {
    let (a1, b1) = (BusId::a(1), BusId::b(1));
    let old_strips = vec![virtual_strip(1, "System"), hardware_strip(2, "Mic", Some("alsa_input.x"))];
    let old_buses = vec![bus(a1, "Speakers", Some("alsa_output.p")), bus(b1, "Stream Mic", None)];
    let new_strips = vec![virtual_strip(1, "System"), hardware_strip(2, "Mic", Some("alsa_input.y"))];
    let new_buses = vec![bus(a1, "Speakers", Some("alsa_output.q")), bus(b1, "Voice", None)];
    assert_eq!(
        kept_modules(&old_strips, &old_buses, &new_strips, &new_buses, false),
        Kept { strips: vec![1, 2], buses: vec![] }
    );
    let quiet = vec![bus(a1, "Speakers", None)];
    assert_eq!(kept_modules(&[], &quiet, &[], &quiet, false), Kept { strips: vec![], buses: vec![a1] });
    let changed_kind = vec![hardware_strip(1, "System", None)];
    assert_eq!(kept_modules(&old_strips[..1], &[], &changed_kind, &[], false), Kept::default());
    assert_eq!(kept_modules(&old_strips, &old_buses, &old_strips, &old_buses, true), Kept::default());
    // Same arguments in strip_args/bus_args is exactly what the rule compares.
    assert_eq!(strip_args(&old_strips[1]), strip_args(&new_strips[1]));
    assert_ne!(bus_args(&old_buses[0]), bus_args(&new_buses[0]));
}

#[test]
fn n13_the_placeholder_sink() {
    let mut props = hold_sink_props();
    props.sort();
    let mut want: Vec<(String, String)> = [
        ("factory.name", "support.null-audio-sink".to_string()),
        ("node.name", hold_sink()),
        ("node.description", format!("{APP_NAME} (switching profile)")),
        ("media.class", "Audio/Sink".to_string()),
        ("audio.position", "FL,FR".to_string()),
        ("node.virtual", "true".to_string()),
        ("priority.session", "0".to_string()),
        ("state.restore-props", "false".to_string()),
        ("object.linger", "false".to_string()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    want.sort();
    assert_eq!(props, want);
    assert_eq!(hold_sink(), node("hold"));
}

fn info(id: u32, name: &str, class: &str, description: Option<&str>) -> NodeInfo {
    NodeInfo { id, serial: 1000 + id as u64, name: name.into(), description: description.map(str::to_string), media_class: class.into() }
}

#[test]
fn n14_hardware_device_list() {
    let nodes = vec![
        info(40, "bluez_output.hp", "Audio/Sink", Some("Headphones")),
        info(41, "alsa_input.usb", "Audio/Source", None),
        info(42, &node("strip.1"), "Audio/Sink", Some("System")),
        info(43, "easyeffects_sink", "Audio/Sink", Some("Easy Effects")),
        info(44, "alsa_output.x", "Stream/Output/Audio", Some("x")),
    ];
    let devices = hardware_devices(&nodes);
    let names: Vec<&str> = devices.iter().map(|d| d.node_name.as_str()).collect();
    assert_eq!(names, ["alsa_input.usb", "bluez_output.hp"]);
    assert!(devices.iter().all(|d| d.channels == 2));
    assert_eq!(devices[0].description, "alsa_input.usb", "no description: the node name");
    assert_eq!(devices[0].media_class, "Audio/Source");
    assert_eq!(devices[1].description, "Headphones");
    assert_eq!(devices[1].serial, 1040);
}

/// Chapter 20 §2.4: an A bus's capture sink, named by the bus id alone.
#[test]
fn n15_a_bus_capture_sink() {
    assert!(bus_capture_nodes(BusId::b(1)).is_none() && bus_capture_args(BusId::b(1)).is_none(), "a B bus is a source already");
    let c = bus_capture_nodes(BusId::a(2)).unwrap();
    assert_eq!((c.sink.as_str(), c.output.as_str()), (node("bus.a2.mon").as_str(), node("bus.a2.mon.out").as_str()));
    let text = bus_capture_args(BusId::a(2)).unwrap();
    let a = spa_json(&text);
    let cap = &a["capture.props"];
    assert_eq!(s(&cap["node.name"]), node("bus.a2.mon"));
    assert_eq!(s(&cap["media.class"]), "Audio/Sink", "a sink, so its monitor is desktop audio");
    assert_eq!(s(&cap["node.description"]), format!("{DEVICE_PREFIX}A2"));
    assert_eq!(positions(&cap["audio.position"]), ["FL", "FR"]);
    assert_eq!(s(&cap["priority.session"]), "0");
    let play = &a["playback.props"];
    assert_eq!(s(&play["node.name"]), node("bus.a2.mon.out"));
    assert_eq!(s(&play["media.class"]), "Stream/Output/Audio");
    assert_eq!(s(&play["node.autoconnect"]), "false");
    assert_eq!(s(&play["node.dont-reconnect"]), "true");
    for side in [cap, play] {
        assert_eq!(s(&side["node.virtual"]), "true");
        assert_eq!(s(&side["state.restore-props"]), "false");
    }
    let g = graph(&a);
    assert_eq!(strings(&g["inputs"]), ["l:In", "r:In"]);
    assert_eq!(strings(&g["outputs"]), ["l:Out", "r:Out"]);
    assert!(g["nodes"].as_array().unwrap().iter().all(|n| s(&n["type"]) == "builtin" && s(&n["label"]) == "copy"));
    // The label is not in the text: a renamed bus keeps its source.
    assert_eq!(bus_capture_args(BusId::a(2)), Some(text));
}
