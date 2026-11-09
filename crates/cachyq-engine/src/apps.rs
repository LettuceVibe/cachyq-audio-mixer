//! "Available apps": every open program connected to PipeWire that could play
//! or record sound, whether or not it is doing so right now.
//!
//! The source is PipeWire *clients*: an app keeps its connection while idle
//! (Discord, Steam, a browser's audio service), but only has streams while
//! sound flows. One program can hold several clients (Discord's
//! "WEBRTC VoiceEngine", "discord", "discord_hardware_mute"), and a client's
//! `application.name` can differ from its later streams' ("Brave input" vs
//! "Brave"), so apps are grouped — and assignments remembered — by the
//! process binary.

use std::collections::BTreeMap;

use cachyq_protocol::{AvailableApp, StreamKind};

use crate::appname::display_app;

/// One PipeWire client's identity (from its bound `info` props).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClientInfo {
    pub id: u32,
    pub app_name: String,
    pub binary: String,
    /// `client.api`: "pipewire-pulse" for PulseAudio-protocol apps.
    pub api: String,
    pub portal_app_id: String,
}

/// System services and our own process: connected to PipeWire, never an
/// app anyone routes. Matched against the process binary, lowercase.
const NOT_APPS: &[&str] = &[
    "pipewire",
    "pipewire-pulse",
    "wireplumber",
    "kwin_wayland",
    "kwin_x11",
    "plasmashell",
    "kded6",
    "kded5",
    "ksmserver",
    "gnome-shell",
    "xdg-desktop-portal",
    "xdg-desktop-portal-kde",
    "xdg-desktop-portal-gnome",
    "xdg-desktop-portal-gtk",
    "xdg-desktop-portal-hyprland",
    "xdg-desktop-portal-wlr",
    "cachyq-audio-mixer",
    "pw-dump",
    "pw-cli",
    "pw-link",
    "pw-top",
    "pw-metadata",
    "pw-play",
    "pw-record",
    "pw-cat",
    "pavucontrol",
];

/// The program behind a client: its binary, lowercase, or "app:<name>".
pub fn app_id(binary: &str, app_name: &str) -> Option<String> {
    let bin = binary.rsplit('/').next().unwrap_or("").trim().to_lowercase();
    if !bin.is_empty() {
        return Some(bin);
    }
    let name = app_name.trim();
    (!name.is_empty()).then(|| format!("app:{name}"))
}

/// Whether a client is an app worth listing. Every PulseAudio-protocol client
/// is an app; native ones count only if they have audio streams (system
/// services connect natively without any).
pub fn is_app(c: &ClientInfo, has_streams: bool) -> bool {
    let bin = c.binary.rsplit('/').next().unwrap_or("").to_lowercase();
    if NOT_APPS.contains(&bin.as_str()) || bin.starts_with("pw-") {
        return false;
    }
    if c.app_name.starts_with("cachyq.") {
        return false;
    }
    c.api == "pipewire-pulse" || has_streams
}

/// App-routes key (profile `[app_routes]`) for an app-level assignment, e.g.
/// `Output/Audio:bin:brave` (per-stream keys are `Output/Audio:<name>`).
pub fn route_key(kind: StreamKind, app: &str) -> String {
    let dir = match kind {
        StreamKind::Playback => "Output/Audio",
        StreamKind::Record => "Input/Audio",
    };
    format!("{dir}:bin:{app}")
}

/// An app stream, reduced to what grouping needs.
#[derive(Debug, Clone)]
pub struct StreamLink {
    pub client_id: u32,
    pub kind: StreamKind,
    /// `node.name` it is linked to right now.
    pub target: Option<String>,
}

