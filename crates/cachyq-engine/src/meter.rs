//! Meter taps' accumulators, draining and frame assembly (chapter 20 §9,
//! chapter 40 §9).

use std::sync::Arc;

use cachyq_protocol::{AppMeter, Levels};

/// The floor and the value of an empty slot, in dBFS.
pub const FLOOR_DB: f32 = -90.0;

/// Peak, sum of squares and count per channel since the last drain. Safe to
/// add to and drain from different threads.
#[derive(Debug, Default)]
pub struct Accumulator {
    _private: (),
}

impl Accumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one buffer of interleaved samples; the first two channels count.
    pub fn add(&self, _interleaved: &[f32], _channels: usize) {
        todo!("B2: chapter 40 §9.1")
    }

    /// Reads and resets: [peak L, peak R, RMS L, RMS R] in dBFS.
    pub fn drain(&self) -> Levels {
        todo!("B2: chapter 40 §9.2")
    }
}

/// D(a) of chapter 40 §9.2.
pub fn to_dbfs(_amplitude: f64) -> f32 {
    todo!("B2: chapter 40 §9.2")
}

/// The whole 32-bit float samples in a tap buffer. A buffer that cannot be
/// read as floats directly may yield nothing; it must never crash.
pub fn samples_from_bytes(_bytes: &[u8]) -> Vec<f32> {
    todo!("B2: chapter 20 §9.2")
}

/// The frame sequence number: +1 per drain, wrapping.
#[derive(Debug, Clone, Default)]
pub struct FrameCounter {
    next: u32,
}

impl FrameCounter {
    /// A counter whose next value is `next`.
    pub fn starting_at(next: u32) -> Self {
        FrameCounter { next }
    }

    /// The number for this drain.
    pub fn take(&mut self) -> u32 {
        let _ = self.next;
        todo!("B2: chapter 20 §9.3")
    }
}

/// Tap slots kept in list order; a slot is empty when its tap failed.
#[derive(Debug, Default)]
pub struct TapSlots {
    slots: Vec<Option<Arc<Accumulator>>>,
}

impl TapSlots {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(&mut self, _tap: Option<Arc<Accumulator>>) {
        todo!("B2: chapter 20 §9.3")
    }
    pub fn remove(&mut self, _index: usize) {
        todo!("B2: chapter 20 §9.3")
    }
    pub fn len(&self) -> usize {
        self.slots.len()
    }
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
    /// One entry per slot; an empty slot reads the floor on all four.
    pub fn drain(&self) -> Vec<Levels> {
        todo!("B2: chapter 20 §9.3")
    }
}

/// One drained program stream on a mini strip.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamLevels {
    pub strip: u32,
    pub app: String,
    pub levels: Levels,
}

/// The frame's apps list: per (strip, app) the maximum of each value over its
/// streams, ordered by strip id then app id.
pub fn app_entries(_streams: &[StreamLevels]) -> Vec<AppMeter> {
    todo!("B2: chapter 20 §9.3")
}
