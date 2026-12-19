//! The Windows notifications the shell shows (chapter 70 §2.1 and §2.8):
//! the driver that could not be opened, per-app routing that is not
//! available, and the default-output takeover that is not available. Each
//! is shown at most once per launch.
//!
//! What to say and when is decided here, from the engine's start-step record
//! and policy report, with nothing but values going in; showing the text
//! (a Windows toast) is the caller's.

use std::sync::atomic::{AtomicBool, Ordering};

use cachyq_engine::steps::{NoticeLatch, PolicyReport, StartFailure};
use cachyq_protocol::product::{APP_NAME, DEVICE_PREFIX};
use cachyq_protocol::{AppState, StripKind};

/// The text for a failed start, from the reason code.
pub fn driver_text(why: StartFailure) -> String {
    match why {
        StartFailure::DriverMissing => format!("The {APP_NAME} audio driver is not running. Reinstall {APP_NAME}."),
        StartFailure::DriverInUse => format!("{APP_NAME} is already running for another user on this computer."),
        StartFailure::DriverVersion => {
            format!("The {APP_NAME} audio driver does not match this version of the program. Reinstall {APP_NAME}.")
        }
        StartFailure::DriverOther => {
            format!("The {APP_NAME} audio driver could not be opened. Restart your computer, and reinstall {APP_NAME} if this keeps happening.")
        }
    }
}

/// The text for unavailable per-app routing.
pub fn routing_text() -> &'static str {
    "Per-app routing isn't available on this version of Windows. Choose the device for each program in Settings › System › Sound › Volume mixer."
}

/// The text for an unavailable takeover; `device` is the System strip's
/// friendly name.
pub fn takeover_text(device: &str) -> String {
    format!("Choose {device} as the default output in Settings › System › Sound.")
}

/// The System strip's friendly name as Windows programs list it, `<short>
/// (label)` (chapter 70, "The friendly name": the product's short name, then the strip's label
/// in brackets), not Linux's prefix and label. Before a snapshot, or without
/// such a strip, the stock name.
pub fn system_device_name(state: Option<&AppState>) -> String {
    let label = state
        .and_then(|s| s.strips.iter().find(|strip| strip.kind == StripKind::Virtual && strip.label.eq_ignore_ascii_case("system")))
        .map_or("System", |strip| strip.label.as_str());
    format!("{} ({label})", DEVICE_PREFIX.trim_end())
}

/// Which notifications this launch has shown. The two policy ones are
/// latched by the engine crate's `LAUNCH_NOTICES`; the driver one is here.
#[derive(Debug, Default)]
pub struct DriverLatch(AtomicBool);

impl DriverLatch {
    pub const fn new() -> Self {
        DriverLatch(AtomicBool::new(false))
    }
}

/// Everything one look at the engine needs.
pub struct Look<'a> {
    /// The newest engine's recorded failure (`StepRecord::failure`).
    pub failure: Option<StartFailure>,
    pub policy: &'a PolicyReport,
    /// The latest snapshot, if any (for the System strip's name).
    pub state: Option<&'a AppState>,
}

/// The notifications due now, in the order to show them. Each kind is
/// returned at most once per latch, so calling this after every snapshot and
/// on every tick is cheap and safe.
pub fn due(look: &Look<'_>, driver: &DriverLatch, policy_latch: &NoticeLatch) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(why) = look.failure {
        if !driver.0.swap(true, Ordering::AcqRel) {
            out.push(driver_text(why));
        }
    }
    if look.policy.routing_notice_due(policy_latch) {
        out.push(routing_text().to_string());
    }
    if look.policy.takeover_notice_due(policy_latch) {
        out.push(takeover_text(&system_device_name(look.state)));
    }
    out
}

#[cfg(test)]
mod tests {
    use cachyq_engine::steps::Availability;

    use super::*;

    fn policy(routing: Availability, takeover: Availability) -> PolicyReport {
        let p = PolicyReport::new();
        p.set_routing(routing);
        p.set_takeover(takeover);
        p
    }

