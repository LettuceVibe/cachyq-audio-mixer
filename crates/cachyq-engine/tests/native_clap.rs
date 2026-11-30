//! The CLAP host (chapter 70 §2.5), tier U: the symbol table, parameter
//! events, the threads of each call, restarts and a missing bundle, against
//! the in-process fake bundle and the fake driver and clock. Runs with
//! `--features native` on Linux and in every test run on Windows.
//!
//! The rows that need LSP's own plug-ins (chapter 90 A-04 to A-13 through
//! the engine, and WIN-14's read-back) are in `native_lsp.rs`.

#![cfg(native_backend)]

mod fixtures;
mod native_rig;

use std::sync::atomic::Ordering;

use cachyq_engine::native::clap::{param_id, written_symbols, Encoding, Processing, PRIME_BLOCKS};
use cachyq_engine::native::clap_fake::{FakeClap, InstanceStats};
use cachyq_engine::native::fake::FAKE_PERIOD;
use cachyq_engine::native::graph::StageSlot;
use cachyq_engine::native::rt;
use cachyq_engine::native::seams::{AudioChange, AudioLink};
use cachyq_protocol::{BandKind, BusId, Target};
use fixtures::band;
use native_rig::{logged_count, Rig, B1, STRIP1};

fn fake_rig(fake: &FakeClap) -> Rig {
    Rig::new(|engine| Processing::with_bundle(engine, fake.bundle().expect("fake bundle")))
}

fn raw(rig: &Rig, target: Target, slot: StageSlot, symbol: &str) -> f64 {
    let handle = rig.link.handle(target, slot).unwrap_or_else(|| panic!("no {slot:?} on {target:?}"));
    let id = param_id(symbol);
    handle.read_raw().into_iter().find(|(i, _)| *i == id).unwrap_or_else(|| panic!("no {symbol}")).1
}

#[track_caller]
fn about(actual: f64, expected: f64) {
    assert!((actual - expected).abs() <= 1e-9 * expected.abs().max(1.0), "{actual} is not {expected}");
}

fn value(rig: &Rig, target: Target, slot: StageSlot, symbol: &str) -> f64 {
    let handle = rig.link.handle(target, slot).unwrap_or_else(|| panic!("no {slot:?} on {target:?}"));
    handle.read_back().into_iter().find(|(s, _)| s == symbol).unwrap_or_else(|| panic!("no {symbol}")).1
}

