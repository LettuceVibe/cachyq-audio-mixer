//! Hardware streams on the engine's clock (chapter 70 §2.4).
//!
//! A hardware device runs at its own rate on its own crystal. Each open
//! stream therefore passes, on the audio thread, through a resampler that
//! converts between the device's rate and the engine's 48 000 Hz and, by
//! nudging its ratio by at most ±1 000 parts per million, absorbs the drift
//! between the two clocks. A slow controller steers the ratio from how full
//! the stream's ring is.
//!
//! **What "how full" means here.** A device moves a whole period at a time,
//! so the number of frames in the ring at the moment of a block depends on
//! how long ago the device's last event was, and that phase wanders as the
//! clocks drift. The controller therefore works on a fill that counts the
//! frames in flight as well: the ring's content plus (for capture) what the
//! device has gathered since its last event, or minus (for render) what it
//! has played since. That value moves smoothly; its set point is chosen so
//! that the ring holds, on average and with the resampler's own delay
//! counted in, two engine periods at its fullest moment in a block (before
//! the audio thread reads a capture ring, after it writes a render ring).
//!
//! Nothing here waits, allocates or calls the system once built.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;

use audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{
    calculate_cutoff, Async, FixedAsync, Indexing, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};

use super::device::{CaptureStream, RenderStream, StreamFormat, StreamShared};
use super::rt::{Consumer, Producer};

/// The engine's rate and block.
pub const ENGINE_RATE: f64 = 48_000.0;
pub const BLOCK: usize = 480;
const BLOCK_SECONDS: f64 = BLOCK as f64 / ENGINE_RATE;

/// The furthest the ratio moves from nominal.
pub const MAX_ADJUST: f64 = 1_000e-6;

/// The ring's aim, in engine periods, the resampler's delay included.
pub const TARGET_PERIODS: f64 = 2.0;

/// The least room kept between the ring and running dry, in seconds, when a
/// device's period is too long for the two-period aim.
const FLOOR_MARGIN: f64 = 0.001;
/// Device periods a render ring is given beyond its set point when its
/// stream starts (measured on a real stream, W7's finding 11).
const START_PERIODS: f64 = 2.0;
/// Blocks a render stream's start lasts.
const SETTLE_BLOCKS: u32 = 10;

/// Length of the interpolation filter, in input frames (at unity ratio).
const SINC_LEN: usize = 128;

// ---------------------------------------------------------------------------
// The controller
// ---------------------------------------------------------------------------

/// Turns a fill error into a ratio correction. Proportional plus integral:
/// the integral learns the constant drift between the two clocks, so the
/// fill settles on its set point and not beside it. The loop is slow on
/// purpose (a natural period of about a minute, critically damped): the
/// error it sees carries the jitter of the device thread's wake-ups, and a
/// fast loop would turn that into audible pitch wobble.
#[derive(Debug, Clone, Default)]
pub struct Controller {
    smoothed: f64,
    integral: f64,
}

impl Controller {
    const PROPORTIONAL: f64 = 0.2; // per second
    const INTEGRAL: f64 = 0.01; // per second squared
    const SMOOTHING: f64 = BLOCK_SECONDS / 0.5;

    /// One block's update. `error` is the fill above its set point, in
    /// seconds of audio. Answers the fraction by which the stream should
    /// run faster through the ring (positive: too full), within
    /// ±[`MAX_ADJUST`].
    pub fn update(&mut self, error: f64) -> f64 {
        self.smoothed += (error - self.smoothed) * Self::SMOOTHING;
        let wanted = Self::PROPORTIONAL * self.smoothed + self.integral;
        let adjust = wanted.clamp(-MAX_ADJUST, MAX_ADJUST);
        // Stop learning while the output is pinned and the error would
        // push it further: otherwise the integral runs away during a
        // disturbance it cannot correct.
        if wanted == adjust || (wanted > 0.0) != (self.smoothed > 0.0) {
            self.integral =
                (self.integral + Self::INTEGRAL * self.smoothed * BLOCK_SECONDS).clamp(-MAX_ADJUST, MAX_ADJUST);
        }
        adjust
    }

    /// After the ring was put back on its set point by force: the error is
    /// gone, the learnt drift is still true.
    pub fn settle(&mut self) {
        self.smoothed = 0.0;
    }
}

