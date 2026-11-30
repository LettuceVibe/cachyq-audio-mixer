//! Chapter 40's processing vectors through the native engine with LSP's own
//! CLAP plug-ins (chapter 90 A-04 to A-13 on the reference chain of §9.2,
//! and WIN-14's read-back of every parameter), on the fake driver and the
//! fake clock.
//!
//! They need the bundle, so they are ignored in the ordinary run. `make
//! test-clap` runs them; the bundle is `CACHYQ_TEST_CLAP_BUNDLE`, or LSP's
//! Linux package's `/usr/lib/clap/lsp-plugins.clap` when that is unset.

#![cfg(native_backend)]

mod fixtures;
mod native_rig;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use cachyq_engine::native::clap::{param_id, plugin_id, Bundle, Encoding, Processing};
use cachyq_engine::native::graph::{Stage, StageSlot};
use cachyq_engine::native::rt;
use cachyq_engine::native::seams::AudioLink;
use cachyq_engine::params;
use cachyq_protocol::{BandKind, BusId, BusState, Levels, StripState, Target};
use fixtures::band;
use native_rig::{Rig, STRIP1};

/// The tolerance of chapter 90 §1.3 for measured levels.
const LEVEL: f64 = 1.5;

/// Waits of chapter 90 §4, in periods of 10 ms.
const AFTER_LOAD: u64 = 40;
const AFTER_TONE: u64 = 20;
const AFTER_ROUTE: u64 = 50;
const AFTER_WRITE: u64 = 30;
const WINDOW: u64 = 50;

fn bundle_path() -> PathBuf {
    std::env::var_os("CACHYQ_TEST_CLAP_BUNDLE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/usr/lib/clap/lsp-plugins.clap"))
}

/// One bundle for the whole test binary.
fn bundle() -> Arc<Bundle> {
    static BUNDLE: OnceLock<Arc<Bundle>> = OnceLock::new();
    BUNDLE.get_or_init(|| Bundle::open(&bundle_path()).unwrap_or_else(|e| panic!("LSP's CLAP bundle: {e}"))).clone()
}

/// The reference chain playing a 1 kHz sine of `amplitude`, after the
/// waits of chapter 90 §4 and §9.2.
struct Chain {
    rig: Rig,
    strips: Vec<StripState>,
    buses: Vec<BusState>,
}

impl Chain {
    fn new(amplitude: f32) -> Chain {
        let mut rig = Rig::new(|engine| Processing::with_bundle(engine, bundle()));
        let (strips, buses) = rig.reference_chain();
        for slot in [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser] {
            assert!(rig.link.handle(Target::Strip(1), slot).is_some(), "strip 1 has no {slot:?}");
        }
        rig.sys.run_periods(AFTER_LOAD);
        assert!(rig.sys.play_sine(STRIP1, 1000.0, amplitude));
        rig.sys.run_periods(AFTER_TONE + AFTER_ROUTE);
        Chain { rig, strips, buses }
    }

    /// Writes the mixer as it now is and waits as after a parameter write.
    fn apply(&mut self) {
        self.rig.mixer(&self.strips, &self.buses);
        self.rig.sys.run_periods(AFTER_WRITE);
    }

    /// Strip 1's and B1's levels over the measuring window.
    fn measure(&mut self) -> (Levels, Levels) {
        let (s, b) = self.rig.levels_over(WINDOW);
        (s[0], b[0])
    }
}

#[track_caller]
fn near(actual: f32, expected: f64, tolerance: f64, what: &str) {
    let actual = f64::from(actual);
    println!("{what}: {actual:.2} dBFS (stated {expected:.2})");
    assert!((actual - expected).abs() <= tolerance, "{what}: {actual:.3} is not within {tolerance} of {expected}");
}

