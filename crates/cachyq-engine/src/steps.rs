//! The start-step record (chapter 20 §1, owner decision 2026-11-10;
//! diagnostic only). The engine records the step it enters; the shell reads
//! the record from its own thread and logs it at a start retry, a failed
//! reconnect attempt, and before a restart after a stuck engine (chapter 30
//! §7.17). Nothing of it crosses the interface boundary.
//!
//! On Windows the record also starts one step earlier, at "opening the
//! driver", and carries the reason a start failed (chapter 70 §2.1), so the
//! shell can name it in its notification. Beside it sits the policy report:
//! whether per-app routing and the default-output takeover are available on
//! this run (chapter 70 §2.8).

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// The steps, in the order of chapter 20 §1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum StartStep {
    /// Windows only: opening the driver's control handle and sending Hello.
    OpeningDriver = 0,
    /// On Windows this step enumerates the devices.
    Connecting,
    FirstEnumeration,
    MetadataRoundTrip,
    WaitingForLeftovers,
    LoadingModules,
    Taps,
    RoutesAndLinks,
    Settling,
    Saving,
    FirstSnapshot,
    Running,
    ShuttingDown,
}

impl StartStep {
    const ALL: [StartStep; 13] = [
        StartStep::OpeningDriver,
        StartStep::Connecting,
        StartStep::FirstEnumeration,
        StartStep::MetadataRoundTrip,
        StartStep::WaitingForLeftovers,
        StartStep::LoadingModules,
        StartStep::Taps,
        StartStep::RoutesAndLinks,
        StartStep::Settling,
        StartStep::Saving,
        StartStep::FirstSnapshot,
        StartStep::Running,
        StartStep::ShuttingDown,
    ];

    /// The name the shell's log line uses.
    pub fn name(self) -> &'static str {
        match self {
            StartStep::OpeningDriver => "opening the driver",
            StartStep::Connecting => "connecting",
            StartStep::FirstEnumeration => "first enumeration",
            StartStep::MetadataRoundTrip => "metadata round trip",
            StartStep::WaitingForLeftovers => "waiting for leftover nodes",
            StartStep::LoadingModules => "loading modules",
            StartStep::Taps => "taps",
            StartStep::RoutesAndLinks => "routes and links",
            StartStep::Settling => "settling",
            StartStep::Saving => "saving",
            StartStep::FirstSnapshot => "first snapshot",
            StartStep::Running => "running",
            StartStep::ShuttingDown => "shutting down",
        }
    }

    fn from_u8(n: u8) -> StartStep {
        StartStep::ALL.get(usize::from(n)).copied().unwrap_or(StartStep::ShuttingDown)
    }
}

/// The step an engine is in and when it entered it. Shared between the
/// engine thread (writer) and the shell (reader); reading never blocks.
#[derive(Debug)]
pub struct StepRecord {
    epoch: Instant,
    step: AtomicU8,
    /// Milliseconds after `epoch` at which `step` was entered.
    since_ms: AtomicU64,
    /// Why the start failed: 0 for none, else a `StartFailure` code.
    failure: AtomicU8,
}

impl Default for StepRecord {
    fn default() -> Self {
        Self::new()
    }
}

impl StepRecord {
    /// A record at "connecting", entered now: the PipeWire engine's first
    /// step.
    pub fn new() -> Self {
        Self::starting_at(StartStep::Connecting)
    }

    /// A record at "opening the driver", entered now: the native engine's
    /// first step (chapter 70 §2.1).
    pub fn opening_driver() -> Self {
        Self::starting_at(StartStep::OpeningDriver)
    }

    fn starting_at(step: StartStep) -> Self {
        StepRecord {
            epoch: Instant::now(),
            step: AtomicU8::new(step as u8),
            since_ms: AtomicU64::new(0),
            failure: AtomicU8::new(0),
        }
    }

    /// Records why the start failed. The step stays where it was, so the
    /// record names the step that failed and the reason together. The
    /// first reason recorded stands.
    pub fn fail(&self, why: StartFailure) {
        let _ = self.failure.compare_exchange(0, why as u8, Ordering::AcqRel, Ordering::Acquire);
    }

    /// The reason the start failed, if it did.
    pub fn failure(&self) -> Option<StartFailure> {
        StartFailure::from_u8(self.failure.load(Ordering::Acquire))
    }

    /// Enters `step`. Steps only go forward: a later build passing through
    /// an earlier step records nothing, so after "running" the only further
    /// step is "shutting down".
    pub fn enter(&self, step: StartStep) {
        if (step as u8) <= self.step.load(Ordering::Acquire) {
            return;
        }
        let at = u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
        // The time first, so a reader that sees the new step sees its time.
        self.since_ms.store(at, Ordering::Release);
        self.step.store(step as u8, Ordering::Release);
    }

