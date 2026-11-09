//! Human names for other apps' streams.
//!
//! `application.name` is whatever the audio library inside the app chose:
//! Discord's WebRTC engine says "WEBRTC VoiceEngine", gpu-screen-recorder says
//! "gsr-default_output". The process binary (or a Flatpak app id) identifies
//! the actual app, so known binaries win, generic library names fall back to
//! the binary, and everything else keeps the app's own name.

/// Binary (lowercase) -> display name, for apps whose own stream names are
/// unhelpful or whose binary names are not how people call them.
const KNOWN_BINARIES: &[(&str, &str)] = &[
    ("discord", "Discord"),
    ("discordcanary", "Discord Canary"),
    ("discordptb", "Discord PTB"),
    ("vesktop", "Vesktop"),
    ("webcord", "WebCord"),
    ("firefox", "Firefox"),
    ("firefox-bin", "Firefox"),
    ("firefox-esr", "Firefox"),
    ("librewolf", "LibreWolf"),
    ("zen", "Zen Browser"),
    ("zen-bin", "Zen Browser"),
    ("chrome", "Google Chrome"),
    ("google-chrome", "Google Chrome"),
    ("chromium", "Chromium"),
    ("brave", "Brave"),
    ("vivaldi-bin", "Vivaldi"),
    ("msedge", "Microsoft Edge"),
    ("opera", "Opera"),
    ("spotify", "Spotify"),
    ("obs", "OBS Studio"),
    ("gpu-screen-recorder", "GPU Screen Recorder"),
    ("steam", "Steam"),
    ("steamwebhelper", "Steam"),
    ("zoom", "Zoom"),
    ("teams-for-linux", "Teams"),
    ("telegram-desktop", "Telegram"),
    ("signal-desktop", "Signal"),
    ("slack", "Slack"),
    ("mpv", "mpv"),
    ("vlc", "VLC"),
];

/// Library-chosen `application.name`s that say nothing about the app.
const GENERIC_APP_NAMES: &[&str] = &[
    "webrtc voiceengine",
    "alsa plug-in",
    "pipewire alsa",
    "libcanberra",
    "sdl application",
    "openal soft",
    "portaudio",
];

/// Library-chosen `media.name`s that add nothing to the label.
const GENERIC_TITLES: &[&str] = &[
    "playstream",
    "recstream",
    "playback",
    "record",
    "recording",
    "capture",
    "audio stream",
    "audiostream",
    "output",
    "input",
];

/// The name to show for a stream's app.
///
/// `portal_app_id` is a Flatpak's `pipewire.access.portal.app_id`
/// (`com.discordapp.Discord`); its last segment is used when nothing better
/// is known.
pub fn display_app(app_name: &str, binary: &str, portal_app_id: &str, description: &str) -> String {
    let bin = binary.rsplit('/').next().unwrap_or("").trim();
    if let Some((_, known)) = KNOWN_BINARIES.iter().find(|(b, _)| b.eq_ignore_ascii_case(bin)) {
        return (*known).to_string();
    }
    let app = app_name.trim();
    let generic = app.is_empty() || GENERIC_APP_NAMES.iter().any(|g| app.to_lowercase().starts_with(g));
    if !generic {
        return app.to_string();
    }
    if let Some(last) = portal_app_id.rsplit('.').next().filter(|s| !s.is_empty()) {
        return last.to_string();
    }
    if !bin.is_empty() {
        return capitalize(bin);
    }
    if app.is_empty() { description.trim().to_string() } else { app.to_string() }
}

/// The stream title worth showing next to the app, or empty.
pub fn display_title(media_name: &str, app_name: &str, node_name: &str, shown_app: &str) -> String {
    let t = media_name.trim();
    let lower = t.to_lowercase();
    let redundant = t.is_empty()
        || GENERIC_TITLES.contains(&lower.as_str())
        || t.eq_ignore_ascii_case(app_name.trim())
        || t.eq_ignore_ascii_case(node_name.trim())
        || t.eq_ignore_ascii_case(shown_app);
    if redundant { String::new() } else { t.to_string() }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The case that prompted this: Discord's WebRTC engine names its
    /// streams after itself.
    #[test]
    fn discord_is_named_by_its_binary_not_its_audio_library() {
        assert_eq!(display_app("WEBRTC VoiceEngine", "Discord", "", "WEBRTC VoiceEngine"), "Discord");
        assert_eq!(display_title("playStream", "WEBRTC VoiceEngine", "WEBRTC VoiceEngine", "Discord"), "");
        assert_eq!(display_title("recStream", "WEBRTC VoiceEngine", "WEBRTC VoiceEngine", "Discord"), "");
    }

    #[test]
    fn known_binaries_override_unhelpful_app_names() {
        assert_eq!(display_app("gsr-default_output", "gpu-screen-recorder", "", ""), "GPU Screen Recorder");
        assert_eq!(display_app("Firefox", "firefox-bin", "", ""), "Firefox");
        assert_eq!(display_app("Chromium", "/usr/lib/chromium/chromium", "", ""), "Chromium");
    }

    #[test]
    fn a_meaningful_app_name_is_kept() {
        assert_eq!(display_app("Some Game", "wine64-preloader", "", ""), "Some Game");
    }

    #[test]
    fn generic_names_fall_back_to_flatpak_id_then_binary() {
        assert_eq!(display_app("WEBRTC VoiceEngine", "", "com.discordapp.Discord", ""), "Discord");
        assert_eq!(display_app("WEBRTC VoiceEngine", "element-desktop", "", ""), "Element-desktop");
        assert_eq!(display_app("ALSA plug-in [aplay]", "aplay", "", ""), "Aplay");
        assert_eq!(display_app("", "", "", "Some Node"), "Some Node");
    }

    #[test]
    fn real_titles_survive() {
        assert_eq!(display_title("YouTube — Lo-fi beats", "Firefox", "Firefox", "Firefox"), "YouTube — Lo-fi beats");
        assert_eq!(display_title("gsr-default_output", "gsr-default_output", "gsr-default_output", "GPU Screen Recorder"), "");
    }
}