/// The gate settings of chapter 40 §3.3's vectors.
fn gate_on(c: &mut Chain, threshold_db: f64) {
    let g = &mut c.strips[0].gate;
    g.enabled = true;
    g.threshold_db = threshold_db;
    g.attack_ms = 1.0;
    g.release_ms = 10.0;
    g.hold_ms = 0.0;
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn a04_the_reference_chain_at_half_scale() {
    let mut c = Chain::new(0.5);
    let (s, b) = c.measure();
    near(s[0], -6.02, LEVEL, "A-04 strip peak");
    near(s[2], -9.03, LEVEL, "A-04 strip RMS");
    near(b[0], -6.02, LEVEL, "A-04 B1 peak");
    near(b[2], -9.03, LEVEL, "A-04 B1 RMS");
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn a05_strip_volume_lowers_the_bus_by_as_much() {
    let mut c = Chain::new(0.5);
    let (_, before) = c.measure();
    c.strips[0].gain_db = -12.0;
    c.apply();
    let (_, after) = c.measure();
    near(after[0] - before[0], -12.0, LEVEL, "A-05 bus peak change");
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn a06_a_ninth_band_is_heard_and_its_removal_too() {
    let mut c = Chain::new(0.25);
    c.strips[0].eq.enabled = true;
    c.apply();
    let (_, start) = c.measure();
    c.strips[0].eq.bands.push(band(BandKind::Peak, 1000.0, 6.0, 1.0));
    c.apply();
    let (_, with) = c.measure();
    near(with[0] - start[0], 6.0, LEVEL, "A-06 ninth band");
    c.strips[0].eq.bands.truncate(8);
    c.apply();
    let (_, back) = c.measure();
    near(back[0] - start[0], 0.0, 1.0, "A-06 after removal");
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn a07_mute_silences_the_bus_and_unmute_restores_it() {
    let mut c = Chain::new(0.5);
    c.strips[0].mute = true;
    c.apply();
    let (_, muted) = c.measure();
    println!("A-07 muted: {:.2} dBFS", muted[0]);
    assert!(muted[0] < -60.0);
    c.strips[0].mute = false;
    c.apply();
    let (_, back) = c.measure();
    near(back[0], -6.02, LEVEL, "A-07 unmuted");
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn a08_a_closed_gate_attenuates_by_24_db() {
    let mut c = Chain::new(0.5);
    gate_on(&mut c, -1.0);
    c.apply();
    let (closed, _) = c.measure();
    near(closed[0], -30.02, LEVEL, "A-08 closed");
    gate_on(&mut c, -60.0);
    c.apply();
    let (open, _) = c.measure();
    near(open[0], -6.02, LEVEL, "A-08 open");
    assert!(open[0] - closed[0] > 12.0);
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn a09_the_fader_comes_before_the_gate() {
    let mut c = Chain::new(0.5);
    gate_on(&mut c, -20.0);
    c.apply();
    let (s, _) = c.measure();
    near(s[0], -6.02, LEVEL, "A-09 fader 0 dB");
    c.strips[0].gain_db = -20.0;
    c.apply();
    let (s, _) = c.measure();
    near(s[0], -50.02, LEVEL, "A-09 fader -20 dB");
    c.strips[0].gate.enabled = false;
    c.apply();
    let (s, _) = c.measure();
    near(s[0], -26.02, LEVEL, "A-09 gate off");
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn a10_the_compressor_rows() {
    let mut c = Chain::new(0.5);
    for (threshold, ratio, makeup, expected) in [
        (-18.0, 4.0, 0.0, -12.75),
        (-18.0, 20.0, 0.0, -14.54),
        (-30.0, 4.0, 0.0, -21.75),
        (-18.0, 4.0, 6.0, -6.75),
        (-3.0, 4.0, 0.0, -6.02),
    ] {
        let comp = &mut c.strips[0].comp;
        comp.enabled = true;
        comp.threshold_db = threshold;
        comp.ratio = ratio;
        comp.makeup_db = makeup;
        comp.attack_ms = 20.0;
        comp.release_ms = 100.0;
        c.apply();
        let (s, _) = c.measure();
        near(s[0], expected, LEVEL, &format!("A-10 T {threshold} R {ratio} M {makeup}"));
    }
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn a11_the_limiter_is_a_ceiling_with_boost_and_level_regulation_off() {
    // Input peak, then the output at thresholds −1, −6 and −12 dB.
    let rows: [(f64, [f64; 3]); 3] =
        [(-20.0, [-20.0, -20.0, -20.01]), (-6.02, [-6.02, -6.03, -12.0]), (-0.45, [-1.0, -6.0, -12.0])];
    for (input, outputs) in rows {
        let mut c = Chain::new(10f64.powf(input / 20.0) as f32);
        for (threshold, expected) in [-1.0, -6.0, -12.0].into_iter().zip(outputs) {
            let lim = &mut c.buses[0].limiter;
            lim.enabled = true;
            lim.threshold_db = threshold;
            lim.release_ms = 50.0;
            c.apply();
            let (_, b) = c.measure();
            near(b[0], expected, LEVEL, &format!("A-11 in {input} T {threshold}"));
        }
    }
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn a12_the_bus_fader_comes_before_the_limiter() {
    let mut c = Chain::new(0.5);
    c.buses[0].gain_db = 6.0;
    c.apply();
    let (_, b) = c.measure();
    near(b[0], -0.02, LEVEL, "A-12 limiter off, +6 dB");
    c.buses[0].limiter.enabled = true;
    c.buses[0].limiter.threshold_db = -1.0;
    c.buses[0].gain_db = 0.0;
    c.apply();
    let (_, b) = c.measure();
    near(b[0], -6.02, LEVEL, "A-12 limiter at -1 dB, 0 dB");
    c.buses[0].gain_db = 6.0;
    c.apply();
    let (_, b) = c.measure();
    near(b[0], -1.0, LEVEL, "A-12 limiter at -1 dB, +6 dB");
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn a13_the_equaliser_off_is_transparent_and_on_gives_the_plugin_rows() {
    let mut c = Chain::new(0.5);
    let (start, _) = c.measure();
    c.strips[0].eq.bands.push(band(BandKind::Peak, 1000.0, 12.0, 1.0));
    c.apply();
    let (off, _) = c.measure();
    near(off[0] - start[0], 0.0, LEVEL, "A-13 EQ off, +12 dB bell at 1 kHz");
    assert!((off[0] - start[0]).abs() < 0.01, "EQ off is bit-transparent for the level");
    for (kind, freq, gain, q, expected) in [
        (BandKind::Peak, 1000.0, 6.0, 1.0, 6.00),
        (BandKind::Peak, 2000.0, 12.0, 1.0, 5.50),
        (BandKind::Peak, 1414.0, 12.0, 4.0, 3.80),
        (BandKind::LowShelf, 1000.0, 6.0, 0.7, 2.99),
        (BandKind::LowShelf, 4000.0, 6.0, 0.7, 6.09),
        (BandKind::HighShelf, 1000.0, 6.0, 0.7, 2.98),
        (BandKind::HighShelf, 250.0, 6.0, 0.7, 6.10),
    ] {
        c.strips[0].eq.enabled = true;
        c.strips[0].eq.bands[8] = band(kind, freq, gain, q);
        c.apply();
        let (s, _) = c.measure();
        near(s[0] - start[0], expected, LEVEL, &format!("A-13 {kind:?} {freq} Hz {gain:+} dB Q {q}"));
    }
}

/// The defaults chapter 40 §2.3 lists for the ports the engine leaves
/// alone, with how LSP's CLAP build carries each (from the port's LV2
/// description: unit, range, logarithmic or not).
fn documented_defaults(slot: StageSlot) -> Vec<(String, f64, Encoding)> {
    use Encoding::*;
    let ms = |min, max| Log { min, max };
    let mut out: Vec<(&str, f64, Encoding)> = match slot {
        StageSlot::Gate => vec![
            ("gr", 0.0631, Db),
            ("gz", 0.50118, Db),
            ("gh", 0.0, Plain),
            ("scm", 1.0, Plain),
            ("scr", 10.0, ms(0.0, 250.0)),
            ("sla", 0.0, Linear { min: 0.0, max: 20.0 }),
            ("scs", 0.0, Plain),
        ],
        StageSlot::Compressor => vec![
            ("cm", 0.0, Plain),
            ("kn", 0.50118, Db),
            ("sct", 0.0, Plain),
            ("scm", 1.0, Plain),
            ("scr", 10.0, ms(0.0, 250.0)),
            ("hold", 0.0, Linear { min: 0.0, max: 1000.0 }),
            ("rrl", 0.0, Db),
            ("cdr", 0.0, Db),
            ("cwt", 1.0, Db),
        ],
        StageSlot::Equaliser => vec![("mode", 0.0, Plain)],
        StageSlot::Limiter => vec![
            ("mode", 0.0, Plain),
            ("boost", 1.0, Plain),
            ("alr", 1.0, Plain),
            ("alr_at", 5.0, ms(0.1, 200.0)),
            ("alr_rt", 50.0, ms(10.0, 1000.0)),
            ("knee", 1.0, Db),
            ("lk", 5.0, ms(0.1, 20.0)),
            ("at", 5.0, ms(0.25, 20.0)),
            ("ovs", 0.0, Plain),
            ("dith", 0.0, Plain),
            ("slink", 100.0, ms(0.0, 100.0)),
        ],
    };
    out.push(("g_in", 1.0, Db));
    out.push(("g_out", 1.0, Db));
    let mut out: Vec<(String, f64, Encoding)> = out.into_iter().map(|(s, v, e)| (s.to_string(), v, e)).collect();
    if slot == StageSlot::Equaliser {
        for i in 0..16 {
            out.push((format!("fm_{i}"), 0.0, Plain));
            out.push((format!("s_{i}"), 0.0, Plain));
        }
    }
    out
}

/// The same value in the plug-in's encoding: dB to a hundredth, the
/// normalised scales to 1e-4 (LSP computes in single precision).
fn same(a: f64, b: f64, e: Encoding) -> bool {
    let tolerance = match e {
        Encoding::Db => 0.01,
        Encoding::Plain | Encoding::Bypass => 1e-6,
        _ => 1e-4,
    };
    // −80 dB and below is the framework's floor for a zero gain.
    (a - b).abs() <= tolerance || (e == Encoding::Db && a <= -80.0 && b <= -80.0)
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn win14_every_default_is_chapter_40s() {
    let b = bundle();
    let mut wrong = Vec::new();
    for slot in [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser, StageSlot::Limiter] {
        let params = b.inspect(plugin_id(slot)).expect("parameters");
        for (symbol, documented, enc) in documented_defaults(slot) {
            match params.iter().find(|p| p.id == param_id(&symbol)) {
                Some(p) if same(p.default, enc.to_clap(documented), enc) => {}
                Some(p) => wrong.push(format!(
                    "{slot:?} {symbol}: {} ({} plain; chapter 40: {documented})",
                    p.default,
                    enc.from_clap(p.default)
                )),
                None => wrong.push(format!("{slot:?} {symbol}: no such parameter")),
            }
        }
    }
    println!("WIN-14 defaults checked against chapter 40 §2.3: {} differ", wrong.len());
    assert!(wrong.is_empty(), "defaults that differ from chapter 40 §2.3:\n{}", wrong.join("\n"));
}

#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn win14_after_the_first_write_every_parameter_reads_back() {
    let b = bundle();
    let c = Chain::new(0.5);
    c.rig.sys.run_periods(2);
    let strip = c.strips[0].clone();
    let bus = c.buses[0].clone();
    let mut wrong = Vec::new();
    let mut checked = 0;
    for (target, slot) in [
        (Target::Strip(1), StageSlot::Gate),
        (Target::Strip(1), StageSlot::Compressor),
        (Target::Strip(1), StageSlot::Equaliser),
        (Target::Bus(BusId::b(1)), StageSlot::Limiter),
    ] {
        let handle = c.rig.link.handle(target, slot).expect("stage");
        let read: HashMap<String, f64> = handle.read_back().into_iter().collect();
        let written = match slot {
            StageSlot::Gate => params::gate_controls(&strip.gate),
            StageSlot::Compressor => params::comp_controls(&strip.comp),
            StageSlot::Equaliser => params::eq_controls(&strip.eq),
            StageSlot::Limiter => params::limiter_controls(&bus.limiter),
        };
        let mut seen = HashSet::new();
        for (key, value) in written {
            let symbol = key.split_once(':').unwrap().1.to_string();
            let enc = Encoding::of(slot, &symbol).unwrap();
            let info = handle.table().param(&symbol).unwrap();
            let want = enc.to_clap(f64::from(value)).clamp(info.min, info.max);
            let got = enc.to_clap(read[&symbol]);
            if !same(got, want, enc) {
                wrong.push(format!("{slot:?} {symbol}: wrote {value} ({want}), reads {} ({got})", read[&symbol]));
            }
            checked += 1;
            seen.insert(param_id(&symbol));
        }
        // Everything else is at the plug-in's default, which the other test
        // compares with chapter 40.
        let defaults: HashMap<u32, f64> = b.inspect(plugin_id(slot)).unwrap().iter().map(|p| (p.id, p.default)).collect();
        for (id, got) in handle.read_raw() {
            let info = handle.table().params().iter().find(|p| p.id == id).unwrap();
            if seen.contains(&id) || info.read_only() {
                continue;
            }
            checked += 1;
            if (got - defaults[&id]).abs() > 1e-6 {
                wrong.push(format!("{slot:?} {} (id {id}): never written, reads {got}, default {}", info.name, defaults[&id]));
            }
        }
    }
    println!("WIN-14 read-back: {checked} parameters checked, {} wrong", wrong.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A plug-in's restart request is honoured once and then settles: with
/// B1's limiter and strip 1's three stages on, serviced every 100 ms as the
/// control thread does, for 5 s of audio, no stage asks to restart again and
/// again (chapter 70 §2.5), and the tone reaches B1 with no half-period gaps.
#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn restarts_settle_and_cost_no_gaps() {
    let mut c = Chain::new(0.5);
    c.strips[0].gate.enabled = true;
    c.strips[0].comp.enabled = true;
    c.strips[0].eq.enabled = true;
    c.buses[0].limiter.enabled = true;
    c.apply();
    let before = native_rig::logged_count("asked to restart");
    assert!(c.rig.sys.record(native_rig::B1));
    for _ in 0..50 {
        c.rig.sys.run_periods(10);
        c.rig.link.housekeeping();
    }
    let restarts = native_rig::logged_count("asked to restart") - before;
    let samples = c.rig.sys.recorded(native_rig::B1);
    // Frames, both channels interleaved; the first second is settling.
    let frames: Vec<f32> = samples.chunks(2).map(|f| f[0]).skip(48_000).collect();
    let (mut run, mut longest) = (0usize, 0usize);
    for s in &frames {
        run = if *s == 0.0 { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    println!("restarts in 5 s: {restarts}; {} frames judged, longest zero run {longest}", frames.len());
    assert!(restarts <= 4, "{restarts} restart requests in 5 s: the stages never settle");
    assert!(longest < 48, "a run of {longest} zero frames at B1");
}

/// One fresh instance of `slot` with every key written: how long the block
/// the engine's audio thread runs first takes, and the longest of the 200
/// after it. Primed, the control thread has started the instance and run
/// its first blocks before; unprimed is what the audio thread used to get.
fn first_block_and_later(slot: StageSlot, controls: &[params::Control], primed: bool) -> (std::time::Duration, std::time::Duration) {
    let (mut stage, mut handle) = bundle().stage(slot).unwrap_or_else(|e| panic!("{slot:?}: {e}"));
    handle.write(controls);
    if primed {
        stage.prime();
    }
    let (mut left, mut right) = ([0f32; 480], [0f32; 480]);
    // To the plug-in, this thread is the engine's audio thread from here.
    rt::mark_realtime(true);
    let began = std::time::Instant::now();
    stage.process(&mut left, &mut right);
    let first = began.elapsed();
    let mut later = std::time::Duration::ZERO;
    for _ in 0..200 {
        let began = std::time::Instant::now();
        stage.process(&mut left, &mut right);
        later = later.max(began.elapsed());
    }
    stage.retire();
    rt::mark_realtime(false);
    (first, later)
}

/// WIN-10's long work at a strip's add: a new strip's three plug-ins ran
/// their start and their first block inside one block of the audio thread.
/// This prints what that first block costs with LSP's own plug-ins, and
/// checks that a primed stage's first block on the audio thread is an
/// ordinary one. (The times are this machine's; the comparison is the point.)
#[test]
#[ignore = "needs LSP's CLAP bundle: make test-clap"]
fn a_primed_stages_first_block_on_the_audio_thread_is_an_ordinary_one() {
    let strip = fixtures::virtual_strip(7, "Virtual 6");
    let bus = fixtures::bus(BusId::b(1), "Stream", None);
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    let (mut cold_strip, mut warm_strip) = (0.0, 0.0);
    for slot in [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser, StageSlot::Limiter] {
        let controls = match slot {
            StageSlot::Gate => params::gate_controls(&strip.gate),
            StageSlot::Compressor => params::comp_controls(&strip.comp),
            StageSlot::Equaliser => params::eq_controls(&strip.eq),
            StageSlot::Limiter => params::limiter_controls(&bus.limiter),
        };
        // The best of three: a busy machine must not decide this.
        let best = |primed: bool| {
            (0..3).map(|_| first_block_and_later(slot, &controls, primed)).min_by_key(|(first, _)| *first).unwrap()
        };
        let (cold, cold_later) = best(false);
        let (warm, warm_later) = best(true);
        println!(
            "{slot:?}: first block unprimed {:.3} ms (later blocks at most {:.3} ms); primed {:.3} ms (later at most {:.3} ms)",
            ms(cold),
            ms(cold_later),
            ms(warm),
            ms(warm_later)
        );
        if slot != StageSlot::Limiter {
            cold_strip += ms(cold);
            warm_strip += ms(warm);
        }
    }
    println!("a new strip's three stages, first block: unprimed {cold_strip:.3} ms, primed {warm_strip:.3} ms (a period is 10 ms)");
    assert!(warm_strip < 1.0, "a primed strip's first block took {warm_strip:.3} ms");
    assert!(warm_strip < cold_strip, "priming saved nothing: {warm_strip:.3} ms against {cold_strip:.3} ms");
}
