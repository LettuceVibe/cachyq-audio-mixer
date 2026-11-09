//! The engine's building blocks driven one at a time, for the tier-A tests
//! (chapter 90 §4): load one strip or bus module, make or drop the links of
//! one route through the link reconciler, attach a meter tap, write and read
//! `Props`, and play a test tone. It is the test's own PipeWire client, with
//! its own loop, and runs nothing of the whole engine.
//!
//! Only the private-daemon tests use it. B1 fixes the shape the tests call;
//! B2 fills it in (and may reshape it, updating `tests/audio.rs` with it).

use std::sync::Arc;
use std::time::Duration;

use cachyq_protocol::{BusState, Levels, StripState};

use crate::meter::Accumulator;
use crate::params::{DecodedProps, Props};

/// A loaded strip or bus module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleKey(pub u32);

/// A test tone: a playback stream of a 1 kHz sine, 32-bit float at 48 kHz,
/// that nothing links automatically.
#[derive(Debug, Clone, PartialEq)]
pub struct ToneSpec {
    /// Peak amplitude of the sine, 0…1.
    pub amplitude: f32,
    /// The stream's node name, so a test can route it.
    pub node_name: String,
    /// Extra stream properties (e.g. `application.name`).
    pub props: Vec<(String, String)>,
    /// Channels it starts with: 2 (FL, FR), or 1 (FL only) …
    pub channels: u32,
    /// … in which case the FR port is added after this delay (E-44).
    pub add_fr_after: Option<Duration>,
}

impl ToneSpec {
    /// A stereo tone with the given amplitude and node name.
    pub fn stereo(amplitude: f32, node_name: &str) -> Self {
        ToneSpec { amplitude, node_name: node_name.to_owned(), props: Vec::new(), channels: 2, add_fr_after: None }
    }
}

/// A playing test tone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToneKey(pub u32);

/// The test's own connection to the daemon, with the building blocks.
pub struct Bench {
    _private: (),
}

impl Bench {
    /// Connects to the daemon named by `PIPEWIRE_REMOTE` and follows its registry.
    pub fn connect() -> Bench {
        todo!("B2: tier-A bench connection (chapter 20 §1.2)")
    }

    /// Loads one strip's filter-chain module (chapter 20 §2, §5); an error for a
    /// module that cannot be loaded (N-11).
    pub fn load_strip(&mut self, _strip: &StripState) -> Result<ModuleKey, String> {
        todo!("B2: load a strip module (chapter 20 §5)")
    }

    /// Loads one bus's filter-chain module.
    pub fn load_bus(&mut self, _bus: &BusState) -> Result<ModuleKey, String> {
        todo!("B2: load a bus module (chapter 20 §5)")
    }

    pub fn unload(&mut self, _module: ModuleKey) {
        todo!("B2: unload a module")
    }

    /// Wants (or stops wanting) the links of one route, output node → input
    /// node, and lets the reconciler make or remove them (chapter 20 §7).
    pub fn set_route(&mut self, _output_node: &str, _input_node: &str, _on: bool) {
        todo!("B2: route through the link reconciler (chapter 20 §7)")
    }

    /// Creates a passive meter tap named `tap_name` on a node's output
    /// (chapter 20 §9).
    pub fn tap(&mut self, _tap_name: &str, _node: &str) -> Arc<Accumulator> {
        todo!("B2: meter tap (chapter 20 §9)")
    }

    /// Writes `Props` to a node (chapter 20 §8).
    pub fn write(&mut self, _node: &str, _props: &Props) {
        todo!("B2: Props write (chapter 20 §8)")
    }

    /// Reads a node's current `Props`.
    pub fn read(&mut self, _node: &str) -> Option<DecodedProps> {
        todo!("B2: Props read")
    }

    /// Starts a test tone.
    pub fn tone(&mut self, _spec: &ToneSpec) -> ToneKey {
        todo!("B2: test tone stream")
    }

    pub fn stop_tone(&mut self, _tone: ToneKey) {
        todo!("B2: stop a test tone")
    }

    /// Runs the loop for a while, handling registry events and reconciling.
    pub fn run_for(&mut self, _time: Duration) {
        todo!("B2: run the bench's loop")
    }

    /// A measurement (chapter 90 §4): drain the tap, run for the window,
    /// drain again.
    pub fn measure(&mut self, tap: &Accumulator, window: Duration) -> Levels {
        let _ = tap.drain();
        self.run_for(window);
        tap.drain()
    }
}
