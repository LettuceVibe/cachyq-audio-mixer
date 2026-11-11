//! The start-step record (chapter 20 §1, owner decision 2026-11-10;
//! diagnostic only). The engine records the step it enters; the shell reads
//! the record from its own thread and logs it at a start retry, a failed
//! reconnect attempt, and before a restart after a stuck engine (chapter 30
//! §7.17). Nothing of it crosses the interface boundary.

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// The steps, in the order of chapter 20 §1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum StartStep {
    Connecting = 0,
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
    const ALL: [StartStep; 12] = [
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
}

impl Default for StepRecord {
    fn default() -> Self {
        Self::new()
    }
}

impl StepRecord {
    /// A record at "connecting", entered now.
    pub fn new() -> Self {
        StepRecord { epoch: Instant::now(), step: AtomicU8::new(StartStep::Connecting as u8), since_ms: AtomicU64::new(0) }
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
