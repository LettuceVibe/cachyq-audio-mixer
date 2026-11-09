//! The latest state snapshot, which "get state" returns (chapter 30 §7.2).

use std::sync::Mutex;
use std::time::Duration;

use cachyq_protocol::AppState;

use crate::ENGINE_NOT_READY;

/// How often "get state" looks for a first snapshot, and how many times.
const CHECK_EVERY: Duration = Duration::from_millis(100);
const CHECKS: usize = 50;

#[derive(Debug, Default)]
pub struct LatestState {
    latest: Mutex<Option<AppState>>,
}

impl LatestState {
    pub fn new() -> Self {
        Self::default()
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<AppState>> {
        // A panic elsewhere while holding the lock leaves a whole snapshot or
        // none, so the value is still usable.
        self.latest.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn store(&self, state: AppState) {
        *self.slot() = Some(state);
    }

    /// Forgets the snapshot (a reconnect begins).
    pub fn clear(&self) {
        *self.slot() = None;
    }

    pub fn current(&self) -> Option<AppState> {
        self.slot().clone()
    }

    /// The snapshot, waiting for one as "get state" does: up to 50 checks
    /// 100 ms apart, then `ENGINE_NOT_READY`. `sleep` does the waiting.
    pub fn get_waiting(&self, mut sleep: impl FnMut(Duration)) -> Result<AppState, String> {
        for _ in 0..CHECKS {
            if let Some(s) = self.current() {
                return Ok(s);
            }
            sleep(CHECK_EVERY);
        }
        self.current().ok_or_else(|| ENGINE_NOT_READY.to_string())
    }
}