/// What a stream's resampler counts, for the control thread to log and the
/// tests to read.
#[derive(Debug, Default)]
pub struct FeedCounters {
    /// Blocks in which the ring ran short and silence filled the gap.
    pub underruns: AtomicU64,
    /// Times the ring was put back on its set point by dropping audio.
    pub resyncs: AtomicU64,
    /// How far the device's clock runs off the engine's, as the controller
    /// now corrects for it, in parts per billion (positive: the device is
    /// fast).
    pub drift_ppb: AtomicI64,
    /// Frames in the ring at its fullest moment in the last block.
    pub fill: AtomicI64,
}

fn sinc(ratio: f64, fixed: FixedAsync) -> Result<Async<f32>, String> {
    let window = WindowFunction::BlackmanHarris2;
    let parameters = SincInterpolationParameters {
        sinc_len: SINC_LEN,
        f_cutoff: calculate_cutoff::<f32>(SINC_LEN, window),
        oversampling_factor: 256,
        interpolation: SincInterpolationType::Linear,
        window,
    };
    // Room to move ten times as far as the controller ever asks.
    Async::<f32>::new_sinc(ratio, 1.0 + 10.0 * MAX_ADJUST, &parameters, BLOCK, 2, fixed)
        .map_err(|e| format!("building the resampler: {e}"))
}

/// The in-flight part of a fill: frames a device moves in the time since
/// its last event, never more than a period and a half (a device that has
/// stopped must not seem to go on).
fn in_flight(format: &StreamFormat, stamp: (u64, i64), now: i64, qpc_hz: i64) -> f64 {
    let (moved, at) = stamp;
    if moved == 0 && at == 0 {
        return 0.0;
    }
    let seconds = (now - at) as f64 / qpc_hz as f64;
    (seconds * f64::from(format.rate)).clamp(0.0, 1.5 * f64::from(format.period_frames))
}

// ---------------------------------------------------------------------------
// Capture: a device's ring to one engine block
// ---------------------------------------------------------------------------

/// The audio thread's side of a hardware capture stream.
pub struct CaptureFeed {
    frames: Consumer<f32>,
    shared: Arc<StreamShared>,
    counters: Arc<FeedCounters>,
    format: StreamFormat,
    resampler: Async<f32>,
    controller: Controller,
    /// The set point of the fill, in device frames.
    target: f64,
    /// Frames taken out of the ring so far, dropped ones included.
    taken: u64,
    stamp: (u64, i64),
    /// False while the ring is filling up to its set point.
    running: bool,
    input: Vec<Vec<f32>>,
    output: Vec<Vec<f32>>,
    scratch: Vec<f32>,
}

impl CaptureFeed {
    pub fn new(stream: CaptureStream, counters: Arc<FeedCounters>) -> Result<CaptureFeed, String> {
        let CaptureStream { format, frames, shared } = stream;
        let rate = f64::from(format.rate);
        let period = f64::from(format.period_frames);
        let resampler = sinc(ENGINE_RATE / rate, FixedAsync::Output)?;
        let delay = resampler.output_delay() as f64 / ENGINE_RATE;
        // On average the ring holds half a device period less than the
        // fill (the in-flight part), so the fill aims that much higher.
        let aim = (TARGET_PERIODS * BLOCK_SECONDS - delay) * rate + period / 2.0;
        // At worst a whole period is in flight; a block must still find
        // its frames.
        let floor = (BLOCK_SECONDS + FLOOR_MARGIN) * rate + period;
        let most = resampler.input_frames_max();
        Ok(CaptureFeed {
            frames,
            shared,
            counters,
            format,
            resampler,
            controller: Controller::default(),
            target: aim.max(floor),
            taken: 0,
            stamp: (0, 0),
            running: false,
            input: vec![vec![0.0; most]; 2],
            output: vec![vec![0.0; BLOCK]; 2],
            scratch: vec![0.0; most * 2],
        })
    }

    /// The resampler's delay, in engine frames.
    pub fn delay_frames(&self) -> usize {
        self.resampler.output_delay()
    }

