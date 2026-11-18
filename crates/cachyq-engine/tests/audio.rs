//! Tier A (chapter 90 §4) and N-11: the engine's building blocks against the
//! private daemon, without the whole engine. Ignored in the ordinary run;
//! `make test-audio` selects them under harness variant H0, one at a time.

#![cfg(target_os = "linux")]

mod daemon;
mod fixtures;

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use cachyq_engine::bench::{Bench, ModuleKey, ToneKey, ToneSpec};
use cachyq_engine::meter::Accumulator;
use cachyq_engine::params::{
    comp_controls, control_props, eq_controls, gate_controls, limiter_controls, mute_props, volume_props, DecodedProps,
    ParamField,
};
use cachyq_protocol::{BandKind, BusId, CompParams, EqParams, GateParams, Levels, LimiterParams};
use daemon::{graph, name, require_variant};
use fixtures::{assert_close, band, bus, default_bands, hardware_strip, virtual_strip};

const MODULE_WAIT: Duration = Duration::from_millis(400);
const TONE_WAIT: Duration = Duration::from_millis(200);
const ROUTE_WAIT: Duration = Duration::from_millis(500);
const WRITE_WAIT: Duration = Duration::from_millis(300);
const WINDOW: Duration = Duration::from_millis(500);
/// Measured levels: ±1.5 dB (chapter 90 §1.3).
const TOL: f64 = 1.5;

fn h0() -> Bench {
    require_variant("H0");
    Bench::connect()
}

/// The reference chain (chapter 90 §4): tone → virtual strip 1 → A1 → the
/// null sink, taps on strip 1's output and A1's meter point, every process
/// transparent.
struct Chain {
    bench: Bench,
    strip_tap: Arc<Accumulator>,
    bus_tap: Arc<Accumulator>,
    tone: ToneKey,
    modules: Vec<ModuleKey>,
}

fn chain(amplitude: f32, limiter_on: bool) -> Chain {
    let mut bench = h0();
    let strip = bench.load_strip(&virtual_strip(1, "Strip 1")).expect("strip 1 loads");
    let a1 = bench.load_bus(&bus(BusId::a(1), "A1", Some(&daemon::test_sink()))).expect("A1 loads");
    bench.run_for(MODULE_WAIT);
    let tone = bench.tone(&ToneSpec::stereo(amplitude, "cachyq-test-tone"));
    bench.run_for(TONE_WAIT);
    bench.set_route("cachyq-test-tone", &name("strip.1"), true);
    bench.set_route(&name("strip.1.out"), &name("bus.a1.in"), true);
    bench.set_route(&name("bus.a1.out"), &daemon::test_sink(), true);
    let strip_tap = bench.tap(&name("meter.s1"), &name("strip.1.out"));
    let bus_tap = bench.tap(&name("meter.ba1"), &name("bus.a1.out"));
    bench.run_for(ROUTE_WAIT);
    // Transparent DSP.
    write(&mut bench, "strip.1", control_props(gate_controls(&GateParams { enabled: false, ..fixtures::gate() })));
    write(&mut bench, "strip.1", control_props(comp_controls(&CompParams { enabled: false, ..fixtures::comp() })));
    write(&mut bench, "strip.1", control_props(eq_controls(&fixtures::eq_off())));
    write(&mut bench, "strip.1", volume_props(0.0));
    write(&mut bench, "strip.1", mute_props(false));
    write(
        &mut bench,
        "bus.a1.in",
        control_props(limiter_controls(&LimiterParams { enabled: limiter_on, ..fixtures::limiter() })),
    );
    write(&mut bench, "bus.a1.in", volume_props(0.0));
    Chain { bench, strip_tap, bus_tap, tone, modules: vec![strip, a1] }
}

impl Chain {
    fn strip_peak(&mut self) -> f64 {
        self.bench.measure(&self.strip_tap, WINDOW)[0] as f64
    }
    fn bus(&mut self) -> Levels {
        self.bench.measure(&self.bus_tap, WINDOW)
    }
    fn bus_peak(&mut self) -> f64 {
        self.bus()[0] as f64
    }
    fn write(&mut self, node: &str, props: cachyq_engine::params::Props) {
        write(&mut self.bench, node, props);
    }
    fn end(mut self) {
        self.bench.stop_tone(self.tone);
        for m in self.modules.drain(..) {
            self.bench.unload(m);
        }
        self.bench.run_for(MODULE_WAIT);
        daemon::assert_none_of_ours("after the chain is unloaded");
    }
}

