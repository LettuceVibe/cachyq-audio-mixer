//! The rack's column order, through the real engine: a dragged arrangement is
//! saved with the profile, survives an engine restart, follows profile switches
//! and drops strips that are removed. Run against the private PipeWire daemon
//! like the audio tests (`make test-audio`); nothing here touches the user's
//! real audio session or `~/.config/cachyq-audio-mixer`.

mod common;

use common::*;
use cachyq_engine::engine;
use cachyq_protocol::{EngineCommand, RackGroup, RackOrder, StripKind};

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn rack_order_is_saved_restored_pruned_and_follows_profiles() {
    fresh_config();

    // ---- first run: build the default mixer and rearrange it -----------------
    let first = engine::spawn();
    let state = wait_for(&first, "the default mixer", |s| !s.strips.is_empty() && !s.buses.is_empty());
    assert_eq!(state.order, RackOrder::default(), "a fresh profile has the default arrangement");
    let strip_ids: Vec<u32> = state.strips.iter().map(|s| s.id).collect();
    assert!(strip_ids.len() >= 2, "the default mixer has several strips: {strip_ids:?}");

    // Minimize the strip that is removed further down (it must leave the folded
    // list with its slot), one that stays, and a bus.
    let removed = *strip_ids.iter().max().unwrap();
    let stays_folded = *strip_ids.iter().min().unwrap();
    let wanted = RackOrder {
        groups: vec![RackGroup::Buses, RackGroup::Hardware, RackGroup::Virtual],
        strips: strip_ids.iter().rev().copied().collect(),
        buses: state.buses.iter().rev().map(|b| b.id).collect(),
        folded_strips: vec![removed, stays_folded],
        folded_buses: vec![state.buses[0].id],
    };
    send(&first, EngineCommand::SetOrder { order: wanted.clone() });
    let state = wait_for(&first, "the new order", |s| s.order == wanted);
    // Rearranging the rack must not touch what the meter frame and the System
    // strip depend on: the engine's own order.
    assert_eq!(state.strips.iter().map(|s| s.id).collect::<Vec<_>>(), strip_ids);

    // It reaches the profile file at once, not after the 5 s debounce.
    let saved = eventually("SetOrder to be written through", || {
        cachyq_engine::persist::load_profile("Default").filter(|p| p.order == wanted)
    });
    assert_eq!(saved.order, wanted);
    stop(first);

    // ---- second run: the arrangement comes back from disk --------------------
    let second = engine::spawn();
    let state = wait_for(&second, "the restored mixer", |s| !s.strips.is_empty());
    assert_eq!(state.order, wanted, "the saved arrangement is restored on startup");

    assert_eq!(state.order.folded_strips, wanted.folded_strips, "minimized columns are restored too");
    assert_eq!(state.order.folded_buses, wanted.folded_buses);

    // Removing a strip takes it out of the order, and a strip added afterwards —
    // which reuses the freed id — lands last rather than in the old slot, and
    // starts out unfolded.
    send(&second, EngineCommand::RemoveStrip { strip: removed });
    let state = wait_for(&second, "the strip's removal", |s| s.strips.iter().all(|x| x.id != removed));
    assert!(!state.order.strips.contains(&removed), "removed strips leave the order: {:?}", state.order);
    assert_eq!(state.order.folded_strips, [stays_folded], "…and stop being minimized: {:?}", state.order);
    let kept = state.order.strips.clone();
    assert_eq!(kept.len(), strip_ids.len() - 1);

    send(&second, EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false });
    let state = wait_for(&second, "the new strip", |s| s.strips.len() == strip_ids.len());
    let added = state.strips.iter().map(|s| s.id).filter(|id| !kept.contains(id)).collect::<Vec<_>>();
    assert_eq!(added.len(), 1, "exactly one strip is new");
    assert!(!state.order.strips.contains(&added[0]), "a new strip is not in the saved order, so it lands last");
    assert!(!state.order.folded_strips.contains(&added[0]), "a new strip that reuses a freed id starts unfolded");
    assert_eq!(state.order.strips, kept, "the others keep their places");

    // A profile of its own starts with the default arrangement…
    send(&second, EngineCommand::NewProfile { name: "Fresh".into(), mini: false });
    let state = wait_for(&second, "the new profile", |s| s.profile_name == "Fresh" && !s.strips.is_empty());
    assert_eq!(state.order, RackOrder::default(), "a new profile starts unarranged, nothing minimized");

    // …the old one keeps its arrangement, and loading it brings it back.
    send(&second, EngineCommand::LoadProfile { name: "Default".into() });
    let state = wait_for(&second, "the first profile again", |s| s.profile_name == "Default" && !s.strips.is_empty());
    assert_eq!(state.order.groups, wanted.groups);
    assert_eq!(state.order.strips, kept);
    assert_eq!(state.order.buses, wanted.buses);
    assert_eq!(state.order.folded_strips, [stays_folded]);
    assert_eq!(state.order.folded_buses, wanted.folded_buses);
    stop(second);
}