#[test]
fn every_strip_gets_three_stages_and_every_bus_a_limiter_with_all_keys_written() {
    let fake = FakeClap::new();
    let mut rig = fake_rig(&fake);
    let (mut strips, mut buses) = rig.reference_chain();
    let strip = Target::Strip(1);
    let b1 = Target::Bus(BusId::b(1));
    for slot in [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser] {
        assert!(rig.link.handle(strip, slot).is_some(), "{slot:?}");
        assert_eq!(fake.instances(slot).len(), 1);
    }
    assert!(rig.link.handle(b1, StageSlot::Limiter).is_some());

    // The values go as events at the start of a stage's next block, and a
    // new stage's first blocks are run on the control thread before the
    // audio thread has it: the plug-ins hold their values already.
    let gate = &fake.instances(StageSlot::Gate)[0];
    assert_eq!(gate.blocks.load(Ordering::Relaxed), PRIME_BLOCKS as u64);
    assert_eq!(gate.blocks_with_events.load(Ordering::Relaxed), 1);
    assert!((value(&rig, strip, StageSlot::Gate, "gt") - 0.01).abs() < 1e-6, "-40 dB, not the default 0.0631");
    about(value(&rig, b1, StageSlot::Limiter, "boost"), 0.0);
    rig.sys.run_periods(1);
    assert_eq!(gate.blocks.load(Ordering::Relaxed), PRIME_BLOCKS as u64 + 1, "in the strip's first block");
    assert_eq!(gate.blocks_with_events.load(Ordering::Relaxed), 1);
    assert_eq!(gate.events.load(Ordering::Relaxed), 5, "the gate's five keys in one block");
    let eq = &fake.instances(StageSlot::Equaliser)[0];
    assert_eq!(eq.events.load(Ordering::Relaxed), 41, "eight bands: 1 + 4·8 + 8 (chapter 40 §4.2)");

    // Plain values, as chapter 40 §2.2 writes them.
    assert!((value(&rig, strip, StageSlot::Gate, "gt") - 0.01).abs() < 1e-6, "-40 dB");
    assert!((value(&rig, strip, StageSlot::Gate, "at") - 20.0).abs() < 1e-6);
    about(value(&rig, strip, StageSlot::Gate, "hold"), 50.0);
    about(value(&rig, strip, StageSlot::Compressor, "cr"), 4.0);
    about(value(&rig, strip, StageSlot::Equaliser, "ft_0"), 5.0);
    about(value(&rig, strip, StageSlot::Equaliser, "ft_1"), 1.0);
    about(value(&rig, strip, StageSlot::Equaliser, "ft_3"), 3.0);
    about(value(&rig, strip, StageSlot::Equaliser, "ft_8"), 0.0);
    about(value(&rig, b1, StageSlot::Limiter, "boost"), 0.0);
    about(value(&rig, b1, StageSlot::Limiter, "alr"), 0.0);
    // What the engine never writes keeps the plug-in's default.
    assert!((raw(&rig, strip, StageSlot::Gate, "gr") - Encoding::Db.to_clap(0.0631)).abs() < 1e-9);
    assert_eq!(raw(&rig, b1, StageSlot::Limiter, "knee"), 0.0);
    // On the wire the values are in the plug-in's encoding: the threshold
    // in dB, the attack normalised, the switch as bypass.
    assert!((raw(&rig, strip, StageSlot::Gate, "gt") + 40.0).abs() < 1e-4);
    assert_eq!(raw(&rig, strip, StageSlot::Gate, "enabled"), 1.0, "off is bypass 1");
    assert!(raw(&rig, strip, StageSlot::Gate, "at") > 0.0 && raw(&rig, strip, StageSlot::Gate, "at") < 1.0);

    // A change of one stage writes all of that stage's keys, and only
    // that stage's.
    strips[0].gate.enabled = true;
    strips[0].gate.threshold_db = -6.0;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(1);
    assert_eq!(gate.events.load(Ordering::Relaxed), 10);
    assert_eq!(eq.events.load(Ordering::Relaxed), 41);
    // Values outside a parameter's range are clamped, as the Linux host
    // clamps a port (chapter 40 §2.4: `lim:rt` 50 reads back as 20).
    buses[0].limiter.release_ms = 50.0;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(1);
    about(value(&rig, b1, StageSlot::Limiter, "rt"), 20.0);
    // A mixer change that alters no parameter writes nothing.
    strips[0].gain_db = -3.0;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(1);
    assert_eq!(gate.events.load(Ordering::Relaxed), 10);
}

#[test]
fn the_stages_process_the_strip_and_bus_signal_in_place() {
    let fake = FakeClap::new();
    let mut rig = fake_rig(&fake);
    let (mut strips, mut buses) = rig.reference_chain();
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    rig.sys.run_periods(10);
    let (s, b) = rig.levels_over(50);
    native_rig::assert_peak(s[0], -6.021, 0.02, "transparent strip");
    native_rig::assert_peak(b[0], -6.021, 0.02, "transparent bus");

    // The fake gate scales by its threshold while on: −6 dB.
    strips[0].gate.enabled = true;
    strips[0].gate.threshold_db = -6.0;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    let (s, b) = rig.levels_over(50);
    native_rig::assert_peak(s[0], -12.021, 0.02, "strip after the gate");
    native_rig::assert_peak(b[0], -12.021, 0.02, "bus");

    // The fake limiter clips at its threshold while on.
    strips[0].gate.enabled = false;
    buses[0].limiter.enabled = true;
    buses[0].limiter.threshold_db = -12.0;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    let (s, b) = rig.levels_over(50);
    native_rig::assert_peak(s[0], -6.021, 0.02, "strip");
    native_rig::assert_peak(b[0], -12.0, 0.02, "bus after the limiter");

    // The equaliser follows band 0.
    buses[0].limiter.enabled = false;
    strips[0].eq.enabled = true;
    strips[0].eq.bands[0] = band(BandKind::LowShelf, 100.0, 6.0, 0.7);
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    let (s, _) = rig.levels_over(50);
    native_rig::assert_peak(s[0], -0.021, 0.02, "strip after the equaliser");
}

