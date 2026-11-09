//! Group G (parameter writes and pods) and W-10 (filter-type codes)
//! (chapter 90 §3.1, §3.4; chapter 40 §2–§4; chapter 20 §8). G-07 and G-08
//! act on the mixer state and are in `tests/mixer.rs`.

mod fixtures;

use cachyq_engine::params::*;
use cachyq_protocol::*;
use fixtures::*;

fn control(controls: &[Control], key: &str) -> f32 {
    controls.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no {key} in {controls:?}")).1
}

fn keys(controls: &[Control]) -> Vec<&str> {
    controls.iter().map(|(k, _)| k.as_str()).collect()
}

#[track_caller]
fn close32(actual: f32, expected: f64, what: &str) {
    assert_close(actual as f64, expected, 1e-4_f64.max(expected.abs() * 1e-5), what);
}

#[test]
fn w10_filter_type_codes() {
    assert_eq!(filter_type(Some(BandKind::Peak)), 1);
    assert_eq!(filter_type(Some(BandKind::HighShelf)), 3);
    assert_eq!(filter_type(Some(BandKind::LowShelf)), 5);
    assert_eq!(filter_type(None), 0);
}

#[test]
fn g01_props_pods_decode_back() {
    let vol = decode_props(&encode_props(&volume_props(-6.0))).expect("decodes");
    assert_eq!(vol.object_type, "Props");
    assert_eq!(vol.object_id, "Props");
    let cv = vol.channel_volumes.expect("channelVolumes");
    assert_eq!(cv.len(), 2);
    for v in cv {
        close32(v, 0.501187, "channelVolumes at −6 dB");
    }
    assert_eq!(vol.mute, None);

    let m = decode_props(&encode_props(&mute_props(true))).unwrap();
    assert_eq!(m.mute, Some(true));
    assert_eq!(m.channel_volumes, None);

    let c = decode_props(&encode_props(&control_props(vec![("gate:gt".into(), 0.063), ("comp:cr".into(), 4.0)]))).unwrap();
    assert_eq!(
        c.params.expect("params"),
        vec![
            ParamField::Str("gate:gt".into()),
            ParamField::Float(0.063),
            ParamField::Str("comp:cr".into()),
            ParamField::Float(4.0),
        ]
    );
    let empty = decode_props(&encode_props(&control_props(vec![]))).unwrap();
    assert_eq!(empty.params, Some(vec![]));
}

#[test]
fn g02_volume_gain() {
    for (db, g) in [(0.0, 1.0), (-6.0, 0.501187), (-20.0, 0.1), (6.0, 1.995262), (-70.9, 0.000285)] {
        close32(volume_gain(db), g, &format!("volume at {db} dB"));
    }
    for db in [-71.0, -72.0, f64::NEG_INFINITY] {
        assert_eq!(volume_gain(db), 0.0, "{db} dB is silence");
    }
}

#[test]
fn g03_db_to_linear_table() {
    let table = [
        (-70.0, 0.000316),
        (-60.0, 0.001),
        (-40.0, 0.01),
        (-24.0, 0.063096),
        (-18.0, 0.125893),
        (-12.0, 0.251189),
        (-6.0, 0.501187),
        (-1.0, 0.891251),
        (0.0, 1.0),
        (6.0, 1.995262),
        (12.0, 3.981072),
    ];
    for (db, g) in table {
        assert_close(db_to_linear(db), g, 1e-6_f64.max(g * 1e-5), &format!("{db} dB"));
    }
    for db in [-60.0, -18.0, -6.0, -1.0, 0.0, 6.0, 12.0] {
        assert_close(linear_to_db(db_to_linear(db)), db, 1e-3, &format!("round trip {db} dB"));
    }
}

