//! Group B (strips and buses), G-07 (effective mutes) and G-08 (reset strip),
//! against the engine's state logic with a fake device list (chapter 90 §3.4,
//! §3.9; chapter 20 §4, §8, §10).

mod fixtures;

use cachyq_engine::mixer::*;
use cachyq_protocol::*;
use fixtures::*;

const SINK: &str = "alsa_output.pci-speakers";
const SOURCE: &str = "alsa_input.usb-mic";

fn devices(sink: bool, source: bool) -> Devices {
    Devices {
        sinks: if sink { vec![SINK.into()] } else { vec![] },
        sources: if source { vec![SOURCE.into(), "alsa_input.b".into()] } else { vec![] },
        default_sink: sink.then(|| SINK.to_string()),
        default_source: source.then(|| SOURCE.to_string()),
    }
}

fn ids(m: &Mixer) -> Vec<u32> {
    m.strips.iter().map(|s| s.id).collect()
}

fn bus_ids(m: &Mixer) -> Vec<String> {
    m.buses.iter().map(|b| b.id.to_string()).collect()
}

fn with_buses(list: &[BusId]) -> Mixer {
    Mixer::new(vec![], list.iter().map(|&b| bus(b, "x", if b.is_a() { Some(SINK) } else { None })).collect())
}

fn a(n: u8) -> BusId {
    BusId::a(n)
}
fn b(n: u8) -> BusId {
    BusId::b(n)
}

#[test]
fn b01_next_pair_number() {
    assert_eq!(next_pair(&[a(1), b(1)]), Some(2));
    assert_eq!(next_pair(&[a(1), b(1), a(2), b(2), a(4), b(4)]), Some(3));
    assert_eq!(next_pair(&[a(1), b(1), a(2), b(2), b(3)]), Some(4));
    assert_eq!(next_pair(&[b(5)]), Some(1));
    assert_eq!(next_pair(&(1..=8).map(a).collect::<Vec<_>>()), None);

    let all: Vec<BusId> = (1..=8).flat_map(|n| [a(n), b(n)]).collect();
    let mut full = with_buses(&all);
    let out = full.add_bus_pair(&devices(true, true));
    assert!(!out.snapshot, "nothing added, no snapshot");
    assert_eq!(full.buses.len(), 16);

    let mut m = with_buses(&[a(1), b(1)]);
    let out = m.add_bus_pair(&devices(true, true));
    assert!(out.snapshot);
    assert_eq!(bus_ids(&m), ["A1", "B1", "A2", "B2"]);
}

#[test]
fn b02_adding_a_single_bus() {
    let mut m = with_buses(&[a(1), b(1)]);
    let out = m.add_bus(a(3), &devices(true, true));
    assert!(out.snapshot);
    assert_eq!(bus_ids(&m), ["A1", "B1", "A3"]);
    let a3 = m.bus(a(3)).unwrap();
    assert_eq!(a3.label, "Output 3");
    assert_eq!(a3.target_hw_key.as_deref(), Some(SINK));
    let again = m.add_bus(a(1), &devices(true, true));
    assert!(!again.snapshot, "an existing bus is ignored");
    assert_eq!(m.buses.len(), 3);
    m.add_bus(b(3), &devices(true, true));
    assert_eq!(m.bus(b(3)).unwrap().label, "Mic 3");
}

#[test]
fn b03_removing_buses() {
    let mut m = with_buses(&[a(1), b(1)]);
    assert!(!m.remove_bus_pair(1).snapshot, "the only number left");
    assert_eq!(m.buses.len(), 2);

    let mut m = with_buses(&[a(1), b(1), a(2)]);
    assert!(m.remove_bus_pair(2).snapshot);
    assert_eq!(bus_ids(&m), ["A1", "B1"]);
    assert!(!m.remove_bus_pair(5).snapshot, "no bus has number 5");

    let mut alone = with_buses(&[b(2)]);
    assert!(!alone.remove_bus(b(2)).snapshot, "the last bus stays");
    assert_eq!(alone.buses.len(), 1);
}

