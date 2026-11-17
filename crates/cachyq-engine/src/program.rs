//! The process binary, cleaned before it names a program (chapter 20 §12.1).
//!
//! PipeWire reports `application.process.binary` as the last part of the
//! path the kernel gives for the process's executable. Two things make one
//! program show up under two binaries, and so twice in a strip's app list:
//!
//! - A program whose executable was replaced by an update while it kept
//!   running: the kernel adds " (deleted)" to the path, so the clients it
//!   opened before the update say `brave` and the ones opened after say
//!   `brave (deleted)`.
//! - A program whose sound comes partly from a helper process with its own
//!   binary: Steam's voice settings run in `steam`, its web views in
//!   `steamwebhelper`.
//!
//! The engine passes every binary through [`program_binary`] before the
//! carried-over listing and naming modules see it, so every client and stream
//! of one program gets one program id, one entry in the app list, one
//! app-level assignment and one per-app gain.

use std::collections::BTreeMap;

use crate::apps;

/// What the kernel appends to the path of an executable that is gone.
const DELETED: &str = " (deleted)";

/// Helper binaries (lower case) and the program they belong to.
const HELPERS: &[(&str, &str)] = &[("steamwebhelper", "steam"), ("firefox-bin", "firefox"), ("zen-bin", "zen")];

/// The binary that names the program behind a client or stream: the reported
/// one without the kernel's " (deleted)" mark, with a helper binary replaced
/// by its program's. Only the last path component matters downstream.
pub fn program_binary(reported: &str) -> String {
    let mut bin = reported.trim();
    while let Some(rest) = bin.strip_suffix(DELETED) {
        bin = rest.trim_end();
    }
    let (dir, last) = match bin.rfind('/') {
        Some(i) => bin.split_at(i + 1),
        None => ("", bin),
    };
    match HELPERS.iter().find(|(helper, _)| helper.eq_ignore_ascii_case(last)) {
        Some((_, program)) => format!("{dir}{program}"),
        None => bin.to_owned(),
    }
}

/// A stored program id made the way [`program_binary`] makes new ones.
/// `app:<name>` ids are left alone.
pub fn program_id(stored: &str) -> String {
    if stored.starts_with("app:") {
        return stored.to_owned();
    }
    apps::app_id(&program_binary(stored), "").unwrap_or_else(|| stored.to_owned())
}

/// Profiles saved before the cleaning hold keys under the old ids
/// (`Output/Audio:bin:brave (deleted)`). Re-key the app-level entries; an
/// entry already under the clean id wins over one that is re-keyed onto it.
pub fn clean_app_routes(routes: &mut BTreeMap<String, String>) -> bool {
    let stale: Vec<(String, String)> = routes
        .keys()
        .filter_map(|k| {
            let at = k.find(":bin:")? + ":bin:".len();
            let clean = format!("{}{}", &k[..at], program_id(&k[at..]));
            (clean != *k).then(|| (k.clone(), clean))
        })
        .collect();
    let changed = !stale.is_empty();
    for (old, clean) in stale {
        if let Some(dev) = routes.remove(&old) {
            routes.entry(clean).or_insert(dev);
        }
    }
    changed
}

