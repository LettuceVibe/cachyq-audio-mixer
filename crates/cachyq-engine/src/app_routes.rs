//! Which of our devices each app was routed to, so placements survive a
//! cachyq-audio-mixer restart.
//!
//! WirePlumber remembers an app's chosen device by name, but only applies it
//! when the app's stream is *created*. When cachyq-audio-mixer exits, its virtual
//! strips and B buses vanish, running apps fall back to the default device,
//! and they stay there after the devices come back. So we remember the
//! placement ourselves and move those apps back as the devices reappear
//! (through the same `pending_moves` path renames and engine restarts use).
//!
//! Keyed like WirePlumber's restore-stream: direction + `application.name`,
//! e.g. `Output/Audio:DayZ`. Stored per profile (the `[app_routes]` table in
//! `profiles/<name>.toml`), so switching to a profile that lacks a device
//! doesn't cost the profile that has it its placements.

use std::collections::BTreeMap;

pub type AppRoutes = BTreeMap<String, String>;

/// Stable key for an app stream; `None` for anything that isn't one.
pub fn key(media_class: &str, app_name: &str, node_name: &str) -> Option<String> {
    let dir = match media_class {
        "Stream/Output/Audio" => "Output/Audio",
        "Stream/Input/Audio" => "Input/Audio",
        _ => return None,
    };
    if node_name.starts_with("cachyq.") {
        return None;
    }
    let app = if app_name.trim().is_empty() { node_name } else { app_name.trim() };
    Some(format!("{dir}:{app}"))
}

/// Update the memory from one observation of an app stream that is not
/// mid-move. `available` says whether a node is one of our devices *and* is
/// live right now.
///
/// - Linked to an available device of ours: remember it.
/// - Linked anywhere else while its remembered device is available: the user
///   really moved it away, so forget.
/// - Linked elsewhere while its remembered device is missing (removed, or not
///   in this profile's layout, or not up yet): the app merely fell back.
///   That is no evidence, so keep the memory.
/// - Unlinked (paused/corked): no evidence.
///
/// Returns whether anything changed.
pub fn observe(routes: &mut AppRoutes, key: &str, linked_to: Option<&str>, available: impl Fn(&str) -> bool) -> bool {
    match linked_to {
        Some(t) if available(t) => {
            if routes.get(key).map(String::as_str) == Some(t) {
                false
            } else {
                routes.insert(key.to_string(), t.to_string());
                true
            }
        }
        Some(_) if routes.get(key).is_some_and(|want| available(want)) => {
            routes.remove(key);
            true
        }
        Some(_) | None => false,
    }
}

/// Where an app stream is routed, from the names of every node it is linked
/// to. Our own meter taps (`cachyq.meter.*`, e.g. a mini strip's per-app tap)
/// are listeners, never a destination: counting them made a tapped stream
/// look moved to the tap — which sorts before `cachyq.strip.*` — so its tap was
/// dropped and re-made in a loop and its placement forgotten.
pub fn routed_target(linked: impl IntoIterator<Item = String>) -> Option<String> {
    linked.into_iter().filter(|n| !n.starts_with("cachyq.meter.")).min()
}