#[test]
fn b04_buses_keep_append_order() {
    let mut m = with_buses(&[a(1), a(2), b(1), b(2)]);
    m.add_bus_pair(&devices(true, true));
    assert_eq!(bus_ids(&m), ["A1", "A2", "B1", "B2", "A3", "B3"]);
}

#[test]
fn b05_strip_ids() {
    let d = devices(true, true);
    let mut m = Mixer::new((1..=4).map(|i| virtual_strip(i, &format!("V{i}"))).collect(), vec![bus(a(1), "Speakers", Some(SINK))]);
    m.remove_strip(4);
    m.add_strip(StripKind::Virtual, false, &d);
    assert_eq!(ids(&m), [1, 2, 3, 4]);
    m.remove_strip(2);
    m.add_strip(StripKind::Virtual, false, &d);
    assert_eq!(ids(&m), [1, 3, 4, 5]);
    let mut empty = Mixer::new(vec![], vec![bus(a(1), "Speakers", Some(SINK))]);
    empty.add_strip(StripKind::Virtual, false, &d);
    assert_eq!(ids(&empty), [1]);
}

fn starter(shape: Shape, d: &Devices) -> Mixer {
    let (strips, buses) = starter_layout(shape, d);
    Mixer::new(strips, buses)
}

#[test]
fn b06_adding_virtual_and_mini_strips() {
    let d = devices(true, false);
    let mut m = starter(Shape::Full, &d);
    assert_eq!(m.strips.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["System", "Music", "Chat"]);
    m.add_strip(StripKind::Virtual, false, &d);
    let v = m.strips.last().unwrap();
    assert_eq!(v.label, "Virtual 4");
    assert_eq!(v.routes, routes(&[(a(1), true)]));
    m.add_strip(StripKind::Virtual, true, &d);
    let mini = m.strips.last().unwrap();
    assert_eq!((mini.label.as_str(), mini.mini), ("Mini", true));
    assert_eq!(mini.routes, routes(&[(a(1), true)]));
    m.add_strip(StripKind::Virtual, true, &d);
    assert_eq!(m.strips.last().unwrap().label, "Mini 2");

    let mut no_a1 = starter(Shape::Full, &d);
    no_a1.remove_bus(a(1));
    no_a1.add_strip(StripKind::Virtual, false, &d);
    assert_eq!(no_a1.strips.last().unwrap().routes, routes(&[(a(2), true)]));

    let mut no_a = Mixer::new(vec![], vec![bus(b(1), "Stream Mic", None)]);
    no_a.add_strip(StripKind::Virtual, false, &d);
    assert!(no_a.strips.last().unwrap().routes.values().all(|on| !on));

    let mut hw = Mixer::new(vec![], vec![bus(a(1), "Speakers", Some(SINK))]);
    hw.add_strip(StripKind::Hardware, true, &devices(true, true));
    assert!(!hw.strips[0].mini, "the mini flag is ignored for hardware");
}

#[test]
fn b07_adding_hardware_strips() {
    let d = devices(true, true);
    let mut m = Mixer::new(vec![virtual_strip(1, "System")], vec![bus(a(1), "Speakers", Some(SINK)), bus(b(1), "Mic", None)]);
    let out = m.add_strip(StripKind::Hardware, false, &d);
    assert!(out.snapshot);
    let first = m.strips.last().unwrap();
    assert_eq!((first.kind, first.label.as_str()), (StripKind::Hardware, "Input 1"));
    assert_eq!(first.hw_key.as_deref(), Some(SOURCE));
    assert!(first.routes.values().all(|on| !on), "no routes");
    m.add_strip(StripKind::Hardware, false, &d);
    let second = m.strips.last().unwrap();
    assert_eq!((second.kind, second.label.as_str()), (StripKind::Hardware, "Input 2"));
    assert_eq!(second.hw_key, None);
    assert!(!second.online);

    let mut none = Mixer::new(vec![virtual_strip(1, "System")], vec![bus(a(1), "Speakers", Some(SINK))]);
    let out = none.add_strip(StripKind::Hardware, false, &devices(true, false));
    assert!(!out.snapshot, "no source at all: nothing added");
    assert_eq!(none.strips.len(), 1);
}