    fn look<'a>(failure: Option<StartFailure>, p: &'a PolicyReport) -> Look<'a> {
        Look { failure, policy: p, state: None }
    }

    #[test]
    fn each_reason_code_has_its_own_plain_words() {
        let all = [StartFailure::DriverMissing, StartFailure::DriverInUse, StartFailure::DriverVersion, StartFailure::DriverOther];
        let texts: Vec<String> = all.iter().map(|w| driver_text(*w)).collect();
        for (i, a) in texts.iter().enumerate() {
            for b in &texts[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(texts[0], "The CachyQ Virtual Audio Mixer audio driver is not running. Reinstall CachyQ Virtual Audio Mixer.");
        assert_eq!(texts[1], "CachyQ Virtual Audio Mixer is already running for another user on this computer.");
    }

    #[test]
    fn the_policy_texts_say_what_to_do_instead() {
        assert!(routing_text().contains("Settings › System › Sound › Volume mixer"));
        assert_eq!(takeover_text("CachyQ (System)"), "Choose CachyQ (System) as the default output in Settings › System › Sound.");
    }

    #[test]
    fn nothing_is_due_when_all_is_well() {
        let p = policy(Availability::Available, Availability::Available);
        assert!(due(&look(None, &p), &DriverLatch::new(), &NoticeLatch::new()).is_empty());
        // Before detection nothing is said either.
        let unknown = PolicyReport::new();
        assert!(due(&look(None, &unknown), &DriverLatch::new(), &NoticeLatch::new()).is_empty());
    }

    #[test]
    fn a_failed_start_gives_one_notice_per_launch_however_often_it_is_asked() {
        let p = PolicyReport::new();
        let (driver, latch) = (DriverLatch::new(), NoticeLatch::new());
        let first = due(&look(Some(StartFailure::DriverMissing), &p), &driver, &latch);
        assert_eq!(first, [driver_text(StartFailure::DriverMissing)]);
        assert!(due(&look(Some(StartFailure::DriverMissing), &p), &driver, &latch).is_empty());
        // A later retry that fails for another reason is the same launch.
        assert!(due(&look(Some(StartFailure::DriverInUse), &p), &driver, &latch).is_empty());
    }

    #[test]
    fn routing_is_not_mentioned_until_someone_routes() {
        let p = policy(Availability::Unavailable, Availability::Available);
        let (driver, latch) = (DriverLatch::new(), NoticeLatch::new());
        assert!(due(&look(None, &p), &driver, &latch).is_empty());
        p.note_routing_asked();
        assert_eq!(due(&look(None, &p), &driver, &latch), [routing_text()]);
        assert!(due(&look(None, &p), &driver, &latch).is_empty());
    }

    #[test]
    fn the_takeover_notice_names_the_system_device_and_comes_once() {
        let p = policy(Availability::Available, Availability::Unavailable);
        let (driver, latch) = (DriverLatch::new(), NoticeLatch::new());
        assert_eq!(due(&look(None, &p), &driver, &latch), ["Choose CachyQ (System) as the default output in Settings › System › Sound."]);
        assert!(due(&look(None, &p), &driver, &latch).is_empty());
    }

    #[test]
    fn routing_and_takeover_are_told_separately_when_both_are_due() {
        let p = policy(Availability::Unavailable, Availability::Unavailable);
        p.note_routing_asked();
        let got = due(&look(None, &p), &DriverLatch::new(), &NoticeLatch::new());
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], routing_text());
    }

    #[test]
    fn the_system_device_name_follows_the_strips_label() {
        assert_eq!(system_device_name(None), "CachyQ (System)");
        let mut state = AppState { strips: vec![], buses: vec![], devices: vec![], streams: vec![], apps: vec![], quiet_apps: vec![], profile_name: String::new(), profiles: vec![], take_default_output: false, mini_mode: false, order: Default::default() };
        assert_eq!(system_device_name(Some(&state)), "CachyQ (System)");
        state.strips.push(strip(1, StripKind::Virtual, "Discord"));
        state.strips.push(strip(2, StripKind::Virtual, "SYSTEM"));
        assert_eq!(system_device_name(Some(&state)), "CachyQ (SYSTEM)");
    }

    fn strip(id: u32, kind: StripKind, label: &str) -> cachyq_protocol::StripState {
        use cachyq_protocol::{CompParams, EqParams, GateParams};
        cachyq_protocol::StripState {
            id,
            kind,
            label: label.into(),
            hw_key: None,
            online: true,
            gain_db: 0.0,
            mute: false,
            solo: false,
            routes: Default::default(),
            gate: GateParams::default(),
            comp: CompParams::default(),
            eq: EqParams::default(),
            mini: false,
            app_gains: Default::default(),
        }
    }
}
