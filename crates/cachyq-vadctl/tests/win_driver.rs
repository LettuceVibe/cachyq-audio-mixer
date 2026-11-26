//! WIN-03's control-interface part against the installed driver. Runs only
//! on the test machine: `CACHYQ_TEST_DRIVER=1 cargo test -p cachyq-vadctl
//! -- --ignored --test-threads=1`. The control handle opens once, so these
//! never run side by side.
#![cfg(windows)]

use cachyq_vadctl::checks::{self, Report};
use cachyq_vad_contract::{self as contract, EndpointKind};
use cachyq_vadctl::audio;
use cachyq_vadctl::control::{create_in, qpc, qpc_frequency, Control};
use cachyq_vadctl::engine::{self, Feed, Stall};
use cachyq_vadctl::latency::{decibels, impulses};
use std::time::Duration;

fn guard() {
    cachyq_vadctl::require_test_machine().expect("the test-machine guard");
}

#[test]
#[ignore = "needs the installed driver"]
fn win_03_the_control_interface_refuses_what_it_must() {
    guard();
    let mut report = Report::new();
    checks::control_interface(&mut report);
    assert_eq!(report.failed, 0, "{} control-interface checks failed", report.failed);
    assert!(report.passed > 40);
}

#[test]
#[ignore = "needs the installed driver"]
fn win_03_the_endpoint_limit_holds() {
    guard();
    let mut report = Report::new();
    checks::endpoint_limit(&mut report);
    assert_eq!(report.failed, 0);
}


fn opened() -> Control {
    assert!(audio::someone_is_logged_on(), "nobody is logged on at the desktop: Windows would pass only silence");
    let control = Control::open().expect("the control device opens");
    control.hello(contract::CONTRACT_VERSION, qpc() + qpc_frequency() / 10).expect("Hello");
    control
}

fn active_id(name: &str) -> String {
    audio::wait_active(name, Duration::from_secs(10)).unwrap_or_else(|| panic!("{name} is not active within 10 s"));
    audio::find_active(name).unwrap().unwrap().0.id
}

/// WIN-04, the driver's side: a rename is a removal and a creation with the
/// same key, and Windows must list the new name under the same endpoint id.
#[test]
#[ignore = "needs the installed driver"]
fn win_04_a_recreated_key_keeps_its_endpoint_id_and_shows_its_new_name() {
    guard();
    let control = opened();
    let key = "cachyq.test.rename";
    let first = checks::create_when_free(&control, &create_in(EndpointKind::Render, key, "Test Music"), Duration::from_secs(5)).unwrap();
    let id = active_id("CachyQ (Test Music)");
    control.remove(first).unwrap();
    assert!(audio::wait_inactive("CachyQ (Test Music)", Duration::from_secs(1)).is_some(), "still active 1 s after its removal");
    for round in 0..3 {
        let name = format!("Test Tunes {round}");
        let n = checks::create_when_free(&control, &create_in(EndpointKind::Render, key, &name), Duration::from_secs(5)).unwrap();
        assert_eq!(active_id(&format!("CachyQ ({name})")), id, "the endpoint id changed in round {round}");
        control.remove(n).unwrap();
        assert!(checks::wait_removed(&control, n, Duration::from_secs(1)).is_some());
    }
}

/// WIN-07, the driver's side: the engine stands still for 200 ms while a
/// program plays and another records.
#[test]
#[ignore = "needs the installed driver"]
fn win_07_a_stalled_engine_costs_silence_and_one_free_run() {
    guard();
    let control = opened();
    let strip = checks::create_when_free(&control, &create_in(EndpointKind::Render, "cachyq.test.stall.in", "Test Stall In"), Duration::from_secs(5)).unwrap();
    let bus = checks::create_when_free(&control, &create_in(EndpointKind::Capture, "cachyq.test.stall.out", "Test Stall Out"), Duration::from_secs(5)).unwrap();
    let strip_block = control.map(strip).unwrap().address as usize;
    let bus_block = control.map(bus).unwrap().address as usize;
    active_id("CachyQ (Test Stall In)");
    active_id("CachyQ (Test Stall Out)");

    // The stand-in runs both endpoints for 7 s and stops for 200 ms after 4 s.
    let stall = || Some(Stall { at_ms: 4000, for_ms: 200 });
    let render_engine = std::thread::spawn(move || unsafe { engine::run(strip_block, EndpointKind::Render, 7000, stall()) });
    let capture_engine = std::thread::spawn(move || unsafe { engine::run(bus_block, EndpointKind::Capture, 7000, stall()) });
    std::thread::sleep(Duration::from_millis(500));
    let player = std::thread::spawn(|| {
        let (_, device) = audio::find_active("CachyQ (Test Stall In)").unwrap().unwrap();
        audio::play(&device, Duration::from_millis(5500), 0.5).unwrap()
    });
    // The recorder starts once the capture stream's own start-up is over.
    std::thread::sleep(Duration::from_millis(1500));
    let recorder = std::thread::spawn(|| {
        let (_, device) = audio::find_active("CachyQ (Test Stall Out)").unwrap().unwrap();
        (audio::record(&device, Duration::from_millis(600)).unwrap(), audio::record(&device, Duration::from_millis(3000)).unwrap())
    });
    let played = player.join().unwrap();
    let (_, recorded) = recorder.join().unwrap();
    let rendered = render_engine.join().unwrap();
    capture_engine.join().unwrap();

    assert_eq!(played.ended_with, None, "the player's stream failed");
    assert!(played.frames > 5 * 48_000, "the player stalled: {played:?}");
    assert!((rendered.render_peak - 0.5).abs() < 0.01, "the engine did not read the played tone: {}", rendered.render_peak);
    let strip_status = control.status(strip).unwrap();
    // Exactly one free run for the stall that was asked for; the stand-in is
    // an ordinary thread, so any stall of its own is counted and allowed for.
    assert_eq!(strip_status.counters.free_runs, 1 + rendered.own_stalls, "{strip_status:?}, {} own stalls", rendered.own_stalls);
    // 200 ms and two periods, in frames.
    assert!(recorded.longest_silence <= 9600 + 960, "silent for {} frames", recorded.longest_silence);
    assert!(recorded.peak > 0.3, "no tone came back: {recorded:?}");
    control.remove_all().unwrap();
}