    /// The current step and how long the engine has been in it.
    pub fn read(&self) -> (StartStep, Duration) {
        let step = StartStep::from_u8(self.step.load(Ordering::Acquire));
        let since = Duration::from_millis(self.since_ms.load(Ordering::Acquire));
        (step, self.epoch.elapsed().saturating_sub(since))
    }
}

/// Why an engine could not start (chapter 70 §2.1, "Driver unavailable").
/// Recorded with the step it happened in; the shell reads it to word its
/// one notification per launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum StartFailure {
    /// The control interface does not exist: the driver is not installed,
    /// or Windows did not load it (test signing off, signature refused).
    DriverMissing = 1,
    /// The control handle stayed held for the whole retry (2 s): another
    /// cachyq-audio-mixer has it, usually another user's on the same computer.
    DriverInUse = 2,
    /// The driver answered Hello with another contract version: a broken
    /// install.
    DriverVersion = 3,
    /// The control handle could not be opened for any other reason.
    DriverOther = 4,
}

impl StartFailure {
    /// A short name for log lines.
    pub fn name(self) -> &'static str {
        match self {
            StartFailure::DriverMissing => "driver not installed or not loaded",
            StartFailure::DriverInUse => "in use",
            StartFailure::DriverVersion => "contract version mismatch",
            StartFailure::DriverOther => "driver could not be opened",
        }
    }

    fn from_u8(n: u8) -> Option<StartFailure> {
        match n {
            1 => Some(StartFailure::DriverMissing),
            2 => Some(StartFailure::DriverInUse),
            3 => Some(StartFailure::DriverVersion),
            4 => Some(StartFailure::DriverOther),
            _ => None,
        }
    }
}

/// Whether one of the two policy interfaces of chapter 70 §2.8 can be used
/// on this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Availability {
    /// Not detected yet (the engine is still starting).
    Unknown = 0,
    Available = 1,
    /// Not available: detection failed, the test switch is set, a call
    /// failed after detection, or (for routing, in the first Windows
    /// release) no source for the interface is cleared.
    Unavailable = 2,
}

impl Availability {
    fn from_u8(n: u8) -> Availability {
        match n {
            1 => Availability::Available,
            2 => Availability::Unavailable,
            _ => Availability::Unknown,
        }
    }
}

/// Per-app routing and the default-output takeover: available or not on
/// this run. Written by the engine, read by the shell from any thread
/// without blocking; nothing of it crosses the interface boundary.
#[derive(Debug)]
pub struct PolicyReport {
    routing: AtomicU8,
    takeover: AtomicU8,
    /// A move, release or assign arrived while routing was unavailable.
    routing_asked: AtomicBool,
}

impl Default for PolicyReport {
    fn default() -> Self {
        Self::new()
    }
}

impl PolicyReport {
    /// Both unknown, until the engine detects them.
    pub fn new() -> Self {
        PolicyReport { routing: AtomicU8::new(0), takeover: AtomicU8::new(0), routing_asked: AtomicBool::new(false) }
    }

    /// Both available: PipeWire offers both through its own interfaces.
    pub fn all_available() -> Self {
        let r = Self::new();
        r.set_routing(Availability::Available);
        r.set_takeover(Availability::Available);
        r
    }

    pub fn routing(&self) -> Availability {
        Availability::from_u8(self.routing.load(Ordering::Acquire))
    }

    pub fn takeover(&self) -> Availability {
        Availability::from_u8(self.takeover.load(Ordering::Acquire))
    }

    pub fn set_routing(&self, a: Availability) {
        self.routing.store(a as u8, Ordering::Release);
    }

    pub fn set_takeover(&self, a: Availability) {
        self.takeover.store(a as u8, Ordering::Release);
    }

    /// The engine notes a routing command it could not carry out.
    pub fn note_routing_asked(&self) {
        self.routing_asked.store(true, Ordering::Release);
    }

    /// Whether the shell should show the routing notification now: routing
    /// is unavailable, someone has routed this launch, and `latch` has not
    /// been told yet (chapter 70 §2.8: one per launch, at the first move,
    /// release or assign). True at most once per latch.
    pub fn routing_notice_due(&self, latch: &NoticeLatch) -> bool {
        self.routing() == Availability::Unavailable
            && self.routing_asked.load(Ordering::Acquire)
            && !latch.routing.swap(true, Ordering::AcqRel)
    }

    /// Whether the shell should show the takeover notification now: the
    /// takeover is unavailable and `latch` has not been told yet. True at
    /// most once per latch.
    pub fn takeover_notice_due(&self, latch: &NoticeLatch) -> bool {
        self.takeover() == Availability::Unavailable && !latch.takeover.swap(true, Ordering::AcqRel)
    }
}