#[test]
fn every_call_is_made_on_its_thread() {
    let fake = FakeClap::new();
    let mut rig = fake_rig(&fake);
    let (strips, buses) = rig.reference_chain();
    rig.sys.run_periods(5);
    for slot in [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser, StageSlot::Limiter] {
        let st = &fake.instances(slot)[0];
        assert_eq!(st.lifecycle_elsewhere.load(Ordering::Relaxed), 0, "{slot:?}: lifecycle on the control thread");
        assert_eq!(st.started_on_audio_thread.load(Ordering::Relaxed), 1, "{slot:?}");
        assert_eq!(st.started_elsewhere.load(Ordering::Relaxed), 0, "{slot:?}");
        assert_eq!(st.processed_elsewhere.load(Ordering::Relaxed), 0, "{slot:?}");
        // Its audio thread was the control thread first, for the start and
        // the first blocks, and the engine's audio thread from then on.
        assert_eq!(st.started_in_a_block.load(Ordering::Relaxed), 0, "{slot:?}");
        assert_eq!(st.first_blocks_in_a_block.load(Ordering::Relaxed), 0, "{slot:?}");
        assert_eq!(st.blocks_ahead.load(Ordering::Relaxed), PRIME_BLOCKS as u64, "{slot:?}");
        assert_eq!(st.blocks.load(Ordering::Relaxed), PRIME_BLOCKS as u64 + 5, "{slot:?}");
    }
    // Removing the strip retires its stages: the audio thread stops them
    // once, and they are freed on the control thread.
    rig.mixer(&[], &buses);
    rig.sys.run_periods(2);
    rig.link.housekeeping();
    for slot in [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser] {
        let st = &fake.instances(slot)[0];
        assert!(st.destroyed.load(Ordering::Acquire), "{slot:?} destroyed");
        assert_eq!(st.lifecycle_elsewhere.load(Ordering::Relaxed), 0, "{slot:?}: destroyed on the control thread");
        assert_stopped_on_the_audio_thread(st, &format!("{slot:?}"));
    }
    let limiter = &fake.instances(StageSlot::Limiter)[0];
    assert!(!limiter.destroyed.load(Ordering::Acquire));
    assert_eq!(limiter.stopped_on_audio_thread.load(Ordering::Relaxed), 0, "the bus is still there");

    // The same for a bus that goes.
    rig.mixer(&[], &[]);
    rig.sys.run_periods(2);
    rig.link.housekeeping();
    assert!(limiter.destroyed.load(Ordering::Acquire));
    assert_eq!(limiter.lifecycle_elsewhere.load(Ordering::Relaxed), 0, "destroyed on the control thread");
    assert_stopped_on_the_audio_thread(limiter, "the limiter of a removed bus");
    drop(strips);
}

#[track_caller]
fn assert_stopped_on_the_audio_thread(st: &InstanceStats, what: &str) {
    assert_eq!(st.stopped_on_audio_thread.load(Ordering::Relaxed), 1, "{what}: stopped once, by the audio thread");
    assert_eq!(st.stopped_elsewhere.load(Ordering::Relaxed), 0, "{what}: never stopped on another thread");
}

#[test]
fn the_audio_thread_stops_every_stage_when_it_ends() {
    let fake = FakeClap::new();
    let mut rig = fake_rig(&fake);
    rig.reference_chain();
    rig.sys.run_periods(3);
    rig.link.send(AudioChange::Stop);
    let all = [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser, StageSlot::Limiter];
    for slot in all {
        assert_stopped_on_the_audio_thread(&fake.instances(slot)[0], &format!("{slot:?} at the stop"));
    }
    drop(rig);
    for slot in all {
        let st = &fake.instances(slot)[0];
        assert!(st.destroyed.load(Ordering::Acquire), "{slot:?} destroyed");
        assert_eq!(st.lifecycle_elsewhere.load(Ordering::Relaxed), 0, "{slot:?}: destroyed on the control thread");
        assert_stopped_on_the_audio_thread(st, &format!("{slot:?} after the stop"));
    }
}

#[test]
fn a_stage_the_audio_thread_never_ran_is_stopped_by_the_thread_that_started_it() {
    let fake = FakeClap::new();
    let mut rig = fake_rig(&fake);
    // The strip comes and goes before the audio thread runs a block.
    let (_, buses) = rig.reference_chain();
    rig.mixer(&[], &buses);
    rig.sys.run_periods(2);
    rig.link.housekeeping();
    for slot in [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser] {
        let st = &fake.instances(slot)[0];
        assert!(st.destroyed.load(Ordering::Acquire), "{slot:?} destroyed");
        // Started when it was primed, so stopped before it is deactivated:
        // by the control thread, as the instance's audio thread both times.
        assert_eq!(st.started_on_audio_thread.load(Ordering::Relaxed), 1, "{slot:?}");
        assert_eq!(st.blocks.load(Ordering::Relaxed), PRIME_BLOCKS as u64, "{slot:?}: no block of the engine's");
        assert_stopped_on_the_audio_thread(st, &format!("{slot:?}"));
        assert_eq!(st.started_in_a_block.load(Ordering::Relaxed), 0, "{slot:?}");
        assert_eq!(st.lifecycle_out_of_order.load(Ordering::Relaxed), 0, "{slot:?}");
        assert_eq!(st.lifecycle_elsewhere.load(Ordering::Relaxed), 0, "{slot:?}");
    }
}