/// WIN-03's clause on exclusive mode, the driver's side: a program's
/// exclusive-mode open is refused, and the driver carries on (chapter 70
/// UNKNOWN 12: the endpoints serve shared mode only, a known limit).
#[test]
#[ignore = "needs the installed driver"]
fn win_03_an_exclusive_mode_open_is_refused_and_nothing_breaks() {
    guard();
    let control = opened();
    let strip = checks::create_when_free(&control, &create_in(EndpointKind::Render, "cachyq.test.exclusive", "Test Exclusive"), Duration::from_secs(5)).unwrap();
    active_id("CachyQ (Test Exclusive)");
    let (_, device) = audio::find_active("CachyQ (Test Exclusive)").unwrap().unwrap();
    let opened_exclusively = audio::try_exclusive(&device);
    assert!(opened_exclusively.is_err(), "an exclusive-mode stream ran on a shared-only endpoint");
    // The endpoint is still there and still plays in shared mode.
    let status = control.status(strip).unwrap();
    assert_eq!(status.removed, 0, "{status:?}");
    let (_, device) = audio::find_active("CachyQ (Test Exclusive)").unwrap().unwrap();
    let played = audio::play(&device, Duration::from_millis(1500), 0.5).unwrap();
    assert_eq!(played.ended_with, None, "{played:?}");
    assert!(played.frames > 48_000, "{played:?}");
    control.remove_all().unwrap();
}

/// WIN-32, the driver's side: Windows processes nothing on a capture
/// endpoint. A default-mode recorder gets what a raw-mode one gets: the
/// engine's samples, at their level and in their place (chapter 70 §1.6,
/// owner decision 2026-11-26). Two endpoints, as B1 and B2.
#[test]
#[ignore = "needs the installed driver"]
fn win_32_a_default_mode_recorder_gets_the_engines_samples_unchanged() {
    guard();
    let control = opened();
    for (key, label) in [("cachyq.test.plain1", "Test Plain 1"), ("cachyq.test.plain2", "Test Plain 2")] {
        let name = format!("CachyQ ({label})");
        let bus = checks::create_when_free(&control, &create_in(EndpointKind::Capture, key, label), Duration::from_secs(5)).unwrap();
        let block = control.map(bus).unwrap().address as usize;
        active_id(&name);
        let device = || audio::find_active(&name).unwrap().unwrap().1;

        let on: Vec<_> = audio::effects(&device()).unwrap().into_iter().filter(|(_, on, _)| *on).collect();
        assert!(on.is_empty(), "{name}: Windows lists effects that are on: {on:?}");

        // Each recorder runs for 2.5 s and is judged after its first 500 ms.
        let record = |feed: Feed| {
            let fed = std::thread::spawn(move || unsafe { engine::run_feeding(block, EndpointKind::Capture, 7000, None, feed) });
            std::thread::sleep(Duration::from_millis(500));
            let default = audio::record_samples(&device(), Duration::from_millis(2500), false).unwrap();
            let raw = audio::record_samples(&device(), Duration::from_millis(2500), true).unwrap();
            fed.join().unwrap();
            assert!(default.len() > 96_000 && raw.len() > 96_000, "{name}: short recordings, {} and {} frames", default.len(), raw.len());
            (default[24_000..].to_vec(), raw[24_000..].to_vec())
        };
        let peak = |samples: &[f32]| samples.iter().fold(0.0f32, |p, s| p.max(s.abs()));

        let (default, raw) = record(Feed::Tone);
        assert!(decibels(peak(&raw), 0.5).abs() <= 0.1, "{name}: the raw recorder's tone peaks at {}", peak(&raw));
        assert!(decibels(peak(&default), peak(&raw)).abs() <= 0.1, "{name}: tone at {} in default mode, {} raw", peak(&default), peak(&raw));

        // An impulse every quarter of a second, at the same stream frames
        // for both recorders: its place in a recording, within that quarter,
        // is the delay on the way.
        const EVERY: usize = 12_000;
        let (default, raw) = record(Feed::Impulses { every: EVERY as u64 });
        let (default, raw) = (impulses(&default, 0.005), impulses(&raw, 0.005));
        assert!(default.len() >= 6 && raw.len() >= 6, "{name}: {} impulses in default mode, {} raw", default.len(), raw.len());
        for (frame, height) in default.iter().chain(&raw) {
            assert!(decibels(*height, 0.5).abs() <= 0.1, "{name}: an impulse of {height} at frame {frame}");
        }
        let place = |found: &[(usize, f32)]| {
            let first = found[0].0 % EVERY;
            assert!(found.iter().all(|(frame, _)| frame % EVERY == first), "{name}: the impulses are not {EVERY} frames apart: {found:?}");
            first as i64
        };
        // 24 000 frames were cut from both, a multiple of the spacing.
        let later = (place(&default) - place(&raw)).rem_euclid(EVERY as i64);
        let later = later.min(EVERY as i64 - later);
        assert!(later <= 48, "{name}: default mode is {later} frames from raw mode");
        control.remove(bus).unwrap();
    }
    control.remove_all().unwrap();
}
