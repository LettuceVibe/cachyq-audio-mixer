//! One place per program, and nothing outside the strips (chapter 20 §12.8, spec 7540e0a).
//!
//! The owner's report of 2026-11-18: one program's sound ended up on two
//! strips. The app-route memory holds two kinds of entry for a program: the
//! app-level one (`Output/Audio:bin:brave`) and one per stream name
//! (`Output/Audio:Chromium`, `Output/Audio:Brave`). Placements were restored
//! from the per-stream entries, so a Brave tab whose stream is named
//! "Chromium" went back to the strip that name was last seen on while the
//! other Brave streams went to Brave's strip. And a program left playing
//! straight to a hardware device skipped the mixer altogether.
//!
//! The rule, decided per playback stream on the learning tick:
//!
//! - The program's app-level entry, when its device is available, is where
//!   every stream of the program belongs. A per-stream entry is used only for
//!   a stream whose program has no app-level entry.
//! - A playback stream linked to anything that is not one of the mixer's
//!   strips goes to where it belongs, else to the System strip.
//! - A playback stream on a strip other than where its program belongs is
//!   moved there, so the program's streams come together.
//!
//! Recording streams are not moved by this rule: one program may record from
//! two places on purpose (a screen recorder taking a strip and a mic).

use cachyq_protocol::StreamKind;

/// Where a stream's program belongs: the app-level device if there is one
/// and it is available, otherwise (only when the program has no app-level
/// entry at all) the per-stream device if available.
pub fn belongs(app_level: Option<&str>, per_stream: Option<&str>, available: impl Fn(&str) -> bool) -> Option<String> {
    match app_level {
        Some(dev) => available(dev).then(|| dev.to_owned()),
        None => per_stream.filter(|d| available(d)).map(str::to_owned),
    }
}

/// Where a stream must be moved now, if anywhere.
///
/// `target` is where it is linked (`None` while paused: no evidence, left
/// alone), `on_strip` says whether that target is one of the mixer's strips,
/// `home` is [`belongs`] limited to the mixer's strips, and `system` the
/// System strip's sink.
pub fn destination(kind: StreamKind, target: Option<&str>, on_strip: bool, home: Option<&str>, system: Option<&str>) -> Option<String> {
    if kind != StreamKind::Playback {
        return None;
    }
    let target = target?;
    let to = if on_strip { home } else { home.or(system) };
    to.filter(|d| *d != target).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S2: &str = "cachyq.strip.2";
    const S3: &str = "cachyq.strip.3";
    const HEADSET: &str = "alsa_output.usb-HP__Inc_HyperX_Cloud_Alpha_Wireless_00000001-00.analog-stereo";

    fn ours(n: &str) -> bool {
        n == S2 || n == S3 || n == "cachyq.bus.b1"
    }

    /// N-16, where a program belongs.
    #[test]
    fn app_level_entry_wins() {
        assert_eq!(belongs(Some(S3), Some(S2), ours).as_deref(), Some(S3), "the owner's Brave: bin:brave → 3, Chromium → 2");
        assert_eq!(belongs(None, Some(S2), ours).as_deref(), Some(S2), "no app-level entry: the per-stream one");
        assert_eq!(belongs(Some("cachyq.strip.9"), Some(S2), ours), None, "app-level device missing: not the per-stream one either");
        assert_eq!(belongs(None, Some("cachyq.strip.9"), ours), None);
        assert_eq!(belongs(None, None, ours), None);
    }

    /// N-16, where a stream goes.
    #[test]
    fn streams_join_their_program_or_the_system_strip() {
        use StreamKind::{Playback, Record};
        // A Brave tab left on System by its per-stream name joins Brave on 3.
        assert_eq!(destination(Playback, Some(S2), true, Some(S3), Some(S2)).as_deref(), Some(S3));
        // Already home: nothing.
        assert_eq!(destination(Playback, Some(S3), true, Some(S3), Some(S2)), None);
        // On a strip, no home: stays where the user put it.
        assert_eq!(destination(Playback, Some(S3), true, None, Some(S2)), None);
        // Straight to the headset: home if it has one, else System.
        assert_eq!(destination(Playback, Some(HEADSET), false, Some(S3), Some(S2)).as_deref(), Some(S3));
        assert_eq!(destination(Playback, Some(HEADSET), false, None, Some(S2)).as_deref(), Some(S2));
        // No virtual strip at all: nowhere to go.
        assert_eq!(destination(Playback, Some(HEADSET), false, None, None), None);
        // Paused (unlinked): no evidence.
        assert_eq!(destination(Playback, None, false, Some(S3), Some(S2)), None);
        // Recording streams are never moved by this rule.
        assert_eq!(destination(Record, Some("alsa_input.x"), false, Some("cachyq.bus.b1"), Some(S2)), None);
    }
}