#[test]
fn a_strip_added_costs_the_audio_thread_no_plugins_first_work() {
    // WIN-10 allows no late block at a strip's add. A plug-in's start and
    // its first block (every parameter taken in, every buffer used for the
    // first time) are its expensive moments: here each takes two and a half
    // periods of whichever thread does it. The engine's audio thread must
    // never be that thread, for a new strip's stages or a restarted one.
    let fake = FakeClap::new();
    let mut rig = fake_rig(&fake);
    let (strips, buses) = rig.reference_chain();
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    rig.sys.run_periods(20);
    let probe = rig.link.graph().probe();
    let sys = rig.sys.clone();
    fake.first_work(move || {
        if rt::on_realtime_thread() {
            sys.advance_clock(5 * FAKE_PERIOD / 2);
        }
    });

    let mut with = strips.clone();
    with.push(native_rig::routed(fixtures::virtual_strip(7, "Virtual 6"), &[BusId::b(1)]));
    with[1].gate.enabled = true;
    for cycle in 0..10u64 {
        rig.mixer(&with, &buses);
        // The new strip's stages run from its first block on.
        rig.sys.run_periods(1);
        for slot in [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser] {
            let newest = fake.instances(slot).pop().unwrap();
            assert_eq!(newest.blocks.load(Ordering::Relaxed), PRIME_BLOCKS as u64 + 1, "cycle {cycle}: {slot:?}");
        }
        rig.sys.run_periods(1 + cycle % 3);
        if cycle == 4 {
            // A restart is an activation, and a first block, once more.
            fake.ask_restart(StageSlot::Equaliser);
            for _ in 0..3 {
                rig.link.housekeeping();
                rig.sys.run_periods(2);
            }
            let eq = fake.instances(StageSlot::Equaliser).pop().unwrap();
            assert_eq!(eq.activations.load(Ordering::Relaxed), 2, "restarted");
        }
        rig.mixer(&strips, &buses);
        rig.sys.run_periods(1 + cycle % 4);
        rig.link.housekeeping();
    }

    assert_eq!(probe.long_work().0, 0, "no block's work took longer than a period");
    assert_eq!((probe.late_blocks(), probe.skipped_blocks()), (0, 0));
    for slot in [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser] {
        let all = fake.instances(slot);
        assert_eq!(all.len(), 11, "{slot:?}: strip 1's and ten of strip 7's");
        for st in &all {
            assert_eq!(st.started_in_a_block.load(Ordering::Relaxed), 0, "{slot:?}: started by the engine's audio thread");
            assert_eq!(st.first_blocks_in_a_block.load(Ordering::Relaxed), 0, "{slot:?}: first block on the engine's audio thread");
            assert_eq!(st.started_elsewhere.load(Ordering::Relaxed), 0, "{slot:?}");
            assert_eq!(st.processed_elsewhere.load(Ordering::Relaxed), 0, "{slot:?}");
            assert_eq!(st.stopped_elsewhere.load(Ordering::Relaxed), 0, "{slot:?}");
            assert_eq!(st.lifecycle_out_of_order.load(Ordering::Relaxed), 0, "{slot:?}");
        }
    }
}