/// Group clients into apps, with where each app's audio goes: where its
/// streams are linked now, else where it is assigned (`routes`). Sorted by
/// label, case-insensitively.
pub fn available(clients: &[ClientInfo], streams: &[StreamLink], routes: &BTreeMap<String, String>) -> Vec<AvailableApp> {
    let mut by_id: BTreeMap<String, AvailableApp> = BTreeMap::new();
    for c in clients {
        let mine: Vec<&StreamLink> = streams.iter().filter(|s| s.client_id == c.id).collect();
        if !is_app(c, !mine.is_empty()) {
            continue;
        }
        let Some(id) = app_id(&c.binary, &c.app_name) else { continue };
        let label = display_app(&c.app_name, &c.binary, &c.portal_app_id, &c.app_name);
        let app = by_id.entry(id.clone()).or_insert_with(|| AvailableApp {
            id: id.clone(),
            label: label.clone(),
            playing: false,
            recording: false,
            playback_target: None,
            record_target: None,
        });
        // A client with streams names the app best (the one actually playing).
        if !mine.is_empty() && app.label != label && !app.playing && !app.recording {
            app.label = label;
        }
        for s in mine {
            match s.kind {
                StreamKind::Playback => {
                    app.playing = true;
                    if app.playback_target.is_none() {
                        app.playback_target = s.target.clone();
                    }
                }
                StreamKind::Record => {
                    app.recording = true;
                    if app.record_target.is_none() {
                        app.record_target = s.target.clone();
                    }
                }
            }
        }
    }
    // Apps assigned to one of our devices stay listed while they are closed
    // to PipeWire: browsers drop their connection whenever they go silent,
    // and without this the strip's menu un-ticked them until sound resumed.
    for key in routes.keys() {
        let Some(id) = key.strip_prefix("Output/Audio:bin:").or_else(|| key.strip_prefix("Input/Audio:bin:")) else {
            continue;
        };
        by_id.entry(id.to_string()).or_insert_with(|| AvailableApp {
            id: id.to_string(),
            label: match id.strip_prefix("app:") {
                Some(name) => name.to_string(),
                None => display_app("", id, "", id),
            },
            playing: false,
            recording: false,
            playback_target: None,
            record_target: None,
        });
    }
    let mut apps: Vec<AvailableApp> = by_id
        .into_values()
        .map(|mut a| {
            if a.playback_target.is_none() {
                a.playback_target = routes.get(&route_key(StreamKind::Playback, &a.id)).cloned();
            }
            if a.record_target.is_none() {
                a.record_target = routes.get(&route_key(StreamKind::Record, &a.id)).cloned();
            }
            a
        })
        .collect();
    apps.sort_by_key(|a| a.label.to_lowercase());
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(id: u32, name: &str, bin: &str, pulse: bool) -> ClientInfo {
        ClientInfo {
            id,
            app_name: name.into(),
            binary: bin.into(),
            api: if pulse { "pipewire-pulse".into() } else { String::new() },
            portal_app_id: String::new(),
        }
    }

    /// The clients seen live: system services must not show, Discord's three
    /// connections are one app, idle apps are listed.
    #[test]
    fn lists_open_apps_once_each_and_hides_system_services() {
        let clients = vec![
            client(32, "WirePlumber", "wireplumber", false),
            client(48, "kwin_wayland", "kwin_wayland", false),
            client(52, "libcanberra", "plasmashell", true),
            client(50, "libcanberra", "kded6", true),
            client(269, "Steam", "steam", true),
            client(270, "WEBRTC VoiceEngine", "Discord", true),
            client(272, "discord", "Discord", true),
            client(273, "discord_hardware_mute", "Discord", true),
            client(280, "Brave input", "brave", true),
            client(221, "cachyq-audio-mixer", "cachyq-audio-mixer", false),
            client(222, "pw-dump", "pw-dump", false),
        ];
        let streams = vec![StreamLink { client_id: 270, kind: StreamKind::Playback, target: Some("cachyq.strip.4".into()) }];
        let apps = available(&clients, &streams, &BTreeMap::new());
        let labels: Vec<&str> = apps.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["Brave", "Discord", "Steam"]);
        let discord = &apps[1];
        assert!(discord.playing && !discord.recording);
        assert_eq!(discord.playback_target.as_deref(), Some("cachyq.strip.4"));
        assert!(!apps[0].playing, "Brave is open but silent");
    }

    #[test]
    fn idle_apps_show_where_they_are_assigned() {
        let clients = vec![client(280, "Brave input", "brave", true)];
        let mut routes = BTreeMap::new();
        routes.insert(route_key(StreamKind::Playback, "brave"), "cachyq.strip.3".to_string());
        let apps = available(&clients, &[], &routes);
        assert_eq!(apps[0].id, "brave");
        assert_eq!(apps[0].playback_target.as_deref(), Some("cachyq.strip.3"));
        assert_eq!(apps[0].record_target, None);
    }

    /// Brave closes its PipeWire connection whenever it goes silent; its
    /// assignment must stay ticked in the strip's menu meanwhile.
    #[test]
    fn assigned_apps_stay_listed_while_disconnected() {
        let mut routes = BTreeMap::new();
        routes.insert(route_key(StreamKind::Playback, "brave"), "cachyq.strip.3".to_string());
        routes.insert(route_key(StreamKind::Record, "app:Some Game"), "cachyq.bus.b1".to_string());
        routes.insert("Output/Audio:WEBRTC VoiceEngine".to_string(), "cachyq.strip.4".to_string());
        let apps = available(&[], &[], &routes);
        let summary: Vec<(&str, &str, Option<&str>, Option<&str>)> = apps
            .iter()
            .map(|a| (a.id.as_str(), a.label.as_str(), a.playback_target.as_deref(), a.record_target.as_deref()))
            .collect();
        assert_eq!(
            summary,
            [("brave", "Brave", Some("cachyq.strip.3"), None), ("app:Some Game", "Some Game", None, Some("cachyq.bus.b1"))],
            "per-stream keys are not apps"
        );
        assert!(apps.iter().all(|a| !a.playing && !a.recording));
    }

    #[test]
    fn native_clients_count_only_with_streams() {
        let obs = client(9, "OBS", "obs", false);
        assert!(!is_app(&obs, false));
        assert!(is_app(&obs, true));
    }

    #[test]
    fn ids_and_keys() {
        assert_eq!(app_id("/usr/bin/Discord", "x").as_deref(), Some("discord"));
        assert_eq!(app_id("", "Some Game").as_deref(), Some("app:Some Game"));
        assert_eq!(app_id("", " "), None);
        assert_eq!(route_key(StreamKind::Record, "discord"), "Input/Audio:bin:discord");
    }
}
