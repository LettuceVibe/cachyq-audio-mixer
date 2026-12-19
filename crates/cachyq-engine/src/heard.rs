//! When each app was last heard, and which apps are quiet (chapter 20
//! §12.9; owner request, 2026-12-19). The apps menu leaves a quiet app out,
//! ticked or not (chapter 10 §5.4).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use cachyq_protocol::AvailableApp;

/// How long an app may go unheard before it is quiet.
pub const QUIET_AFTER: Duration = Duration::from_secs(60);

/// Last-heard times by app id.
#[derive(Debug, Default)]
pub struct Heard {
    last: BTreeMap<String, Instant>,
}

impl Heard {
    /// A tap of `app` read a level above the floor at `now`.
    pub fn note(&mut self, app: &str, now: Instant) {
        self.last.insert(app.to_string(), now);
    }

    /// The ids of the apps in `apps` not heard for [`QUIET_AFTER`], sorted.
    /// An app seen for the first time counts as heard now; entries of apps
    /// no longer listed are dropped.
    pub fn quiet(&mut self, apps: &[AvailableApp], now: Instant) -> Vec<String> {
        self.last.retain(|id, _| apps.iter().any(|a| &a.id == id));
        let mut out = Vec::new();
        for a in apps {
            let at = *self.last.entry(a.id.clone()).or_insert(now);
            if now.saturating_duration_since(at) >= QUIET_AFTER {
                out.push(a.id.clone());
            }
        }
        out.sort();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str) -> AvailableApp {
        AvailableApp {
            id: id.into(),
            label: id.into(),
            playing: false,
            recording: false,
            playback_target: None,
            record_target: None,
        }
    }

    #[test]
    fn a_new_app_is_listed_for_a_minute_then_quiet() {
        let t0 = Instant::now();
        let mut h = Heard::default();
        let apps = [app("bin:discord")];
        assert!(h.quiet(&apps, t0).is_empty());
        assert!(h.quiet(&apps, t0 + Duration::from_secs(59)).is_empty());
        assert_eq!(h.quiet(&apps, t0 + QUIET_AFTER), ["bin:discord"]);
    }

    #[test]
    fn sound_brings_a_quiet_app_back_and_restarts_its_minute() {
        let t0 = Instant::now();
        let mut h = Heard::default();
        let apps = [app("bin:brave"), app("bin:spotify")];
        h.quiet(&apps, t0);
        let t1 = t0 + Duration::from_secs(90);
        assert_eq!(h.quiet(&apps, t1), ["bin:brave", "bin:spotify"]);
        h.note("bin:spotify", t1);
        assert_eq!(h.quiet(&apps, t1), ["bin:brave"]);
        assert_eq!(h.quiet(&apps, t1 + Duration::from_secs(59)), ["bin:brave"]);
        assert_eq!(h.quiet(&apps, t1 + QUIET_AFTER), ["bin:brave", "bin:spotify"]);
    }

    #[test]
    fn an_app_that_left_is_forgotten_and_counts_as_new_when_it_returns() {
        let t0 = Instant::now();
        let mut h = Heard::default();
        h.quiet(&[app("bin:game")], t0);
        let t1 = t0 + Duration::from_secs(120);
        assert!(h.quiet(&[], t1).is_empty());
        assert!(h.quiet(&[app("bin:game")], t1).is_empty());
    }
}
