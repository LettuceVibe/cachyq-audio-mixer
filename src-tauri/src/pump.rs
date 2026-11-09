//! Forwarding engine events to the interface (chapter 30 §7.3).

use std::sync::mpsc::Receiver;

use cachyq_protocol::{AppState, EngineEvent, MeterFrame};

use crate::state_cell::LatestState;

/// Where forwarded events go (the window, or a test).
pub trait Emitter {
    fn state(&self, state: &AppState);
    fn meters(&self, frame: &MeterFrame);
}

/// Forwards every event until the engine's stream ends, storing each snapshot
/// in `latest` before emitting it. Returns whether any snapshot was seen.
pub fn run_pump(events: Receiver<EngineEvent>, latest: &LatestState, emit: &dyn Emitter) -> bool {
    let mut saw_snapshot = false;
    // `recv` fails only once the engine has dropped its sender, which it does
    // last, after releasing everything.
    while let Ok(event) = events.recv() {
        match event {
            EngineEvent::State(state) => {
                latest.store(state.clone());
                saw_snapshot = true;
                emit.state(&state);
            }
            EngineEvent::Meters(frame) => emit.meters(&frame),
        }
    }
    saw_snapshot
}