    fn drop_frames(&mut self, count: f64) -> f64 {
        let dropped = self.frames.skip(count.max(0.0) as usize * 2) / 2;
        self.taken += dropped as u64;
        dropped as f64
    }

    /// One block of the device's audio at the engine's rate. Whatever the
    /// device did not deliver in time is silence; this never waits.
    pub fn read(&mut self, now: i64, qpc_hz: i64, left: &mut [f32], right: &mut [f32]) {
        left.fill(0.0);
        right.fill(0.0);
        if self.shared.ended.load(Ordering::Relaxed) {
            return;
        }
        if let Some(stamp) = self.shared.stamp.read() {
            self.stamp = stamp;
        }
        let period = f64::from(self.format.period_frames);
        let mut fill = self.stamp.0 as f64 - self.taken as f64 + in_flight(&self.format, self.stamp, now, qpc_hz);
        if !self.running {
            if fill < self.target {
                return;
            }
            fill -= self.drop_frames(fill - self.target);
            self.resampler.reset();
            self.controller.settle();
            self.running = true;
        } else if fill > self.target + 2.0 * period {
            fill -= self.drop_frames(fill - self.target);
            self.controller.settle();
            self.counters.resyncs.fetch_add(1, Ordering::Relaxed);
        }
        self.counters.fill.store((self.frames.len() / 2) as i64, Ordering::Relaxed);

        let adjust = self.controller.update((fill - self.target) / f64::from(self.format.rate));
        self.counters.drift_ppb.store((adjust * 1e9) as i64, Ordering::Relaxed);
        // Too full: take more device frames per block, so a lower ratio.
        let _ = self.resampler.set_resample_ratio_relative(1.0 - adjust, true);

        let need = self.resampler.input_frames_next().min(self.input[0].len());
        let have = need.min(self.frames.len() / 2);
        self.frames.pop_slice(&mut self.scratch[..have * 2]);
        self.taken += have as u64;
        for (i, pair) in self.scratch[..have * 2].chunks_exact(2).enumerate() {
            self.input[0][i] = pair[0];
            self.input[1][i] = pair[1];
        }
        let partial = Indexing { input_offset: 0, output_offset: 0, partial_len: Some(have), active_channels_mask: None };
        let done = match (
            SequentialSliceOfVecs::new(&self.input, 2, need),
            SequentialSliceOfVecs::new_mut(&mut self.output, 2, BLOCK),
        ) {
            (Ok(input), Ok(mut output)) => {
                self.resampler.process_into_buffer(&input, &mut output, Some(&partial)).is_ok()
            }
            _ => false,
        };
        if done {
            left.copy_from_slice(&self.output[0][..BLOCK]);
            right.copy_from_slice(&self.output[1][..BLOCK]);
        }
        if have < need {
            // Ran dry: fill up again before the next frame is played.
            self.counters.underruns.fetch_add(1, Ordering::Relaxed);
            self.running = false;
        }
    }
}

// ---------------------------------------------------------------------------
// Render: one engine block to a device's ring
// ---------------------------------------------------------------------------

/// The audio thread's side of a hardware render stream.
pub struct RenderFeed {
    frames: Producer<f32>,
    shared: Arc<StreamShared>,
    counters: Arc<FeedCounters>,
    format: StreamFormat,
    resampler: Async<f32>,
    controller: Controller,
    /// The set point of the fill before a block's write, in device frames.
    target: f64,
    /// Frames put into the ring so far, silence included.
    given: u64,
    stamp: (u64, i64),
    primed: bool,
    /// Blocks left of the stream's start, in which the ring finds its level.
    settling: u32,
    seen_starved: u64,
    input: Vec<Vec<f32>>,
    output: Vec<Vec<f32>>,
    scratch: Vec<f32>,
}