/// Fold a legacy global memory (`app-routes.toml`) into a profile's. The
/// profile's own entries win.
pub fn migrate(profile: &mut AppRoutes, legacy: AppRoutes) -> bool {
    let mut changed = false;
    for (k, v) in legacy {
        if let std::collections::btree_map::Entry::Vacant(e) = profile.entry(k) {
            e.insert(v);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ours(n: &str) -> bool {
        n == "cachyq.strip.2" || n == "cachyq.bus.b1"
    }

    #[test]
    fn keys_follow_direction_and_app_name() {
        assert_eq!(key("Stream/Output/Audio", "DayZ", "DayZ").as_deref(), Some("Output/Audio:DayZ"));
        assert_eq!(key("Stream/Input/Audio", "WEBRTC VoiceEngine", "x").as_deref(), Some("Input/Audio:WEBRTC VoiceEngine"));
        assert_eq!(key("Stream/Output/Audio", " ", "mpv").as_deref(), Some("Output/Audio:mpv"));
        assert_eq!(key("Audio/Sink", "x", "x"), None);
        assert_eq!(key("Stream/Output/Audio", "x", "cachyq.strip.2.out"), None, "our own streams are not apps");
    }

    #[test]
    fn remembers_our_devices_and_forgets_when_moved_elsewhere() {
        let mut r = AppRoutes::new();
        assert!(observe(&mut r, "Output/Audio:DayZ", Some("cachyq.strip.2"), ours));
        assert!(!observe(&mut r, "Output/Audio:DayZ", Some("cachyq.strip.2"), ours), "unchanged is not a change");
        assert_eq!(r["Output/Audio:DayZ"], "cachyq.strip.2");

        assert!(!observe(&mut r, "Output/Audio:DayZ", None, ours), "a paused stream keeps its memory");
        assert!(r.contains_key("Output/Audio:DayZ"));

        assert!(observe(&mut r, "Output/Audio:DayZ", Some("alsa_output.headset"), ours));
        assert!(!r.contains_key("Output/Audio:DayZ"), "moved off our devices: forget it");
    }

    /// The profile-switch bug: a profile without `cachyq.strip.3` leaves Brave on
    /// the default sink. That is a fallback, not the user moving it.
    #[test]
    fn target_missing_is_not_moved_away() {
        let mut r = AppRoutes::new();
        r.insert("Output/Audio:bin:brave".into(), "cachyq.strip.3".into());
        r.insert("Output/Audio:Brave".into(), "cachyq.strip.3".into());

        for key in ["Output/Audio:bin:brave", "Output/Audio:Brave"] {
            assert!(!observe(&mut r, key, Some("alsa_output.speakers"), ours), "{key}: strip.3 missing, keep it");
            assert_eq!(r[key], "cachyq.strip.3");
        }

        // Once strip.3 exists again, moving it elsewhere is a real move.
        let with_3 = |n: &str| ours(n) || n == "cachyq.strip.3";
        assert!(observe(&mut r, "Output/Audio:Brave", Some("alsa_output.speakers"), with_3));
        assert!(!r.contains_key("Output/Audio:Brave"));
        // ...and so is moving it onto another of our devices.
        assert!(observe(&mut r, "Output/Audio:bin:brave", Some("cachyq.strip.2"), with_3));
        assert_eq!(r["Output/Audio:bin:brave"], "cachyq.strip.2");
    }

    #[test]
    fn meter_taps_are_not_where_a_stream_is_routed() {
        let linked = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            routed_target(linked(&["cachyq.strip.5", "cachyq.meter.app412"])).as_deref(),
            Some("cachyq.strip.5"),
            "the mini strip, not its per-app tap"
        );
        assert_eq!(routed_target(linked(&["cachyq.meter.app412"])), None, "only tapped: not routed anywhere");
        assert_eq!(routed_target(linked(&["alsa_output.x", "cachyq.strip.2"])).as_deref(), Some("alsa_output.x"));
        assert_eq!(routed_target(Vec::new()), None);
    }

    #[test]
    fn migrate_fills_gaps_and_keeps_profile_entries() {
        let mut profile = AppRoutes::new();
        profile.insert("Output/Audio:DayZ".into(), "cachyq.strip.2".into());
        let mut legacy = AppRoutes::new();
        legacy.insert("Output/Audio:DayZ".into(), "cachyq.strip.9".into());
        legacy.insert("Output/Audio:bin:brave".into(), "cachyq.strip.3".into());

        assert!(migrate(&mut profile, legacy.clone()));
        assert_eq!(profile["Output/Audio:DayZ"], "cachyq.strip.2", "profile wins");
        assert_eq!(profile["Output/Audio:bin:brave"], "cachyq.strip.3");
        assert!(!migrate(&mut profile, legacy), "second migration is a no-op");
    }
}