/// Which of the two policy notifications this launch has shown. A launch
/// can run several engines (start retries, reconnects), so the latch lives
/// outside them: the shell uses [`LAUNCH_NOTICES`].
#[derive(Debug, Default)]
pub struct NoticeLatch {
    routing: AtomicBool,
    takeover: AtomicBool,
}

impl NoticeLatch {
    pub const fn new() -> Self {
        NoticeLatch { routing: AtomicBool::new(false), takeover: AtomicBool::new(false) }
    }
}

/// The process's latch: one of each notification per launch.
pub static LAUNCH_NOTICES: NoticeLatch = NoticeLatch::new();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_at_connecting_and_only_goes_forward() {
        let r = StepRecord::new();
        assert_eq!(r.read().0, StartStep::Connecting);
        r.enter(StartStep::LoadingModules);
        assert_eq!(r.read().0, StartStep::LoadingModules);
        r.enter(StartStep::FirstEnumeration);
        assert_eq!(r.read().0, StartStep::LoadingModules, "never backwards");
        r.enter(StartStep::Running);
        r.enter(StartStep::Taps);
        assert_eq!(r.read().0, StartStep::Running);
        r.enter(StartStep::ShuttingDown);
        assert_eq!(r.read().0, StartStep::ShuttingDown);
    }

    #[test]
    fn reports_the_time_in_the_step() {
        let r = StepRecord::new();
        std::thread::sleep(Duration::from_millis(30));
        r.enter(StartStep::Settling);
        let (_, d) = r.read();
        assert!(d < Duration::from_millis(30), "{d:?}");
        std::thread::sleep(Duration::from_millis(20));
        assert!(r.read().1 >= Duration::from_millis(20));
    }

    #[test]
    fn the_native_record_starts_at_opening_the_driver() {
        let r = StepRecord::opening_driver();
        assert_eq!(r.read().0, StartStep::OpeningDriver);
        assert_eq!(r.read().0.name(), "opening the driver");
        r.enter(StartStep::Connecting);
        assert_eq!(r.read().0, StartStep::Connecting);
        assert!(StepRecord::new().read().0 == StartStep::Connecting, "Linux starts at connecting");
    }

    #[test]
    fn a_failure_keeps_its_step_and_the_first_reason() {
        let r = StepRecord::opening_driver();
        assert_eq!(r.failure(), None);
        r.fail(StartFailure::DriverInUse);
        r.fail(StartFailure::DriverMissing);
        assert_eq!(r.failure(), Some(StartFailure::DriverInUse));
        assert_eq!(r.read().0, StartStep::OpeningDriver);
        for f in [StartFailure::DriverMissing, StartFailure::DriverInUse, StartFailure::DriverVersion, StartFailure::DriverOther] {
            assert_eq!(StartFailure::from_u8(f as u8), Some(f));
        }
    }

    #[test]
    fn the_policy_report_starts_unknown() {
        let p = PolicyReport::new();
        assert_eq!((p.routing(), p.takeover()), (Availability::Unknown, Availability::Unknown));
        p.set_takeover(Availability::Unavailable);
        assert_eq!(p.takeover(), Availability::Unavailable);
        let all = PolicyReport::all_available();
        assert_eq!((all.routing(), all.takeover()), (Availability::Available, Availability::Available));
    }

    #[test]
    fn each_notice_is_due_once_per_latch() {
        let latch = NoticeLatch::new();
        let p = PolicyReport::new();
        assert!(!p.takeover_notice_due(&latch), "unknown is not unavailable");
        p.set_routing(Availability::Unavailable);
        p.set_takeover(Availability::Unavailable);
        assert!(!p.routing_notice_due(&latch), "nobody routed yet");
        p.note_routing_asked();
        assert!(p.routing_notice_due(&latch));
        assert!(!p.routing_notice_due(&latch));
        assert!(p.takeover_notice_due(&latch));
        // A second engine in the same launch is not told again.
        let next = PolicyReport::new();
        next.set_takeover(Availability::Unavailable);
        assert!(!next.takeover_notice_due(&latch));
        let ok = PolicyReport::all_available();
        ok.note_routing_asked();
        assert!(!ok.routing_notice_due(&NoticeLatch::new()));
    }

    #[test]
    fn every_step_has_a_distinct_name_in_order() {
        let names: Vec<_> = StartStep::ALL.iter().map(|s| s.name()).collect();
        let mut dedup = names.clone();
        dedup.dedup();
        assert_eq!(names.len(), dedup.len());
        for (i, s) in StartStep::ALL.iter().enumerate() {
            assert_eq!(*s as usize, i);
            assert_eq!(StartStep::from_u8(i as u8), *s);
        }
    }
}