/// The same for a strip's per-app gains (program id → dB).
pub fn clean_app_gains(gains: &mut BTreeMap<String, f64>) -> bool {
    let stale: Vec<(String, String)> = gains
        .keys()
        .filter_map(|k| {
            let clean = program_id(k);
            (clean != *k).then(|| (k.clone(), clean))
        })
        .collect();
    let changed = !stale.is_empty();
    for (old, clean) in stale {
        if let Some(db) = gains.remove(&old) {
            gains.entry(clean).or_insert(db);
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::{available, ClientInfo, StreamLink};
    use cachyq_protocol::StreamKind;

    #[test]
    /// N-15, the binaries.
    fn deleted_mark_and_helpers_are_cleaned() {
        assert_eq!(program_binary("brave (deleted)"), "brave");
        assert_eq!(program_binary("/opt/brave.com/brave/brave (deleted)"), "/opt/brave.com/brave/brave");
        assert_eq!(program_binary("brave (deleted) (deleted)"), "brave");
        assert_eq!(program_binary("steamwebhelper"), "steam");
        assert_eq!(program_binary("/home/u/.steam/ubuntu12_64/steamwebhelper"), "/home/u/.steam/ubuntu12_64/steam");
        assert_eq!(program_binary("firefox-bin"), "firefox");
        assert_eq!(program_binary("Zen-Bin"), "zen");
        assert_eq!(program_binary("Discord"), "Discord");
        assert_eq!(program_binary(""), "");
        assert_eq!(program_binary("my (deleted) game"), "my (deleted) game", "only a trailing mark");
    }

    #[test]
    fn stored_ids() {
        assert_eq!(program_id("brave (deleted)"), "brave");
        assert_eq!(program_id("steamwebhelper"), "steam");
        assert_eq!(program_id("discord"), "discord");
        assert_eq!(program_id("app:Some Game (deleted)"), "app:Some Game (deleted)");
    }

    fn client(id: u32, name: &str, bin: &str) -> ClientInfo {
        ClientInfo { id, app_name: name.into(), binary: program_binary(bin), api: "pipewire-pulse".into(), portal_app_id: String::new() }
    }

    /// N-15. The owner's graph on 2026-11-17: Brave updated while running, so its
    /// playing client says `brave (deleted)` and its idle one `brave`; Steam
    /// has a `steam` client and a `steamwebhelper` one. Each is one app.
    #[test]
    fn one_entry_per_program() {
        let clients = vec![
            client(280, "Brave input", "brave"),
            client(271, "Brave", "brave (deleted)"),
            client(293, "Steam Voice Settings", "steam"),
            client(294, "Steam", "steam"),
            client(289, "Chromium input", "steamwebhelper"),
        ];
        let streams = vec![StreamLink { client_id: 271, kind: StreamKind::Playback, target: Some("cachyq.strip.3".into()) }];
        let apps = available(&clients, &streams, &BTreeMap::new());
        let ids: Vec<(&str, &str)> = apps.iter().map(|a| (a.id.as_str(), a.label.as_str())).collect();
        assert_eq!(ids, [("brave", "Brave"), ("steam", "Steam")]);
        assert!(apps[0].playing);
        assert_eq!(apps[0].playback_target.as_deref(), Some("cachyq.strip.3"));
    }

    #[test]
    fn saved_keys_move_to_the_clean_id() {
        let mut routes = BTreeMap::new();
        routes.insert("Output/Audio:bin:brave (deleted)".to_string(), "cachyq.strip.3".to_string());
        routes.insert("Input/Audio:bin:steamwebhelper".to_string(), "cachyq.bus.b2".to_string());
        routes.insert("Input/Audio:bin:steam".to_string(), "cachyq.bus.b1".to_string());
        routes.insert("Output/Audio:Brave".to_string(), "cachyq.strip.3".to_string());
        routes.insert("Output/Audio:bin:app:X (deleted)".to_string(), "cachyq.strip.2".to_string());
        assert!(clean_app_routes(&mut routes));
        let got: Vec<(&str, &str)> = routes.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(
            got,
            [
                ("Input/Audio:bin:steam", "cachyq.bus.b1"),
                ("Output/Audio:Brave", "cachyq.strip.3"),
                ("Output/Audio:bin:app:X (deleted)", "cachyq.strip.2"),
                ("Output/Audio:bin:brave", "cachyq.strip.3"),
            ],
            "the clean key wins; per-stream and app: keys untouched"
        );
        assert!(!clean_app_routes(&mut routes), "a second pass changes nothing");

        let mut gains = BTreeMap::from([("brave (deleted)".to_string(), -9.5), ("steamwebhelper".to_string(), -3.0), ("steam".to_string(), -6.0)]);
        assert!(clean_app_gains(&mut gains));
        assert_eq!(gains, BTreeMap::from([("brave".to_string(), -9.5), ("steam".to_string(), -6.0)]));
    }
}
