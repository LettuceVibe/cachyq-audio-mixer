//! Group M: the meter accumulator, tap buffers and frame assembly, with no
//! daemon (chapter 90 §3.5; chapter 40 §9; chapter 20 §9).

use std::f32::consts::PI;
use std::sync::Arc;

use cachyq_engine::meter::*;
use cachyq_protocol::AppMeter;

/// 100 whole cycles of a sine (480 samples each) on the left channel of an
/// interleaved stereo buffer; the right channel is silent.
fn sine_left(amplitude: f32) -> Vec<f32> {
    let per_cycle = 480;
    let n = 100 * per_cycle;
    let mut out = Vec::with_capacity(2 * n);
    for i in 0..n {
        out.push(amplitude * (2.0 * PI * i as f32 / per_cycle as f32).sin());
        out.push(0.0);
    }
    out
}

fn left_only(samples: &[f32]) -> Vec<f32> {
    samples.iter().flat_map(|&s| [s, 0.0]).collect()
}

#[track_caller]
fn close(actual: f32, expected: f32, tol: f32, what: &str) {
    assert!((actual - expected).abs() <= tol, "{what}: {actual} is not within {tol} of {expected}");
}

#[test]
fn m01_nothing_accumulated() {
    assert_eq!(Accumulator::new().drain(), [-90.0; 4]);
}

#[test]
fn m02_peak_of_mixed_samples() {
    let acc = Accumulator::new();
    acc.add(&left_only(&[1.0, -1.0, 0.5]), 2);
    close(acc.drain()[0], 0.0, 0.01, "left peak");
}

#[test]
fn m03_sine_reference_values() {
    for (a, peak, rms) in [
        (1.0, 0.0, -3.01),
        (0.95, -0.446, -3.456),
        (0.5, -6.021, -9.031),
        (0.25, -12.041, -15.051),
        (0.1, -20.0, -23.01),
    ] {
        let acc = Accumulator::new();
        acc.add(&sine_left(a), 2);
        let l = acc.drain();
        close(l[0], peak, 0.1, &format!("peak of a {a} sine"));
        close(l[2], rms, 0.1, &format!("RMS of a {a} sine"));
    }
    // Below the cut-off: both read the floor.
    let acc = Accumulator::new();
    acc.add(&sine_left(0.0001), 2);
    let l = acc.drain();
    assert_eq!((l[0], l[2]), (-90.0, -90.0));
    // Just above it the peak reads, the RMS does not.
    close(to_dbfs(0.00010001), -79.999, 0.001, "D(1.0001e-4)");
    assert_eq!(to_dbfs(0.00010001 / 2f64.sqrt()), -90.0);
}

#[test]
fn m04_channels_are_independent() {
    let acc = Accumulator::new();
    acc.add(&[1.0, 0.1], 2);
    let l = acc.drain();
    close(l[0], 0.0, 0.01, "left peak");
    close(l[1], -20.0, 0.01, "right peak");
}

#[test]
fn m05_reading_resets() {
    let acc = Accumulator::new();
    acc.add(&[0.5, 0.5], 2);
    assert_ne!(acc.drain(), [-90.0; 4]);
    assert_eq!(acc.drain(), [-90.0; 4]);
}

#[test]
fn m06_the_largest_buffer_peak_wins() {
    let acc = Accumulator::new();
    for s in [0.1, 1.0, 0.1] {
        acc.add(&left_only(&[s]), 2);
    }
    close(acc.drain()[0], 0.0, 0.01, "left peak");
}

#[test]
fn m07_rms_is_energy_weighted() {
    let acc = Accumulator::new();
    acc.add(&left_only(&[1.0; 100]), 2);
    acc.add(&left_only(&[0.0; 300]), 2);
    close(acc.drain()[2], -6.02, 0.01, "left RMS");
}

#[test]
fn m08_floor_and_no_ceiling() {
    let one = |s: f32| {
        let acc = Accumulator::new();
        acc.add(&[s, 0.0], 2);
        acc.drain()
    };
    let l = one(1e-6);
    assert_eq!((l[0], l[2]), (-90.0, -90.0));
    let l = one(1e-4);
    assert_eq!((l[0], l[2]), (-90.0, -90.0));
    let l = one(1.0001e-4);
    close(l[0], -79.999, 0.001, "peak at 1.0001e-4");
    close(l[2], -79.999, 0.001, "RMS of one sample equals its magnitude");
    close(one(2.0)[0], 6.02, 0.01, "no ceiling");
}

#[test]
fn m09_tap_buffers_never_crash() {
    let floats = [1.0f32, 2.0, 3.0];
    let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_ne_bytes()).collect();
    assert_eq!(samples_from_bytes(&bytes), vec![1.0, 2.0, 3.0]);
    assert_eq!(samples_from_bytes(&bytes[..9]), vec![1.0, 2.0]);
    assert!(samples_from_bytes(&bytes[..3]).is_empty());
    let mut shifted = vec![0u8];
    shifted.extend_from_slice(&bytes);
    let read = samples_from_bytes(&shifted[1..]);
    assert!(read == vec![1.0, 2.0, 3.0] || read.is_empty(), "misaligned: {read:?}");
}

#[test]
fn m10_empty_slots_and_removal() {
    let s1 = Arc::new(Accumulator::new());
    let s3 = Arc::new(Accumulator::new());
    let mut slots = TapSlots::new();
    slots.push(Some(s1.clone()));
    slots.push(None); // S2's tap could not be created
    slots.push(Some(s3.clone()));
    s1.add(&[0.5, 0.5], 2);
    s3.add(&[0.25, 0.25], 2);
    let frame = slots.drain();
    assert_eq!(frame.len(), 3);
    assert_eq!(frame[1], [-90.0; 4]);
    close(frame[2][0], -12.04, 0.01, "S3 stays in its own slot");
    slots.remove(0);
    s3.add(&[0.25, 0.25], 2);
    let frame = slots.drain();
    assert_eq!(frame.len(), 2);
    assert_eq!(frame[0], [-90.0; 4], "S2's slot first");
    close(frame[1][0], -12.04, 0.01, "then S3");
}

#[test]
fn m11_app_entries_take_the_maximum() {
    let entries = app_entries(&[
        StreamLevels { strip: 7, app: "zz".into(), levels: [-30.0; 4] },
        StreamLevels { strip: 4, app: "brave".into(), levels: [-10.0, -12.0, -13.0, -15.0] },
        StreamLevels { strip: 4, app: "brave".into(), levels: [-8.0, -20.0, -11.0, -30.0] },
        StreamLevels { strip: 4, app: "aa".into(), levels: [-40.0; 4] },
    ]);
    assert_eq!(
        entries,
        vec![
            AppMeter { strip: 4, app: "aa".into(), levels: [-40.0; 4] },
            AppMeter { strip: 4, app: "brave".into(), levels: [-8.0, -12.0, -11.0, -15.0] },
            AppMeter { strip: 7, app: "zz".into(), levels: [-30.0; 4] },
        ]
    );
}

#[test]
fn m12_the_counter_wraps() {
    let mut c = FrameCounter::starting_at(u32::MAX);
    assert_eq!(c.take(), u32::MAX);
    assert_eq!(c.take(), 0);
    // A discarded drain (meters re-enabled) takes a number like any other.
    let mut d = FrameCounter::starting_at(5);
    let _discarded = d.take();
    assert_eq!(d.take(), 6);
}