#[test]
fn the_test_switches_bring_back_the_unprimed_add_and_time_its_blocks() {
    // For measuring on the test machine what a strip's add costs the audio
    // thread, part by part, with priming and without: CACHYQ_TEST_NO_PRIME
    // and CACHYQ_TEST_BLOCK_TIMES, set here by hand.
    let fake = FakeClap::new();
    let mut rig = Rig::new(|mut engine| {
        engine.set_block_times(true);
        let mut link = Processing::with_bundle(engine, fake.bundle().expect("fake bundle"));
        link.set_priming(false);
        link
    });
    let (strips, buses) = rig.reference_chain();
    rig.sys.run_periods(20);
    let first = rig.link.graph_mut().take_block_times();
    assert_eq!((first[0].nth, first[0].since_change, first[0].strips_before), (0, 0, 0), "the thread's first block");
    assert!(first[0].plans >= 1);
    // On the fake counter a block takes no time, so none is the longest.
    assert!(first.iter().all(|t| t.since_change <= 3), "nothing else is kept: {first:?}");

    // Each start and each first block takes two and a half periods.
    let sys = rig.sys.clone();
    fake.first_work(move || {
        if rt::on_realtime_thread() {
            sys.advance_clock(5 * FAKE_PERIOD / 2);
        }
    });
    let mut with = strips.clone();
    with.push(native_rig::routed(fixtures::virtual_strip(7, "Virtual 6"), &[BusId::b(1)]));
    rig.mixer(&with, &buses);
    rig.sys.run_periods(30);

    for slot in [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser] {
        let newest = fake.instances(slot).pop().unwrap();
        assert_eq!(newest.started_in_a_block.load(Ordering::Relaxed), 1, "{slot:?}: as before priming");
        assert_eq!(newest.first_blocks_in_a_block.load(Ordering::Relaxed), 1, "{slot:?}");
        assert_eq!(newest.blocks_ahead.load(Ordering::Relaxed), 0, "{slot:?}");
    }
    assert!(rig.link.graph().probe().long_work().0 >= 1, "the add's block ran long");
    let times = rig.link.graph_mut().take_block_times();
    let add = times.iter().find(|t| t.plans == 1).expect("the block that took the plan");
    assert_eq!((add.since_change, add.strips_before, add.strips_after), (0, 1, 2));
    // The three swaps come after the plan: with it, or in the next block.
    let swaps = times.iter().find(|t| t.stage_swaps > 0).expect("the block that took the swaps");
    assert_eq!(times.iter().map(|t| t.stage_swaps).sum::<u32>(), 3);
    assert!(swaps.longest && swaps.strip_stages >= 15 * FAKE_PERIOD, "three starts and three first blocks: {swaps:?}");
    assert!(swaps.total >= swaps.strip_stages + swaps.changes + swaps.sources + swaps.mixing);
    assert!(swaps.dearest.iter().all(|call| call.2 >= 5 * FAKE_PERIOD), "{:?}", swaps.dearest);
    assert_eq!(swaps.on_processor, -1, "no cycle count off Windows");
    let after: Vec<u32> = times.iter().skip_while(|t| t.stage_swaps == 0).skip(1).map(|t| t.since_change).collect();
    assert_eq!(after, [1, 2, 3], "the three blocks after the change, and no more");

    // The control thread logs each timed block and each stage's first work.
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(5);
    rig.mixer(&with, &buses);
    rig.sys.run_periods(5);
    rig.link.housekeeping();
    assert!(logged_count("block times: block ") >= 4);
    assert!(logged_count("was started in ") >= 3 && logged_count("ms, on the audio thread") >= 3);
}

#[test]
fn a_wake_up_late_within_its_own_period_gets_a_line() {
    // Nothing is skipped for it, but a capture endpoint's reader may have
    // been at the block's frames first: a lone glitch there needs a line
    // of the app's beside it.
    let fake = FakeClap::new();
    let mut rig = fake_rig(&fake);
    rig.reference_chain();
    rig.sys.run_periods(5);
    let line = "woke more than half a period late, yet in its own period, 1 time(s) (the last time 7.5 ms";
    let said = logged_count(line);
    let probe = rig.link.graph().probe();
    let blocks = probe.blocks();
    rig.link.stall_once(3 * FAKE_PERIOD / 4);
    rig.sys.run_periods(1);
    assert_eq!(probe.blocks(), blocks, "still standing");
    rig.sys.run_until(rig.sys.clock_now() + 3 * FAKE_PERIOD / 4);
    assert_eq!((probe.blocks(), probe.near_late_wakes(), probe.late_blocks()), (blocks + 1, 1, 0));
    rig.link.housekeeping();
    assert_eq!(logged_count(line), said + 1);
}

