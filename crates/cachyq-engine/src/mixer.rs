//! The mixer's state logic without PipeWire: starter layouts, adding and
//! removing strips and buses, device choices, effective mutes and reset
//! (chapter 20 §4, §8, §10; chapter 30 §3.2). The engine applies each
//! returned `Outcome` to the graph.

use cachyq_protocol::{BusId, BusState, RackOrder, StripKind, StripState, Target};

/// The devices the logic may choose from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Devices {
    /// Node names of the hardware sinks present.
    pub sinks: Vec<String>,
    /// Node names of the hardware sources present.
    pub sources: Vec<String>,
    /// The system default sink, when known and present.
    pub default_sink: Option<String>,
    /// The system default source, when known and present.
    pub default_source: Option<String>,
}

/// The two starter-layout shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Full,
    Mini,
}

/// When the profile must be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Save {
    No,
    Debounce,
    Now,
}

/// A value to send to a control node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Write {
    Volume(Target),
    Mute(Target),
    Gate(u32),
    Comp(u32),
    Eq(u32),
    Limiter(BusId),
}

/// What a change asks of the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// A state snapshot is sent.
    pub snapshot: bool,
    pub save: Save,
    /// Modules to unload and load again.
    pub reload: Vec<Target>,
    /// Values written to control nodes.
    pub writes: Vec<Write>,
}

/// The full or Mini starter layout for the devices present (chapter 20 §4).
pub fn starter_layout(_shape: Shape, _devices: &Devices) -> (Vec<StripState>, Vec<BusState>) {
    todo!("B2: chapter 20 §4")
}

/// The lowest pair number no bus uses, if any.
pub fn next_pair(_buses: &[BusId]) -> Option<u8> {
    todo!("B2: chapter 20 §2.4")
}

/// Strips, buses and the rack order, as the engine holds them.
#[derive(Debug, Clone, PartialEq)]
pub struct Mixer {
    pub strips: Vec<StripState>,
    pub buses: Vec<BusState>,
    pub order: RackOrder,
}

impl Mixer {
    pub fn new(strips: Vec<StripState>, buses: Vec<BusState>) -> Self {
        Mixer { strips, buses, order: RackOrder::default() }
    }

    pub fn strip(&self, id: u32) -> Option<&StripState> {
        self.strips.iter().find(|s| s.id == id)
    }

    pub fn bus(&self, id: BusId) -> Option<&BusState> {
        self.buses.iter().find(|b| b.id == id)
    }

    pub fn add_strip(&mut self, _kind: StripKind, _mini: bool, _devices: &Devices) -> Outcome {
        todo!("B2: chapter 20 §10.1")
    }

    pub fn remove_strip(&mut self, _id: u32) -> Outcome {
        todo!("B2: chapter 20 §10.2")
    }

    pub fn add_bus_pair(&mut self, _devices: &Devices) -> Outcome {
        todo!("B2: chapter 20 §10.3")
    }

    pub fn add_bus(&mut self, _id: BusId, _devices: &Devices) -> Outcome {
        todo!("B2: chapter 20 §10.3")
    }

    pub fn remove_bus_pair(&mut self, _n: u8) -> Outcome {
        todo!("B2: chapter 20 §10.3")
    }

    pub fn remove_bus(&mut self, _id: BusId) -> Outcome {
        todo!("B2: chapter 20 §10.3")
    }

    pub fn set_strip_device(&mut self, _id: u32, _device: Option<String>, _devices: &Devices) -> Outcome {
        todo!("B2: chapter 20 §10.4")
    }

    pub fn set_bus_target(&mut self, _id: BusId, _device: Option<String>, _devices: &Devices) -> Outcome {
        todo!("B2: chapter 20 §10.4")
    }

    pub fn set_mute(&mut self, _target: Target, _on: bool) -> Outcome {
        todo!("B2: chapter 20 §8")
    }

    pub fn set_solo(&mut self, _strip: u32, _on: bool) -> Outcome {
        todo!("B2: chapter 20 §8")
    }

    /// Every strip's effective mute, in strip order.
    pub fn effective_strip_mutes(&self) -> Vec<(u32, bool)> {
        todo!("B2: chapter 20 §8")
    }

    /// Every bus's mute as written (solo never affects buses).
    pub fn bus_mutes(&self) -> Vec<(BusId, bool)> {
        todo!("B2: chapter 20 §8")
    }

    pub fn reset_strip(&mut self, _id: u32) -> Outcome {
        todo!("B2: chapter 20 §8, chapter 30 §3.2")
    }
}