impl RenderFeed {
    pub fn new(stream: RenderStream, counters: Arc<FeedCounters>) -> Result<RenderFeed, String> {
        let RenderStream { format, frames, shared } = stream;
        let rate = f64::from(format.rate);
        let period = f64::from(format.period_frames);
        let resampler = sinc(rate / ENGINE_RATE, FixedAsync::Input)?;
        let delay = resampler.output_delay() as f64 / rate;
        // After the write the ring holds a block more than before it, and
        // on average half a device period more than the fill.
        let aim = ((TARGET_PERIODS - 1.0) * BLOCK_SECONDS - delay) * rate - period / 2.0;
        let most = resampler.output_frames_max();
        Ok(RenderFeed {
            frames,
            shared,
            counters,
            format,
            resampler,
            controller: Controller::default(),
            target: aim.max(FLOOR_MARGIN * rate),
            given: 0,
            stamp: (0, 0),
            primed: false,
            settling: 0,
            seen_starved: 0,
            input: vec![vec![0.0; BLOCK]; 2],
            output: vec![vec![0.0; most]; 2],
            scratch: vec![0.0; most * 2],
        })
    }

    /// The resampler's delay, in device frames.
    pub fn delay_frames(&self) -> usize {
        self.resampler.output_delay()
    }

    fn pad(&mut self, frames: f64) {
        let pushed = self.frames.push_repeat(0.0, frames.max(0.0).ceil() as usize * 2) / 2;
        self.given += pushed as u64;
    }

