//! The stand-in for the audio thread (W3 builds the real one).
//!
//! It takes the control thread's change messages and does nothing with
//! them: no audio moves and every meter reads as silence. It exists so the
//! control thread has its final shape now, and W3 can swap in the real
//! thread behind the same `AudioLink`.

use cachyq_protocol::Levels;

use crate::meter::FLOOR_DB;

use super::seams::{AudioChange, AudioLink};

#[derive(Debug, Default)]
pub struct StandIn {
    strips: usize,
    buses: usize,
}

impl AudioLink for StandIn {
    fn send(&mut self, change: AudioChange) {
        if let AudioChange::Mixer { strips, buses } = &change {
            self.strips = strips.len();
            self.buses = buses.len();
        }
    }

    fn drain_meters(&mut self) -> (Vec<Levels>, Vec<Levels>) {
        let silent = [FLOOR_DB; 4];
        (vec![silent; self.strips], vec![silent; self.buses])
    }
}