#[test]
fn a_restart_request_reactivates_the_same_instance_with_its_values() {
    // CLAP's restart is a deactivate and an activate of the same instance
    // (chapter 70 §2.5). A fresh instance in its place would ask again:
    // LSP's limiter does, every time, and never settles.
    let fake = FakeClap::new();
    let mut rig = fake_rig(&fake);
    let (mut strips, buses) = rig.reference_chain();
    strips[0].comp.enabled = true;
    strips[0].comp.ratio = 7.5;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    fake.ask_callback(StageSlot::Compressor);
    fake.ask_restart(StageSlot::Compressor);
    rig.link.housekeeping();
    let one = &fake.instances(StageSlot::Compressor)[0];
    assert_eq!(one.main_thread_callbacks.load(Ordering::Relaxed), 1, "the callback, on the main thread");
    // Out of its slot: the audio thread stops it at the next block.
    rig.sys.run_periods(2);
    rig.link.housekeeping();
    rig.sys.run_periods(2);
    rig.link.housekeeping();
    rig.sys.run_periods(2);
    assert_eq!(fake.instances(StageSlot::Compressor).len(), 1, "no second instance");
    assert!(!one.destroyed.load(Ordering::Acquire));
    assert_eq!(one.stopped_on_audio_thread.load(Ordering::Relaxed), 1, "stopped by the audio thread");
    assert_eq!(one.stopped_elsewhere.load(Ordering::Relaxed), 0);
    assert_eq!(one.deactivations.load(Ordering::Relaxed), 1);
    assert_eq!(one.activations.load(Ordering::Relaxed), 2);
    assert_eq!(one.started_on_audio_thread.load(Ordering::Relaxed), 2, "running again");
    assert_eq!(one.lifecycle_out_of_order.load(Ordering::Relaxed), 0);
    assert_eq!(one.lifecycle_elsewhere.load(Ordering::Relaxed), 0);
    about(value(&rig, Target::Strip(1), StageSlot::Compressor, "cr"), 7.5);
    about(value(&rig, Target::Strip(1), StageSlot::Compressor, "enabled"), 1.0);
    // A write after the restart reaches it.
    strips[0].comp.ratio = 3.0;
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    about(value(&rig, Target::Strip(1), StageSlot::Compressor, "cr"), 3.0);
    // The other stages are untouched.
    assert_eq!(fake.instances(StageSlot::Gate).len(), 1);
}

#[test]
fn a_stage_out_for_a_restart_when_its_strip_goes_is_destroyed() {
    let fake = FakeClap::new();
    let mut rig = fake_rig(&fake);
    let (strips, buses) = rig.reference_chain();
    rig.mixer(&strips, &buses);
    rig.sys.run_periods(2);
    fake.ask_restart(StageSlot::Compressor);
    rig.link.housekeeping();
    // The strip goes before the instance is back.
    rig.mixer(&[], &buses);
    for _ in 0..3 {
        rig.sys.run_periods(2);
        rig.link.housekeeping();
    }
    let one = &fake.instances(StageSlot::Compressor)[0];
    assert!(one.destroyed.load(Ordering::Acquire), "left over");
    assert_eq!(one.stopped_elsewhere.load(Ordering::Relaxed), 0);
    assert_eq!(one.lifecycle_elsewhere.load(Ordering::Relaxed), 0);
    assert_eq!(one.lifecycle_out_of_order.load(Ordering::Relaxed), 0);
}

