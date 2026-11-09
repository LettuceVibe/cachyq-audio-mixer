//! Renaming profiles through the real engine: one that is not open and the one
//! that is, which must stay open under its new name and be what the next launch
//! opens. Run against the private PipeWire daemon like the audio tests
//! (`make test-audio`); nothing here touches the user's real audio session or
//! `~/.config/cachyq-audio-mixer`.

mod common;

use common::*;
use cachyq_engine::engine;
use cachyq_protocol::{AppState, EngineCommand};

fn names(state: &AppState) -> Vec<&str> {
    state.profiles.iter().map(String::as_str).collect()
}

#[test]
#[ignore = "needs the private PipeWire daemon: make test-audio"]
fn profiles_are_renamed_open_or_not_and_the_open_one_survives_a_restart() {
    fresh_config();

    let first = engine::spawn();
    let state = wait_for(&first, "the default mixer", |s| !s.strips.is_empty());
    assert_eq!(state.profile_name, "Default");

    // Two profiles: "Default" (closed once we switch away) and "Other" (open).
    send(&first, EngineCommand::SaveProfileAs { name: "Other".into() });
    let state = wait_for(&first, "the second profile", |s| s.profile_name == "Other" && s.profiles.len() == 2);
    assert_eq!(names(&state), ["Default", "Other"]);

    // A profile that is not open is renamed without disturbing the open one.
    send(&first, EngineCommand::RenameProfile { from: "Default".into(), to: "Studio".into() });
    let state = wait_for(&first, "Studio", |s| s.profiles.iter().any(|p| p == "Studio"));
    assert_eq!(names(&state), ["Other", "Studio"]);
    assert_eq!(state.profile_name, "Other", "the open profile stays open");

    // The open one keeps running under its new name (the engine trims what it
    // is given) and is what the next launch will open.
    send(&first, EngineCommand::RenameProfile { from: "Other".into(), to: "  Live  ".into() });
    let state = wait_for(&first, "Live", |s| s.profile_name == "Live");
    assert_eq!(names(&state), ["Live", "Studio"]);
    eventually("the next launch to point at the renamed profile", || {
        (cachyq_engine::persist::load_config().last_profile == "Live").then_some(())
    });

    // Refusals change nothing: another profile's name (in any case), and an
    // invalid one. The rename after them succeeding shows "Live" was still there.
    send(&first, EngineCommand::RenameProfile { from: "Live".into(), to: "studio".into() });
    send(&first, EngineCommand::RenameProfile { from: "Live".into(), to: "a/b".into() });
    send(&first, EngineCommand::RenameProfile { from: "Live".into(), to: "Live set".into() });
    let state = wait_for(&first, "Live set", |s| s.profile_name == "Live set");
    assert_eq!(names(&state), ["Live set", "Studio"]);
    stop(first);

    // ---- next launch ----------------------------------------------------------
    let second = engine::spawn();
    let state = wait_for(&second, "the mixer on the next launch", |s| !s.strips.is_empty());
    assert_eq!(state.profile_name, "Live set", "the renamed profile is the one that opens");
    assert_eq!(names(&state), ["Live set", "Studio"]);
    stop(second);
}