fn summary(m: &Mixer) -> Vec<(u32, StripKind, String, Option<String>, Vec<String>, bool)> {
    m.strips
        .iter()
        .map(|s| {
            let on: Vec<String> = s.routes.iter().filter(|(_, &v)| v).map(|(k, _)| k.to_string()).collect();
            (s.id, s.kind, s.label.clone(), s.hw_key.clone(), on, s.mini)
        })
        .collect()
}

fn row(id: u32, kind: StripKind, label: &str, dev: Option<&str>, on: &[&str], mini: bool) -> (u32, StripKind, String, Option<String>, Vec<String>, bool) {
    (id, kind, label.into(), dev.map(str::to_string), on.iter().map(|s| s.to_string()).collect(), mini)
}

#[test]
fn b08_starter_layouts() {
    use StripKind::*;
    let full = starter(Shape::Full, &devices(true, true));
    assert_eq!(
        summary(&full),
        [
            row(1, Hardware, "Mic", Some(SOURCE), &["B1"], false),
            row(2, Virtual, "System", None, &["A1"], false),
            row(3, Virtual, "Music", None, &["A1"], false),
            row(4, Virtual, "Chat", None, &["A1", "B1"], false),
        ]
    );
    let buses: Vec<(String, String, Option<String>)> =
        full.buses.iter().map(|b| (b.id.to_string(), b.label.clone(), b.target_hw_key.clone())).collect();
    assert_eq!(
        buses,
        [
            ("A1".into(), "Speakers".into(), Some(SINK.into())),
            ("A2".into(), "Headphones".into(), Some(SINK.into())),
            ("B1".into(), "Stream Mic".into(), None),
            ("B2".into(), "Aux".into(), None),
        ]
    );

    let mini = starter(Shape::Mini, &devices(true, true));
    assert_eq!(summary(&mini), [row(1, Hardware, "Mic", Some(SOURCE), &["B1"], false), row(2, Virtual, "Mini", None, &["A1"], true)]);
    assert_eq!(bus_ids(&mini), ["A1", "B1"]);

    let no_source = starter(Shape::Full, &devices(true, false));
    assert_eq!(no_source.strips[0].label, "System");
    assert_eq!(no_source.strips[0].id, 1);

    let no_sink = starter(Shape::Full, &devices(false, true));
    for bus in no_sink.buses.iter().filter(|b| b.id.is_a()) {
        assert_eq!(bus.target_hw_key, None);
        assert!(bus.waits_for_default, "{} waits for the default", bus.id);
        assert!(!bus.online);
    }
    for m in [&full, &mini] {
        let mic = m.strips.iter().find(|s| s.kind == Hardware).unwrap();
        assert!(mic.routes.iter().all(|(bus, &on)| !(on && bus.is_a())), "the microphone is never routed to an A bus");
    }
}

#[test]
fn b09_device_changes() {
    let d = devices(true, true);
    let mut m = Mixer::new(
        vec![hardware_strip(1, "Mic", Some(SOURCE)), virtual_strip(2, "System")],
        vec![bus(a(1), "Speakers", None), bus(b(1), "Stream Mic", None)],
    );
    m.buses[0].waits_for_default = true;

    let out = m.set_strip_device(1, Some("alsa_input.b".into()), &d);
    assert_eq!(m.strip(1).unwrap().hw_key.as_deref(), Some("alsa_input.b"));
    assert!(m.strip(1).unwrap().online);
    assert_eq!(out.save, Save::Now);
    assert!(out.reload.is_empty(), "a device change is a route change");
    assert!(out.snapshot);

    m.set_strip_device(1, None, &d);
    let s1 = m.strip(1).unwrap();
    assert_eq!((s1.kind, s1.hw_key.clone(), s1.online), (StripKind::Hardware, None, false));

    let before = m.strip(2).cloned();
    m.set_strip_device(2, Some("alsa_input.b".into()), &d);
    assert_eq!(m.strip(2).cloned(), before, "ignored for virtual strips");

    let out = m.set_bus_target(a(1), Some(SINK.into()), &d);
    let a1 = m.bus(a(1)).unwrap();
    assert_eq!(a1.target_hw_key.as_deref(), Some(SINK));
    assert!(!a1.waits_for_default);
    assert_eq!(out.reload, [Target::Bus(a(1))]);
    assert_eq!(out.save, Save::Now);

    let out = m.set_bus_target(a(1), None, &d);
    let a1 = m.bus(a(1)).unwrap();
    assert_eq!((a1.target_hw_key.clone(), a1.waits_for_default), (None, false));
    assert_eq!(out.reload, [Target::Bus(a(1))]);

    let before = m.bus(b(1)).cloned();
    m.set_bus_target(b(1), Some(SINK.into()), &d);
    assert_eq!(m.bus(b(1)).cloned(), before, "ignored for B buses");
}

