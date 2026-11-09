//! Meter taps' accumulators, draining and frame assembly (chapter 20 §9,
//! chapter 40 §9).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use cachyq_protocol::{AppMeter, Levels};

/// The floor and the value of an empty slot, in dBFS.
pub const FLOOR_DB: f32 = -90.0;
/// Amplitudes at or below this read the floor.
const CUTOFF: f64 = 1e-4;

#[derive(Debug, Default, Clone, Copy)]
struct Channel {
    peak: f32,
    sum_sq: f64,
    count: u64,
}

/// Peak, sum of squares and count per channel since the last drain. Safe to
/// add to and drain from different threads: both take the same lock, so an
/// addition lands either wholly before or wholly after a drain.
#[derive(Debug, Default)]
pub struct Accumulator {
    channels: Mutex<[Channel; 2]>,
}

impl Accumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one buffer of interleaved samples; the first two channels count.
    pub fn add(&self, interleaved: &[f32], channels: usize) {
        if channels == 0 {
            return;
        }
        let mut acc = self.channels.lock().unwrap_or_else(|e| e.into_inner());
        for frame in interleaved.chunks_exact(channels) {
            for (c, &s) in acc.iter_mut().zip(frame) {
                let a = s.abs();
                if a > c.peak {
                    c.peak = a;
                }
                c.sum_sq += (s as f64) * (s as f64);
                c.count += 1;
            }
        }
    }

    /// Reads and resets: [peak L, peak R, RMS L, RMS R] in dBFS.
    pub fn drain(&self) -> Levels {
        let [l, r] = {
            let mut acc = self.channels.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *acc)
        };
        let rms = |c: &Channel| if c.count == 0 { FLOOR_DB } else { to_dbfs((c.sum_sq / c.count as f64).sqrt()) };
        [to_dbfs(l.peak as f64), to_dbfs(r.peak as f64), rms(&l), rms(&r)]
    }
}

/// D(a) of chapter 40 §9.2.
pub fn to_dbfs(amplitude: f64) -> f32 {
    if !(amplitude > CUTOFF) {
        FLOOR_DB
    } else {
        (20.0 * amplitude.log10()).max(FLOOR_DB as f64) as f32
    }
}

/// The whole 32-bit float samples in a tap buffer. Trailing bytes that do not
/// make a whole sample are ignored. Samples are copied out byte by byte, so a
/// buffer that does not start on a 4-byte boundary reads correctly too.
pub fn samples_from_bytes(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(4).map(|c| f32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect()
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
        let n = self.next;
        self.next = n.wrapping_add(1);
        n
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
    pub fn push(&mut self, tap: Option<Arc<Accumulator>>) {
        self.slots.push(tap);
    }
    pub fn remove(&mut self, index: usize) {
        if index < self.slots.len() {
            self.slots.remove(index);
        }
    }
    /// Replaces the tap in one slot.
    pub fn set(&mut self, index: usize, tap: Option<Arc<Accumulator>>) {
        if let Some(s) = self.slots.get_mut(index) {
            *s = tap;
        }
    }
    pub fn clear(&mut self) {
        self.slots.clear();
    }
    pub fn len(&self) -> usize {
        self.slots.len()
    }
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
    /// One entry per slot; an empty slot reads the floor on all four.
    pub fn drain(&self) -> Vec<Levels> {
        self.slots.iter().map(|s| s.as_ref().map_or([FLOOR_DB; 4], |a| a.drain())).collect()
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
pub fn app_entries(streams: &[StreamLevels]) -> Vec<AppMeter> {
    let mut merged: BTreeMap<(u32, &str), Levels> = BTreeMap::new();
    for s in streams {
        merged
            .entry((s.strip, s.app.as_str()))
            .and_modify(|l| {
                for (a, b) in l.iter_mut().zip(s.levels) {
                    *a = a.max(b);
                }
            })
            .or_insert(s.levels);
    }
    merged.into_iter().map(|((strip, app), levels)| AppMeter { strip, app: app.to_owned(), levels }).collect()
}