fn write(bench: &mut Bench, node: &str, props: cachyq_engine::params::Props) {
    bench.write(&name(node), &props);
    bench.run_for(WRITE_WAIT);
}

fn param(props: &DecodedProps, key: &str) -> Option<f32> {
    let list = props.params.as_ref()?;
    list.chunks(2).find_map(|pair| match pair {
        [ParamField::Str(k), ParamField::Float(v)] if k == key => Some(*v),
        _ => None,
    })
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a01_virtual_strip_module_loads_and_unloads_cleanly() {
    let mut bench = h0();
    daemon::assert_none_of_ours("before loading");
    let m = bench.load_strip(&virtual_strip(1, "Strip 1")).expect("loads");
    bench.run_for(MODULE_WAIT);
    let g = graph();
    let sink = g.node(&name("strip.1")).expect("the sink exists");
    assert_eq!(sink.class, "Audio/Sink");
    assert!(g.node(&name("strip.1.out")).is_some(), "the .out node exists");
    bench.unload(m);
    bench.run_for(MODULE_WAIT);
    daemon::assert_none_of_ours("400 ms after unloading");
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a02_b_bus_module_has_a_source_and_an_input() {
    let mut bench = h0();
    let m = bench.load_bus(&bus(BusId::b(1), "Stream Mic", None)).expect("loads");
    bench.run_for(MODULE_WAIT);
    let g = graph();
    assert_eq!(g.node(&name("bus.b1")).expect("the source exists").class, "Audio/Source");
    assert!(g.node(&name("bus.b1.in")).is_some(), "the .in node exists");
    bench.unload(m);
    bench.run_for(MODULE_WAIT);
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a03_a_route_makes_exactly_two_links_and_removes_them() {
    let mut bench = h0();
    let s = bench.load_strip(&virtual_strip(1, "Strip 1")).expect("strip loads");
    let a = bench.load_bus(&bus(BusId::a(1), "A1", Some(&daemon::test_sink()))).expect("A1 loads");
    bench.run_for(ROUTE_WAIT);
    let (from, to) = (name("strip.1.out"), name("bus.a1.in"));
    assert_eq!(graph().links_between(&from, &to).len(), 0, "no links before");
    bench.set_route(&from, &to, true);
    bench.run_for(MODULE_WAIT);
    assert_eq!(graph().links_between(&from, &to).len(), 2, "exactly 2 links");
    bench.set_route(&from, &to, false);
    bench.run_for(MODULE_WAIT);
    assert_eq!(graph().links_between(&from, &to).len(), 0, "none after turning it off");
    bench.unload(s);
    bench.unload(a);
    bench.run_for(MODULE_WAIT);
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a04_reference_chain_levels() {
    let mut c = chain(0.5, false);
    let s = c.bench.measure(&c.strip_tap, WINDOW);
    let b = c.bus();
    for (what, l) in [("strip", s), ("bus", b)] {
        assert_close(l[0] as f64, -6.02, TOL, &format!("{what} peak"));
        assert_close(l[2] as f64, -9.03, TOL, &format!("{what} RMS"));
    }
    c.end();
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a05_strip_volume_drops_the_bus_by_12_db() {
    let mut c = chain(0.5, false);
    let before = c.bus_peak();
    c.write("strip.1", volume_props(-12.0));
    assert_close(before - c.bus_peak(), 12.0, TOL, "drop");
    c.end();
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a06_ninth_eq_band_lifts_and_removal_restores() {
    let mut c = chain(0.25, false);
    c.write("strip.1", control_props(eq_controls(&EqParams { enabled: true, bands: default_bands() })));
    let start = c.bus_peak();
    let mut nine = default_bands();
    nine.push(band(BandKind::Peak, 1000.0, 6.0, 1.0));
    c.write("strip.1", control_props(eq_controls(&EqParams { enabled: true, bands: nine })));
    assert_close(c.bus_peak() - start, 6.0, TOL, "rise with the ninth band");
    c.write("strip.1", control_props(eq_controls(&EqParams { enabled: true, bands: default_bands() })));
    assert_close(c.bus_peak(), start, 1.0, "back after removal");
    c.end();
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a07_strip_mute() {
    let mut c = chain(0.5, false);
    c.write("strip.1", mute_props(true));
    assert!(c.bus_peak() < -60.0, "muted reads the floor");
    c.write("strip.1", mute_props(false));
    let p = c.bus_peak();
    assert!(p > -20.0, "unmuted is back: {p}");
    assert_close(p, -6.02, TOL, "unmuted");
    c.end();
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a08_gate_closed_and_open() {
    let mut c = chain(0.5, false);
    let gate = |t: f64| GateParams { enabled: true, threshold_db: t, attack_ms: 1.0, release_ms: 10.0, hold_ms: 0.0 };
    c.write("strip.1", control_props(gate_controls(&gate(-1.0))));
    let closed = c.strip_peak();
    assert_close(closed, -30.02, TOL, "closed");
    c.write("strip.1", control_props(gate_controls(&gate(-60.0))));
    let open = c.strip_peak();
    assert_close(open, -6.02, TOL, "open");
    assert!(open - closed > 12.0, "open and closed differ by more than 12 dB");
    c.end();
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a09_the_fader_comes_before_the_gate() {
    let mut c = chain(0.5, false);
    let gate = |on: bool| GateParams { enabled: on, threshold_db: -20.0, ..fixtures::gate() };
    c.write("strip.1", control_props(gate_controls(&gate(true))));
    assert_close(c.strip_peak(), -6.02, TOL, "fader at 0 dB");
    c.write("strip.1", volume_props(-20.0));
    assert_close(c.strip_peak(), -50.02, TOL, "fader at −20 dB, gate on");
    c.write("strip.1", control_props(gate_controls(&gate(false))));
    assert_close(c.strip_peak(), -26.02, TOL, "fader at −20 dB, gate off");
    c.end();
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a10_compressor_rows() {
    let mut c = chain(0.5, false);
    for (t, r, m, want) in [
        (-18.0, 4.0, 0.0, -12.75),
        (-18.0, 20.0, 0.0, -14.54),
        (-30.0, 4.0, 0.0, -21.75),
        (-18.0, 4.0, 6.0, -6.75),
        (-3.0, 4.0, 0.0, -6.02),
    ] {
        let comp = CompParams { enabled: true, threshold_db: t, ratio: r, makeup_db: m, attack_ms: 20.0, release_ms: 100.0 };
        c.write("strip.1", control_props(comp_controls(&comp)));
        assert_close(c.strip_peak(), want, TOL, &format!("T {t} R {r} M {m}"));
    }
    c.end();
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a11_limiter_ceiling_rows() {
    // Input −20.00, −6.02 and −0.45 dBFS are amplitudes 0.1, 0.5 and 0.95.
    for (amplitude, rows) in [
        (0.1, [(-1.0, -20.0), (-6.0, -20.0), (-12.0, -20.01)]),
        (0.5, [(-1.0, -6.02), (-6.0, -6.03), (-12.0, -12.0)]),
        (0.95, [(-1.0, -1.0), (-6.0, -6.0), (-12.0, -12.0)]),
    ] {
        let mut c = chain(amplitude, true);
        for (t, want) in rows {
            c.write("bus.a1.in", control_props(limiter_controls(&LimiterParams { enabled: true, threshold_db: t, release_ms: 20.0 })));
            assert_close(c.bus_peak(), want, TOL, &format!("amplitude {amplitude}, T {t}"));
        }
        c.end();
    }
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a12_bus_fader_before_the_limiter() {
    let mut c = chain(0.5, false);
    c.write("bus.a1.in", volume_props(6.0));
    assert_close(c.bus_peak(), -0.02, TOL, "limiter off, +6 dB");
    let on = LimiterParams { enabled: true, threshold_db: -1.0, release_ms: 20.0 };
    c.write("bus.a1.in", control_props(limiter_controls(&on)));
    c.write("bus.a1.in", volume_props(0.0));
    assert_close(c.bus_peak(), -6.02, TOL, "limiter on, 0 dB");
    c.write("bus.a1.in", volume_props(6.0));
    assert_close(c.bus_peak(), -1.0, TOL, "limiter on, +6 dB");
    c.end();
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a13_eq_off_is_flat_and_on_matches_the_plugin_rows() {
    let mut c = chain(0.5, false);
    let start = c.bus_peak();
    let mut bands = default_bands();
    bands.push(band(BandKind::Peak, 1000.0, 12.0, 1.0));
    c.write("strip.1", control_props(eq_controls(&EqParams { enabled: false, bands })));
    assert_close(c.bus_peak() - start, 0.0, TOL, "EQ off");
    for (kind, f, g, q, want) in [
        (BandKind::Peak, 1000.0, 6.0, 1.0, 6.00),
        (BandKind::Peak, 2000.0, 12.0, 1.0, 5.50),
        (BandKind::Peak, 1414.0, 12.0, 4.0, 3.80),
        (BandKind::LowShelf, 1000.0, 6.0, 0.7, 2.99),
        (BandKind::LowShelf, 4000.0, 6.0, 0.7, 6.09),
        (BandKind::HighShelf, 1000.0, 6.0, 0.7, 2.98),
        (BandKind::HighShelf, 250.0, 6.0, 0.7, 6.10),
    ] {
        let mut bands = default_bands();
        bands.push(band(kind, f, g, q));
        c.write("strip.1", control_props(eq_controls(&EqParams { enabled: true, bands })));
        assert_close(c.bus_peak() - start, want, TOL, &format!("{kind:?} {f} Hz {g} dB Q {q}"));
    }
    c.end();
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a14_limiter_release_reads_20_ms() {
    let mut bench = h0();
    let a = bench.load_bus(&bus(BusId::a(1), "A1", None)).expect("A1 loads");
    bench.run_for(MODULE_WAIT);
    let default = fixtures::limiter();
    assert_eq!(default.release_ms, 20.0, "the default record stores 20");
    for release in [default.release_ms, 50.0] {
        write(&mut bench, "bus.a1.in", control_props(limiter_controls(&LimiterParams { release_ms: release, ..default })));
        let props = bench.read(&name("bus.a1.in")).expect("Props read back");
        assert_eq!(param(&props, "lim:rt"), Some(20.0), "stored {release} reads 20 at the port");
    }
    bench.unload(a);
    bench.run_for(MODULE_WAIT);
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a15_written_keys_read_back_and_unwritten_ports_keep_defaults() {
    let mut bench = h0();
    let s = bench.load_strip(&virtual_strip(1, "Strip 1")).expect("strip loads");
    let a = bench.load_bus(&bus(BusId::a(1), "A1", None)).expect("A1 loads");
    bench.run_for(MODULE_WAIT);
    let strip_controls: Vec<_> = gate_controls(&fixtures::gate())
        .into_iter()
        .chain(comp_controls(&fixtures::comp()))
        .chain(eq_controls(&fixtures::eq_off()))
        .collect();
    let bus_controls = limiter_controls(&fixtures::limiter());
    write(&mut bench, "strip.1", control_props(strip_controls.clone()));
    write(&mut bench, "bus.a1.in", control_props(bus_controls.clone()));
    let strip_props = bench.read(&name("strip.1")).expect("strip Props");
    let bus_props = bench.read(&name("bus.a1.in")).expect("bus Props");
    for (props, written) in [(&strip_props, &strip_controls), (&bus_props, &bus_controls)] {
        for (key, value) in written {
            let read = param(props, key).unwrap_or_else(|| panic!("{key} is not in Props"));
            assert!((read - value).abs() <= 1e-4 * value.abs().max(1.0), "{key}: wrote {value}, read {read}");
        }
    }
    assert_close(param(&strip_props, "gate:gr").expect("gate:gr") as f64, 0.0631, 1e-4, "gate:gr default");
    assert_close(param(&bus_props, "lim:knee").expect("lim:knee") as f64, 1.0, 1e-4, "lim:knee default");
    assert_eq!(param(&bus_props, "lim:boost"), Some(0.0), "boost written off");
    assert_eq!(param(&bus_props, "lim:alr"), Some(0.0), "ALR written off");
    bench.unload(s);
    bench.unload(a);
    bench.run_for(MODULE_WAIT);
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a16_a_tap_has_its_ports_at_once() {
    let mut bench = h0();
    let _tap = bench.tap(&name("meter.test"), "nothing-yet");
    bench.run_for(TONE_WAIT);
    let g = graph();
    let node = g.node(&name("meter.test")).expect("the tap's node");
    assert_eq!(node.class, "Stream/Input/Audio");
    assert_eq!(node.prop("node.passive").as_deref(), Some("true"));
    let mut channels: Vec<String> = g.ports_of(&node.name).iter().filter(|p| p.input).map(|p| p.channel.clone()).collect();
    channels.sort();
    assert_eq!(channels, ["FL", "FR"]);
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a17_port_channels_without_a_session_manager() {
    let mut c = chain(0.5, false);
    let hw = c.bench.load_strip(&hardware_strip(2, "Mic", None)).expect("hardware strip loads");
    let b1 = c.bench.load_bus(&bus(BusId::b(1), "Stream Mic", None)).expect("B1 loads");
    c.bench.run_for(MODULE_WAIT);
    let g = graph();
    let channels = |node: &str| -> Vec<String> {
        let mut v: Vec<String> = g.ports_of(&name(node)).iter().map(|p| p.channel.clone()).collect();
        v.sort();
        v.dedup();
        v
    };
    for node in ["strip.2.cap", "strip.2.out", "bus.a1.in", "bus.a1.out"] {
        assert_eq!(channels(node), ["UNK"], "{node}");
    }
    for node in ["strip.1", "bus.b1"] {
        assert_eq!(channels(node), ["FL", "FR"], "{node}");
    }
    // The links still form, and the levels come through them.
    assert_eq!(g.links_between(&name("strip.1.out"), &name("bus.a1.in")).len(), 2);
    assert_close(c.bus_peak(), -6.02, TOL, "bus peak through UNK ports");
    c.bench.unload(hw);
    c.bench.unload(b1);
    c.end();
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a18_a_bus_without_a_device_still_meters() {
    let mut bench = h0();
    let a = bench.load_bus(&bus(BusId::a(1), "A1", None)).expect("A1 loads");
    bench.run_for(MODULE_WAIT);
    let tone = bench.tone(&ToneSpec::stereo(0.1, "cachyq-test-tone"));
    bench.run_for(TONE_WAIT);
    bench.set_route("cachyq-test-tone", &name("bus.a1.in"), true);
    let tap = bench.tap(&name("meter.ba1"), &name("bus.a1.out"));
    bench.run_for(ROUTE_WAIT);
    write(&mut bench, "bus.a1.in", control_props(limiter_controls(&LimiterParams { enabled: true, threshold_db: 0.0, release_ms: 20.0 })));
    assert_eq!(graph().linked_to(&name("bus.a1.out")), [name("meter.ba1")], "only the tap is linked to .out");
    assert_close(bench.measure(&tap, WINDOW)[0] as f64, -20.0, TOL, "tap on .out");
    bench.stop_tone(tone);
    bench.unload(a);
    bench.run_for(MODULE_WAIT);
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a19_a_b_bus_with_no_recording_program_still_meters() {
    let mut bench = h0();
    let b = bench.load_bus(&bus(BusId::b(1), "Stream Mic", None)).expect("B1 loads");
    bench.run_for(MODULE_WAIT);
    let tone = bench.tone(&ToneSpec::stereo(0.1, "cachyq-test-tone"));
    bench.run_for(TONE_WAIT);
    bench.set_route("cachyq-test-tone", &name("bus.b1.in"), true);
    let tap = bench.tap(&name("meter.bb1"), &name("bus.b1"));
    bench.run_for(ROUTE_WAIT);
    write(&mut bench, "bus.b1.in", control_props(limiter_controls(&LimiterParams { enabled: false, ..fixtures::limiter() })));
    assert_close(bench.measure(&tap, WINDOW)[0] as f64, -20.0, TOL, "tap on the source");
    bench.stop_tone(tone);
    bench.unload(b);
    bench.run_for(MODULE_WAIT);
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn a20_a_route_cut_from_outside_comes_back() {
    let mut bench = h0();
    let s = bench.load_strip(&virtual_strip(1, "Strip 1")).expect("strip loads");
    let a = bench.load_bus(&bus(BusId::a(1), "A1", None)).expect("A1 loads");
    bench.run_for(MODULE_WAIT);
    let (from, to) = (name("strip.1.out"), name("bus.a1.in"));
    bench.set_route(&from, &to, true);
    bench.run_for(MODULE_WAIT);
    for round in 1..=5 {
        let before: Vec<u32> = graph().links_between(&from, &to).iter().map(|l| l.id).collect();
        assert_eq!(before.len(), 2, "round {round}: 2 links before");
        // Another client cuts one; the bench's loop must be running to notice.
        let cutter = thread::spawn({
            let id = before[0];
            move || daemon::unlink(id)
        });
        bench.run_for(Duration::from_millis(500));
        cutter.join().expect("pw-link -d ran");
        let after: Vec<u32> = graph().links_between(&from, &to).iter().map(|l| l.id).collect();
        assert_eq!(after.len(), 2, "round {round}: 2 links within 500 ms");
        assert!(!after.contains(&before[0]), "round {round}: the cut link was recreated with a new id");
    }
    bench.unload(s);
    bench.unload(a);
    bench.run_for(MODULE_WAIT);
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn n11_a_label_with_a_nul_is_an_error_not_a_crash() {
    let mut bench = h0();
    let bad = bench.load_strip(&virtual_strip(1, "bad\0label"));
    assert!(bad.is_err(), "loading a label with U+0000 reports an error");
    let good = bench.load_strip(&virtual_strip(2, "Fine")).expect("the next module still loads");
    bench.run_for(MODULE_WAIT);
    assert!(graph().node(&name("strip.2")).is_some());
    bench.unload(good);
    bench.run_for(MODULE_WAIT);
}