#[test]
fn g07_effective_mutes() {
    let mut strips: Vec<StripState> = (1..=4).map(|i| virtual_strip(i, &format!("S{i}"))).collect();
    strips[1].solo = true;
    strips[2].mute = true;
    strips[2].solo = true;
    strips[3].mute = true;
    let mut m = Mixer::new(strips, vec![bus(a(1), "Speakers", Some(SINK))]);
    assert_eq!(m.effective_strip_mutes(), [(1, true), (2, false), (3, true), (4, true)]);
    assert_eq!(m.bus_mutes(), [(a(1), false)]);
    m.set_solo(2, false);
    m.set_solo(3, false);
    assert_eq!(m.effective_strip_mutes(), [(1, false), (2, false), (3, true), (4, true)]);

    let mut two = vec![virtual_strip(1, "S1"), virtual_strip(2, "S2")];
    two[1].solo = true;
    let mut m = Mixer::new(two, vec![bus(a(1), "Speakers", Some(SINK))]);
    assert_eq!(m.effective_strip_mutes(), [(1, true), (2, false)]);
    let out = m.remove_strip(2);
    assert_eq!(m.effective_strip_mutes(), [(1, false)]);
    assert!(out.writes.contains(&Write::Mute(Target::Strip(1))), "strip 1 is rewritten unmuted");
}

#[test]
fn g08_reset_strip() {
    let mut s = hardware_strip(1, "Vox", Some("alsa_input.x"));
    s.gain_db = -10.0;
    s.mute = true;
    s.solo = true;
    s.gate.enabled = true;
    s.gate.threshold_db = -30.0;
    s.comp.enabled = true;
    s.eq.enabled = true;
    s.eq.bands.extend([band(BandKind::Peak, 1000.0, 3.0, 1.0), band(BandKind::Peak, 5000.0, -2.0, 1.0)]);
    s.routes = routes(&[(a(1), true), (b(1), true)]);
    s.mini = true;
    s.app_gains.insert("firefox".into(), -6.0);
    let kept = s.clone();
    let mut m = Mixer::new(vec![s], vec![bus(a(1), "Speakers", Some(SINK)), bus(b(1), "Stream Mic", None)]);

    let out = m.reset_strip(1);
    let r = m.strip(1).unwrap();
    assert_eq!(r.gain_db, 0.0);
    assert!(!r.mute && !r.solo);
    assert_eq!(r.gate, gate());
    assert_eq!(r.comp, comp());
    assert_eq!(r.eq, eq_off());
    assert_eq!(r.eq.bands.len(), 8);
    assert_eq!((r.label.as_str(), r.hw_key.clone(), r.routes.clone(), r.mini, r.app_gains.clone()),
        (kept.label.as_str(), kept.hw_key.clone(), kept.routes.clone(), kept.mini, kept.app_gains.clone()));
    assert!(out.snapshot);
    for w in [Write::Volume(Target::Strip(1)), Write::Mute(Target::Strip(1)), Write::Gate(1), Write::Comp(1), Write::Eq(1)] {
        assert!(out.writes.contains(&w), "{w:?} is written");
    }
}