#[test]
fn stage_swaps_lost_with_a_dead_audio_thread_are_made_again() {
    // W3's revive restarts a dead audio thread with the same channels and
    // stages, but a stage swap still queued for the dead thread is lost:
    // the slot would keep its old stage while the host's handle points at
    // the new one. After a revive every live plug-in stage is put in afresh.
    struct Bomb(bool);
    impl cachyq_engine::native::graph::Stage for Bomb {
        fn process(&mut self, _: &mut [f32], _: &mut [f32]) {
            if !std::mem::replace(&mut self.0, true) {
                cachyq_engine::native::rt::mark_realtime(false);
                panic!("a stage went wrong (this panic is the test's)");
            }
        }
    }
    let fake = FakeClap::new();
    let mut rig = fake_rig(&fake);
    let (mut strips, buses) = rig.reference_chain();
    rig.sys.run_periods(3);
    let probe = rig.link.graph().probe();
    assert!(rig.link.graph_mut().set_stage(Target::Strip(1), StageSlot::Gate, Some(Box::new(Bomb(false)))));
    let began = std::time::Instant::now();
    while !probe.ended() {
        rig.sys.advance_clock(cachyq_engine::native::fake::FAKE_PERIOD);
        assert!(began.elapsed() < std::time::Duration::from_secs(10), "the thread did not die");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    // While the thread is dead a second strip gets its stages, and strip
    // 1's gate is still the swap that went into the dead thread's queue.
    strips.push(native_rig::routed(fixtures::virtual_strip(2, "Music"), &[BusId::b(1)]));
    rig.mixer(&strips, &buses);
    rig.link.housekeeping();
    assert!(!probe.ended(), "started again");
    rig.sys.await_waiters(1);
    // Strip 2's first stages went into its channel with the mixer change;
    // the audio thread swaps them for the ones put in afresh, and they are
    // freed once they are back.
    rig.sys.run_periods(2);
    rig.link.housekeeping();
    let running = |fake: &FakeClap| -> Vec<u64> {
        fake.instances(StageSlot::Gate)
            .iter()
            .filter(|i| !i.destroyed.load(Ordering::Acquire))
            .map(|i| i.blocks.load(Ordering::Acquire))
            .collect()
    };
    let before = running(&fake);
    rig.sys.run_periods(5);
    let after = running(&fake);
    let grew = before.iter().zip(&after).filter(|(b, a)| a > b).count();
    assert_eq!(grew, 2, "both strips' gates run again: {before:?} → {after:?}");
    assert_eq!(after.len(), 2, "no other gate is alive: {after:?}");
    assert!(logged_count("the audio thread was started again") >= 1);
}

#[test]
fn a_plugin_whose_range_does_not_fit_its_encoding_is_refused_once() {
    // WIN-26: another LSP build carrying the gate's attack in milliseconds
    // instead of 0 … 1 would get wrong values; the stage is refused.
    let fake = FakeClap::new();
    fake.change_range(StageSlot::Gate, "at", 0.0, 2000.0);
    let mut rig = fake_rig(&fake);
    let (mut strips, buses) = rig.reference_chain();
    assert!(rig.link.handle(Target::Strip(1), StageSlot::Gate).is_none());
    assert!(rig.link.handle(Target::Strip(1), StageSlot::Compressor).is_some());
    let line = "in.lsp-plug.gate_stereo: these parameters are not carried as expected: at (0 … 2000)";
    assert_eq!(logged_count(line), 1);
    strips.push(native_rig::routed(fixtures::virtual_strip(2, "Music"), &[BusId::b(1)]));
    rig.mixer(&strips, &buses);
    assert!(rig.link.handle(Target::Strip(2), StageSlot::Gate).is_none());
    assert_eq!(logged_count(line), 1, "logged once");
}

#[test]
fn a_plugin_lacking_a_written_symbol_is_refused_and_passes_audio_through() {
    let fake = FakeClap::new();
    fake.leave_out(StageSlot::Compressor, "mk");
    let mut rig = fake_rig(&fake);
    let (mut strips, mut buses) = rig.reference_chain();
    assert!(rig.link.handle(Target::Strip(1), StageSlot::Compressor).is_none());
    assert!(rig.link.handle(Target::Strip(1), StageSlot::Gate).is_some());
    assert!(fake.instances(StageSlot::Compressor).iter().all(|i| i.destroyed.load(Ordering::Acquire)));
    assert_eq!(logged_count("in.lsp-plug.compressor_stereo: its parameters lack mk"), 1);

    // A second strip does not try again, nor log again.
    strips.push(native_rig::routed(fixtures::virtual_strip(2, "Music"), &[BusId::b(1)]));
    strips[0].comp.enabled = true;
    strips[0].comp.makeup_db = 12.0;
    rig.mixer(&strips, &buses);
    assert_eq!(logged_count("in.lsp-plug.compressor_stereo: its parameters lack mk"), 1);
    assert!(rig.link.handle(Target::Strip(2), StageSlot::Gate).is_some());

    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    rig.sys.run_periods(5);
    let (s, _) = rig.levels_over(50);
    native_rig::assert_peak(s[0], -6.021, 0.02, "no compressor: unchanged");
    buses.clear();
}

#[test]
fn a_missing_bundle_passes_audio_through_with_one_error_line() {
    // A full path on every platform ("/nonexistent/..." has no drive on
    // Windows, where it is refused as not a full path instead).
    let path = std::env::temp_dir().join("cachyq-test-no-such-dir").join("lsp-plugins.clap");
    assert!(path.is_absolute() && !path.exists());
    let mut rig = Rig::new(|engine| Processing::new(engine, Some(path.clone())));
    let (mut strips, buses) = rig.reference_chain();
    strips[0].gate.enabled = true;
    strips[0].gate.threshold_db = -6.0;
    rig.mixer(&strips, &buses);
    assert!(rig.link.handle(Target::Strip(1), StageSlot::Gate).is_none());
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    assert!(rig.sys.record(B1));
    rig.sys.run_periods(10);
    let (s, b) = rig.levels_over(50);
    native_rig::assert_peak(s[0], -6.021, 0.02, "strip 1 unchanged");
    native_rig::assert_peak(b[0], -6.021, 0.02, "B1 unchanged");
    assert_eq!(logged_count(&format!("{} is missing", path.display())), 1);
}

#[test]
fn the_audio_thread_allocates_nothing_while_parameters_change() {
    let fake = FakeClap::new();
    let mut rig = fake_rig(&fake);
    let (mut strips, buses) = rig.reference_chain();
    assert!(rig.sys.play_sine(STRIP1, 1000.0, 0.5));
    for i in 0..40 {
        strips[0].gate.threshold_db = -40.0 + f64::from(i);
        strips[0].eq.enabled = i % 2 == 0;
        rig.mixer(&strips, &buses);
        rig.sys.run_periods(1);
    }
    // The rig's drop checks the counting allocator.
    assert!(fake.instances(StageSlot::Equaliser)[0].events.load(Ordering::Relaxed) >= 41 * 40);
}

#[test]
fn parameter_ids_are_lsps_hash_of_the_port_name() {
    // Ids read from LSP's CLAP build (lsp-plugins 1.2.37, gate_stereo).
    assert_eq!(param_id("at"), 1_494_745_332);
    assert_eq!(param_id("gt"), 1_520_180_724);
    assert_eq!(param_id("gr"), 1_520_108_402);
    assert_eq!(param_id("hold"), 28_332_920);
    assert_eq!(param_id("enabled"), 490_312_032, "LV2's enabled is the bypass port");
}

#[test]
fn plain_values_are_encoded_as_lsps_clap_build_carries_them() {
    let gate = |s| Encoding::of(StageSlot::Gate, s).unwrap();
    // Defaults read from the bundle against their LV2 values.
    assert!((gate("gt").to_clap(0.0631) + 24.0).abs() < 0.01);
    // LSP computes in single precision: agreement to 1e-5 of the scale.
    assert!((gate("at").to_clap(20.0) - 0.726_070_1).abs() < 1e-5);
    assert!((gate("rt").to_clap(100.0) - 0.779_328_2).abs() < 1e-5);
    let comp = |s| Encoding::of(StageSlot::Compressor, s).unwrap();
    assert!((comp("cr").to_clap(4.0) - std::f64::consts::LOG10_2).abs() < 1e-5, "ln 4 / ln 100");
    let lim = |s| Encoding::of(StageSlot::Limiter, s).unwrap();
    assert!((lim("rt").to_clap(5.0) - 0.683_640_8).abs() < 1e-5);
    assert_eq!(lim("rt").to_clap(50.0), 1.0, "beyond the range: the top");
    let eq = |s| Encoding::of(StageSlot::Equaliser, s).unwrap();
    assert!((eq("f_0").to_clap(16.0) - 0.060_386_75).abs() < 1e-5);
    assert!((eq("f_15").to_clap(16_000.0) - (1600f64.ln() / 2400f64.ln())).abs() < 1e-9);
    assert_eq!(eq("ft_3").to_clap(3.0), 3.0);
    assert_eq!(gate("enabled").to_clap(1.0), 0.0);
    // And back.
    for (e, v) in [(gate("gt"), 0.01), (gate("at"), 1.0), (gate("hold"), 50.0), (comp("cr"), 7.5), (eq("q_2"), 0.7)] {
        assert!((e.from_clap(e.to_clap(v)) - v).abs() < 1e-9 * v.max(1.0), "{e:?} {v}");
    }
    assert_eq!(gate("at").from_clap(gate("at").to_clap(0.0)), 0.0);
}

#[test]
fn the_written_symbols_are_those_of_chapter_40() {
    assert_eq!(written_symbols(StageSlot::Gate), ["enabled", "gt", "at", "rt", "hold"]);
    assert_eq!(written_symbols(StageSlot::Compressor), ["enabled", "al", "cr", "at", "rt", "mk"]);
    assert_eq!(written_symbols(StageSlot::Limiter), ["enabled", "th", "rt", "boost", "alr"]);
    let eq = written_symbols(StageSlot::Equaliser);
    assert_eq!(eq.len(), 65);
    assert_eq!(&eq[..5], ["enabled", "ft_0", "f_0", "g_0", "q_0"]);
    assert_eq!(eq[64], "q_15");
}