    /// One engine block towards the device. A full ring loses the block;
    /// this never waits.
    pub fn write(&mut self, now: i64, qpc_hz: i64, left: &[f32], right: &[f32]) {
        if self.shared.ended.load(Ordering::Relaxed) {
            return;
        }
        if let Some(stamp) = self.shared.stamp.read() {
            self.stamp = stamp;
        }
        let period = f64::from(self.format.period_frames);
        let starved = self.shared.starved.load(Ordering::Relaxed);
        if !self.primed {
            // The first block. Whatever the device asked for before now it
            // filled with silence of its own. The ring gets its set point
            // and what the device takes at once when it starts: its events
            // come in bursts then, up to two periods in one block's time.
            self.pad(self.target + START_PERIODS * period);
            self.primed = true;
            self.seen_starved = starved;
            self.settling = SETTLE_BLOCKS;
            return;
        }
        if self.stamp.0 == 0 {
            // The device has taken nothing yet; the ring holds its start.
            return;
        }
        let mut fill = self.given as f64 - self.stamp.0 as f64 - in_flight(&self.format, self.stamp, now, qpc_hz);
        let ran_dry = starved != self.seen_starved || fill < 0.0;
        self.seen_starved = starved;
        let settling = self.settling > 0;
        self.settling = self.settling.saturating_sub(1);
        if ran_dry || (settling && fill < self.target) {
            self.pad(self.target - fill);
            fill = fill.max(self.target);
            self.controller.settle();
            // While a stream starts nothing was playing that a gap could
            // break: the ring is put on its level at once, which the slow
            // controller would take seconds to do, and that is not an
            // underrun.
            if !settling {
                self.counters.underruns.fetch_add(1, Ordering::Relaxed);
            }
        } else if fill > self.target + 2.0 * period && !settling {
            // Too full: this block is the one that is lost.
            self.controller.settle();
            self.counters.resyncs.fetch_add(1, Ordering::Relaxed);
            return;
        }

        let adjust = self.controller.update((fill - self.target) / f64::from(self.format.rate));
        // A render ring that fills up belongs to a slow device.
        self.counters.drift_ppb.store((-adjust * 1e9) as i64, Ordering::Relaxed);
        // Too full: make fewer device frames per block, so a lower ratio.
        let _ = self.resampler.set_resample_ratio_relative(1.0 - adjust, true);

        self.input[0][..BLOCK].copy_from_slice(&left[..BLOCK]);
        self.input[1][..BLOCK].copy_from_slice(&right[..BLOCK]);
        let most = self.output[0].len();
        let made = match (
            SequentialSliceOfVecs::new(&self.input, 2, BLOCK),
            SequentialSliceOfVecs::new_mut(&mut self.output, 2, most),
        ) {
            (Ok(input), Ok(mut output)) => {
                self.resampler.process_into_buffer(&input, &mut output, None).map(|(_, made)| made).unwrap_or(0)
            }
            _ => 0,
        };
        for i in 0..made {
            self.scratch[i * 2] = self.output[0][i];
            self.scratch[i * 2 + 1] = self.output[1][i];
        }
        let fit = made.min(self.frames.free() / 2);
        self.frames.push_slice(&self.scratch[..fit * 2]);
        self.given += fit as u64;
        if fit < made {
            self.counters.resyncs.fetch_add(1, Ordering::Relaxed);
        }
        self.counters.fill.store((self.frames.len() / 2) as i64, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The loop against a clock that is `drift` off: the error it settles
    /// on and the correction it ends with.
    fn settle(drift: f64, seconds: f64) -> (f64, f64, f64) {
        let mut c = Controller::default();
        let (mut error, mut adjust, mut worst) = (0.0f64, 0.0, 0.0f64);
        for _ in 0..(seconds / BLOCK_SECONDS) as usize {
            adjust = c.update(error);
            error += (drift - adjust) * BLOCK_SECONDS;
            worst = worst.max(error.abs());
        }
        (error, adjust, worst)
    }

    /// A render stream as the real ones start (measured for W7's finding
    /// 11): the device asks before the engine's first block, then takes
    /// two periods within one block's time, then one each period.
    #[test]
    fn a_render_streams_start_counts_no_underrun() {
        use crate::native::device::{RenderStream, SampleType, StreamShared};
        const HZ: i64 = 10_000_000;
        let format = StreamFormat { rate: 48_000, channels: 2, sample: SampleType::F32, period_frames: 480 };
        let (producer, mut consumer) = crate::native::rt::ring::<f32>(8 * 480 * 2);
        let shared = Arc::new(StreamShared::default());
        let counters = Arc::new(FeedCounters::default());
        let stream = RenderStream { format, frames: producer, shared: shared.clone() };
        let mut feed = RenderFeed::new(stream, counters.clone()).unwrap();

        let mut moved = 0u64;
        let mut scratch = vec![0.0f32; 960 * 2];
        let mut event = |frames: usize, at: i64| {
            let have = frames.min(consumer.len() / 2);
            consumer.pop_slice(&mut scratch[..have * 2]);
            moved += have as u64;
            if have < frames && moved > 0 {
                shared.starved.fetch_add(1, Ordering::Relaxed);
            }
            shared.stamp.publish(moved, at);
        };
        let silence = [0.0f32; BLOCK];
        let ms = HZ / 1_000;
        // Two events find an empty ring before the first block.
        event(960, ms);
        event(480, 9 * ms);
        feed.write(10 * ms, HZ, &silence, &silence);
        // A burst: two periods before the second block.
        event(480, 13 * ms);
        event(480, 17 * ms);
        feed.write(20 * ms, HZ, &silence, &silence);
        // Then the device's event moves to its place, 7 ms before a block.
        for n in 3..=200i64 {
            let lead = (n - 2).min(7);
            event(480, (n * 10 - lead) * ms);
            feed.write(n * 10 * ms, HZ, &silence, &silence);
        }
        assert_eq!(counters.underruns.load(Ordering::Relaxed), 0, "underruns");
        assert_eq!(shared.starved.load(Ordering::Relaxed), 0, "the device ran short");
        assert_eq!(counters.resyncs.load(Ordering::Relaxed), 0, "resyncs");
    }

    #[test]
    fn the_controller_learns_a_steady_drift() {
        for drift in [300e-6, -300e-6, 50e-6, -800e-6] {
            let (error, adjust, worst) = settle(drift, 180.0);
            assert!(error.abs() < 20e-6, "left {error} s off at {drift}");
            assert!((adjust - drift).abs() < 5e-6, "ended at {adjust} for {drift}");
            assert!(worst < 0.005, "swung {worst} s at {drift}");
        }
    }

    #[test]
    fn the_correction_never_leaves_its_range() {
        let mut c = Controller::default();
        for i in 0..20_000 {
            let adjust = c.update(if i < 10_000 { 0.5 } else { -0.5 });
            assert!(adjust.abs() <= MAX_ADJUST);
        }
        // Having been pinned for a long time, it comes back at once.
        let (error, _, _) = settle(0.0, 120.0);
        assert!(error.abs() < 1e-6);
        let mut c = Controller::default();
        for _ in 0..10_000 {
            c.update(0.5);
        }
        // Only the smoothing of the error (half a second) holds it back:
        // from half a second of error down to nothing takes about three.
        let mut blocks = 0;
        while c.update(-0.001) > 0.0 {
            blocks += 1;
            assert!(blocks < 400, "the integral wound up");
        }
    }
}
