//! The latest state snapshot, which "get state" returns (chapter 30 §7.2).

use std::sync::Mutex;
use std::time::Duration;

use cachyq_protocol::AppState;

#[derive(Debug, Default)]
pub struct LatestState {
    latest: Mutex<Option<AppState>>,
}

impl LatestState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn store(&self, _state: AppState) {
        todo!("B3: chapter 30 §7.3")
    }

    /// Forgets the snapshot (a reconnect begins).
    pub fn clear(&self) {
        todo!("B3: chapter 30 §7.14")
    }

    pub fn current(&self) -> Option<AppState> {
        let _ = &self.latest;
        todo!("B3: chapter 30 §7.2")
    }

    /// The snapshot, waiting for one as "get state" does: up to 50 checks
    /// 100 ms apart, then `ENGINE_NOT_READY`. `sleep` does the waiting.
    pub fn get_waiting(&self, _sleep: impl FnMut(Duration)) -> Result<AppState, String> {
        todo!("B3: chapter 30 §7.2")
    }
}