#[test]
fn g04_default_records_written() {
    let gate = gate_controls(&GateParams::default());
    assert_eq!(keys(&gate), ["gate:enabled", "gate:gt", "gate:at", "gate:rt", "gate:hold"]);
    close32(control(&gate, "gate:enabled"), 0.0, "gate:enabled");
    close32(control(&gate, "gate:gt"), 0.01, "gate:gt");
    close32(control(&gate, "gate:at"), 20.0, "gate:at");
    close32(control(&gate, "gate:rt"), 100.0, "gate:rt");
    close32(control(&gate, "gate:hold"), 50.0, "gate:hold");

    let comp = comp_controls(&CompParams::default());
    assert_eq!(keys(&comp), ["comp:enabled", "comp:al", "comp:cr", "comp:at", "comp:rt", "comp:mk"]);
    close32(control(&comp, "comp:enabled"), 0.0, "comp:enabled");
    close32(control(&comp, "comp:al"), 0.125893, "comp:al");
    close32(control(&comp, "comp:cr"), 4.0, "comp:cr");
    close32(control(&comp, "comp:at"), 20.0, "comp:at");
    close32(control(&comp, "comp:rt"), 100.0, "comp:rt");
    close32(control(&comp, "comp:mk"), 1.0, "comp:mk");

    let lim = limiter_controls(&LimiterParams::default());
    assert_eq!(keys(&lim), ["lim:enabled", "lim:th", "lim:rt", "lim:boost", "lim:alr"]);
    close32(control(&lim, "lim:enabled"), 1.0, "lim:enabled");
    close32(control(&lim, "lim:th"), 0.891251, "lim:th");
    close32(control(&lim, "lim:rt"), 20.0, "lim:rt");
    close32(control(&lim, "lim:boost"), 0.0, "lim:boost");
    close32(control(&lim, "lim:alr"), 0.0, "lim:alr");
}

fn eq_with(n: usize) -> EqParams {
    let mut bands = default_bands();
    while bands.len() < n {
        bands.push(band(BandKind::Peak, 1000.0, 0.0, 1.0));
    }
    bands.truncate(n);
    EqParams { enabled: true, bands }
}

#[test]
fn g05_eq_writes_every_slot() {
    for (n, pairs) in [(8, 41), (9, 44), (12, 53), (16, 65), (4, 29)] {
        let c = eq_controls(&eq_with(n));
        assert_eq!(c.len(), pairs, "{n} bands");
        assert_eq!(c[0].0, "eq:enabled");
        for slot in n..16 {
            close32(control(&c, &format!("eq:ft_{slot}")), 0.0, "switched off");
            for k in ["f", "g", "q"] {
                assert!(!keys(&c).contains(&format!("eq:{k}_{slot}").as_str()), "{n} bands: slot {slot} writes only ft");
            }
        }
        assert!(keys(&c).iter().all(|k| !k.ends_with("_16")), "no slot 16");
    }

    let mut nine = eq_with(8);
    nine.bands.push(band(BandKind::Peak, 6000.0, 3.0, 1.0));
    let c = eq_controls(&nine);
    close32(control(&c, "eq:ft_8"), 1.0, "eq:ft_8");
    close32(control(&c, "eq:f_8"), 6000.0, "eq:f_8");
    close32(control(&c, "eq:g_8"), 1.412538, "eq:g_8");
    close32(control(&c, "eq:q_8"), 1.0, "eq:q_8");
    for slot in 9..16 {
        assert!(!keys(&c).contains(&format!("eq:f_{slot}").as_str()));
    }
}

#[test]
fn g06_band_values_are_clamped_at_the_port_range() {
    let mut eq = eq_with(8);
    eq.bands[0] = band(BandKind::LowShelf, 5.0, 0.0, 150.0);
    eq.bands[1] = band(BandKind::Peak, 30_000.0, 40.0, -1.0);
    let c = eq_controls(&eq);
    close32(control(&c, "eq:f_0"), 10.0, "f below range");
    close32(control(&c, "eq:q_0"), 100.0, "Q above range");
    close32(control(&c, "eq:f_1"), 24_000.0, "f above range");
    close32(control(&c, "eq:q_1"), 0.0, "Q below range");
    close32(control(&c, "eq:g_1"), 100.0, "no gain clamp: +40 dB");
}
