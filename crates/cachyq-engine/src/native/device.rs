//! One device I/O thread per open hardware stream (chapter 70 §2.1, §2.3).
//!
//! The thread waits on its stream's event, makes that stream's calls and
//! nothing else, converts between the device's sample format and stereo
//! float, and moves frames through a ring of eight device periods whose
//! other end the audio thread holds. A device that stalls or goes away
//! stalls only this thread: the audio thread finds the ring empty (or full)
//! and carries on.
//!
//! The stream itself sits behind [`DeviceStream`], so everything here runs
//! against a scripted device in the tests. The Windows stream is in
//! `win::wasapi`.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::rt::{self, Consumer, Producer, Stamp};
use super::seams::{BlockClock, Flow};

/// The ring between a device I/O thread and the audio thread, in device
/// periods.
pub const RING_PERIODS: usize = 8;
/// A stream whose event has not fired for this long counts as lost.
const EVENT_PATIENCE_SECONDS: i64 = 2;

/// Frames converted at a time, so the thread's scratch buffer is fixed.
const CHUNK: usize = 512;

/// How a device stores one sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleType {
    /// 32-bit IEEE float.
    F32,
    /// 16-bit integer.
    I16,
    /// 24-bit integer in three bytes.
    I24,
    /// 32-bit integer (also 24 valid bits in a 32-bit container, which are
    /// stored left-justified).
    I32,
}

impl SampleType {
    pub fn bytes(self) -> usize {
        match self {
            SampleType::I16 => 2,
            SampleType::I24 => 3,
            SampleType::F32 | SampleType::I32 => 4,
        }
    }
}

/// A hardware stream's own format (its endpoint's mix format).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFormat {
    /// Frames per second.
    pub rate: u32,
    /// Channels per frame; the first two are front left and front right.
    pub channels: u16,
    pub sample: SampleType,
    /// Frames the device moves per event.
    pub period_frames: u32,
}

impl StreamFormat {
    pub fn frame_bytes(&self) -> usize {
        usize::from(self.channels) * self.sample.bytes()
    }

    fn plausible(&self) -> bool {
        (8_000..=768_000).contains(&self.rate) && self.channels >= 1 && (1..=self.rate).contains(&self.period_frames)
    }
}

/// The stream ended: its device was removed, disabled or invalidated, or a
/// call on it failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamLost(pub String);

impl fmt::Display for StreamLost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One open, event-driven, shared-mode stream. Every method is called on
/// the stream's own I/O thread, the one that opened it.
pub trait DeviceStream {
    fn format(&self) -> StreamFormat;
    /// Starts the stream; its event fires from now on.
    fn start(&mut self) -> Result<(), StreamLost>;
    /// Waits for the stream's event. True when it fired; false when the
    /// wait gave up (a time-out, or `cancel` was set).
    fn wait(&mut self, cancel: &AtomicBool) -> Result<bool, StreamLost>;
    /// Hands every captured packet that waits to `take`: the packet's bytes
    /// in the stream's format, its frame count, and whether the device
    /// marked it silent (the bytes then do not count).
    fn capture(&mut self, take: &mut dyn FnMut(&[u8], usize, bool)) -> Result<(), StreamLost>;
    /// Asks `fill` for as many frames as the device has room for: the bytes
    /// to write in the stream's format, and the frame count.
    fn render(&mut self, fill: &mut dyn FnMut(&mut [u8], usize)) -> Result<(), StreamLost>;
    fn stop(&mut self);
}

/// Opens hardware streams. `open` is called on the new stream's I/O thread.
pub trait StreamOpener: Send + Sync {
    fn open(&self, id: &str, flow: Flow) -> Result<Box<dyn DeviceStream>, String>;
}

/// What an I/O thread tells the audio thread and the control thread.
#[derive(Debug, Default)]
pub struct StreamShared {
    /// Frames this thread has moved through the ring so far, and the
    /// counter value at the event that moved the last of them.
    pub stamp: Stamp,
    /// The thread has ended; nothing moves any more.
    pub ended: AtomicBool,
    /// Set to end the thread.
    stop: AtomicBool,
    /// Capture: frames dropped because the ring was full.
    pub dropped: AtomicU64,
    /// Render: events at which the ring held too few frames, so the device
    /// was given silence for the rest.
    pub starved: AtomicU64,
}

impl StreamShared {
    /// Tells the thread to end. It does at its next event or time-out; a
    /// thread stuck in a device call ends when the call returns.
    pub fn close(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The audio thread's half of an open capture stream.
pub struct CaptureStream {
    pub format: StreamFormat,
    /// Interleaved stereo float at the device's rate.
    pub frames: Consumer<f32>,
    pub shared: Arc<StreamShared>,
}

/// The audio thread's half of an open render stream.
pub struct RenderStream {
    pub format: StreamFormat,
    /// Interleaved stereo float at the device's rate.
    pub frames: Producer<f32>,
    pub shared: Arc<StreamShared>,
}

enum RingEnd {
    Capture(Consumer<f32>),
    Render(Producer<f32>),
}

type Opened = Result<(StreamFormat, RingEnd, Arc<StreamShared>), String>;

/// A stream that has opened: the audio thread's half of it.
pub enum OpenedStream {
    Capture(CaptureStream),
    Render(RenderStream),
}

/// A stream being opened on its own I/O thread. Nobody has to wait for it:
/// a device may take seconds to open, or never answer. Dropping this
/// before the answer came makes the thread end when the open returns.
pub struct Opening {
    rx: mpsc::Receiver<Opened>,
}

impl Opening {
    /// The answer, if it has come or comes within `patience`.
    pub fn take(&self, patience: Duration) -> Option<Result<OpenedStream, String>> {
        let opened = if patience.is_zero() {
            match self.rx.try_recv() {
                Ok(opened) => opened,
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => Err("the device thread ended without an answer".into()),
            }
        } else {
            match self.rx.recv_timeout(patience) {
                Ok(opened) => opened,
                Err(mpsc::RecvTimeoutError::Timeout) => return None,
                Err(mpsc::RecvTimeoutError::Disconnected) => Err("the device thread ended without an answer".into()),
            }
        };
        Some(opened.map(|(format, end, shared)| match end {
            RingEnd::Capture(frames) => OpenedStream::Capture(CaptureStream { format, frames, shared }),
            RingEnd::Render(frames) => OpenedStream::Render(RenderStream { format, frames, shared }),
        }))
    }
}

/// Starts the I/O thread of a stream on endpoint `id`, which opens the
/// stream by itself. Returns at once.
pub fn begin_open(
    opener: &Arc<dyn StreamOpener>,
    clock: Box<dyn BlockClock>,
    id: &str,
    flow: Flow,
) -> Result<Opening, String> {
    let (tx, rx) = mpsc::channel::<Opened>();
    let (opener, device) = (opener.clone(), id.to_owned());
    thread::Builder::new()
        .name("cachyq-device-io".into())
        .spawn(move || io_thread(opener, clock, device, flow, tx))
        .map_err(|e| format!("could not start the device thread: {e}"))?;
    Ok(Opening { rx })
}

fn io_thread(
    opener: Arc<dyn StreamOpener>,
    clock: Box<dyn BlockClock>,
    device: String,
    flow: Flow,
    tx: mpsc::Sender<Opened>,
) {
    let mut stream = match opener.open(&device, flow) {
        Ok(s) => s,
        Err(e) => {
            let _ = tx.send(Err(e));
            return;
        }
    };
    let format = stream.format();
    if !format.plausible() {
        let _ = tx.send(Err(format!("unusable stream format {format:?}")));
        return;
    }
    let shared = Arc::new(StreamShared::default());
    let (producer, consumer) = rt::ring::<f32>(RING_PERIODS * format.period_frames as usize * 2);
    let (mine, theirs) = match flow {
        Flow::Capture => (Mover::Capture(producer), RingEnd::Capture(consumer)),
        Flow::Render => (Mover::Render(consumer), RingEnd::Render(producer)),
    };
    if tx.send(Ok((format, theirs, shared.clone()))).is_err() {
        // Whoever asked gave up waiting.
        return;
    }
    drop(tx);

    let _priority = super::priority::join_pro_audio(clock.sleeps());
    let ended = run(&mut *stream, &*clock, format, mine, &shared);
    stream.stop();
    shared.ended.store(true, Ordering::Release);
    match ended {
        Some(why) => log::warn!("the stream on {device} ended: {why}"),
        None => log::debug!("the stream on {device} was closed"),
    }
}

enum Mover {
    Capture(Producer<f32>),
    Render(Consumer<f32>),
}

/// The thread's loop. Answers why the stream was lost, or `None` when it
/// was asked to end.
fn run(
    stream: &mut dyn DeviceStream,
    clock: &dyn BlockClock,
    format: StreamFormat,
    mut ring: Mover,
    shared: &StreamShared,
) -> Option<StreamLost> {
    let frame_bytes = format.frame_bytes();
    let mut scratch = vec![0f32; CHUNK * 2];
    let mut moved: u64 = 0;
    if let Err(e) = stream.start() {
        return Some(e);
    }
    let patience = clock.frequency().max(1).saturating_mul(EVENT_PATIENCE_SECONDS);
    let mut last_event = clock.now();
    loop {
        if shared.stop.load(Ordering::Acquire) {
            return None;
        }
        match stream.wait(&shared.stop) {
            Ok(true) => {}
            // Some devices stop signalling without invalidating their
            // stream (after sleep and resume, for one). Such a stream is
            // given up, so that it is opened afresh.
            Ok(false) if clock.now().saturating_sub(last_event) > patience => {
                return Some(StreamLost(format!("its event has not fired for {EVENT_PATIENCE_SECONDS} s")));
            }
            Ok(false) => continue,
            Err(e) => return Some(e),
        }
        let at = clock.now();
        last_event = at;
        let result = match &mut ring {
            Mover::Capture(producer) => stream.capture(&mut |bytes, frames, silent| {
                let mut done = 0;
                while done < frames {
                    let n = (frames - done).min(CHUNK);
                    let samples = &mut scratch[..n * 2];
                    match bytes.get(done * frame_bytes..(done + n) * frame_bytes) {
                        Some(raw) if !silent => decode(&format, raw, samples),
                        _ => samples.fill(0.0),
                    }
                    // Whole frames only, or left and right would swap.
                    let fit = n.min(producer.free() / 2);
                    producer.push_slice(&samples[..fit * 2]);
                    moved += fit as u64;
                    if fit < n {
                        shared.dropped.fetch_add((n - fit) as u64, Ordering::Relaxed);
                    }
                    done += n;
                }
            }),
            Mover::Render(consumer) => stream.render(&mut |bytes, frames| {
                let mut done = 0;
                let mut short = false;
                while done < frames {
                    let n = (frames - done).min(CHUNK);
                    let samples = &mut scratch[..n * 2];
                    let have = n.min(consumer.len() / 2);
                    consumer.pop_slice(&mut samples[..have * 2]);
                    samples[have * 2..].fill(0.0);
                    short |= have < n;
                    moved += have as u64;
                    if let Some(raw) = bytes.get_mut(done * frame_bytes..(done + n) * frame_bytes) {
                        encode(&format, samples, raw);
                    }
                    done += n;
                }
                // Before the engine's first frames there is nothing to run
                // short of.
                if short && moved > 0 {
                    shared.starved.fetch_add(1, Ordering::Relaxed);
                }
            }),
        };
        if let Err(e) = result {
            return Some(e);
        }
        shared.stamp.publish(moved, at);
    }
}

// ---------------------------------------------------------------------------
// Format conversion (chapter 70 §2.3)
// ---------------------------------------------------------------------------

fn sample_in(kind: SampleType, b: &[u8]) -> f32 {
    match kind {
        // A sample that is no number would spread through every bus.
        SampleType::F32 => Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]])).filter(|v| v.is_finite()).unwrap_or(0.0),
        SampleType::I16 => f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0,
        SampleType::I24 => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
        SampleType::I32 => (f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])) / 2_147_483_648.0) as f32,
    }
}

fn sample_out(kind: SampleType, v: f32, b: &mut [u8]) {
    let v = if v.is_nan() { 0.0 } else { v };
    match kind {
        SampleType::F32 => b[..4].copy_from_slice(&v.to_le_bytes()),
        SampleType::I16 => {
            let n = (f64::from(v) * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16;
            b[..2].copy_from_slice(&n.to_le_bytes());
        }
        SampleType::I24 => {
            let n = (f64::from(v) * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
            b[..3].copy_from_slice(&n.to_le_bytes()[..3]);
        }
        SampleType::I32 => {
            let n = (f64::from(v) * 2_147_483_648.0).round().clamp(-2_147_483_648.0, 2_147_483_647.0) as i32;
            b[..4].copy_from_slice(&n.to_le_bytes());
        }
    }
}

/// Device frames to interleaved stereo float: a mono device feeds both
/// channels at equal level; a device with more than two channels gives its
/// front left and front right. `out` holds two samples per frame of `raw`.
pub fn decode(format: &StreamFormat, raw: &[u8], out: &mut [f32]) {
    let (width, frame) = (format.sample.bytes(), format.frame_bytes());
    for (bytes, pair) in raw.chunks_exact(frame).zip(out.chunks_exact_mut(2)) {
        let left = sample_in(format.sample, bytes);
        let right = if format.channels >= 2 { sample_in(format.sample, &bytes[width..]) } else { left };
        pair[0] = left;
        pair[1] = right;
    }
}

/// Interleaved stereo float to device frames: front left and front right
/// are written, every other channel is silent. A mono device gets the mean
/// of the two.
pub fn encode(format: &StreamFormat, stereo: &[f32], raw: &mut [u8]) {
    let (width, frame) = (format.sample.bytes(), format.frame_bytes());
    for (pair, bytes) in stereo.chunks_exact(2).zip(raw.chunks_exact_mut(frame)) {
        bytes.fill(0);
        if format.channels >= 2 {
            sample_out(format.sample, pair[0], bytes);
            sample_out(format.sample, pair[1], &mut bytes[width..]);
        } else {
            sample_out(format.sample, (pair[0] + pair[1]) * 0.5, bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(channels: u16, sample: SampleType) -> StreamFormat {
        StreamFormat { rate: 48_000, channels, sample, period_frames: 480 }
    }

    #[test]
    fn mono_capture_feeds_both_channels_at_equal_level() {
        let f = format(1, SampleType::I16);
        let raw: Vec<u8> = [16_384i16, -32_768, 0].iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut out = [9f32; 6];
        decode(&f, &raw, &mut out);
        assert_eq!(out, [0.5, 0.5, -1.0, -1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_wide_capture_gives_its_front_pair() {
        let f = format(6, SampleType::F32);
        let frame: Vec<u8> = [0.1f32, 0.2, 0.3, 0.4, 0.5, 0.6].iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut out = [0f32; 2];
        decode(&f, &frame, &mut out);
        assert_eq!(out, [0.1, 0.2]);
    }

    #[test]
    fn a_wide_render_gets_the_front_pair_and_silence_elsewhere() {
        let f = format(4, SampleType::F32);
        let mut raw = vec![0xAAu8; 2 * f.frame_bytes()];
        encode(&f, &[0.25, -0.5, 1.0, 0.0], &mut raw);
        let got: Vec<f32> = raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        assert_eq!(got, [0.25, -0.5, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn integer_formats_round_trip_and_clip() {
        for sample in [SampleType::I16, SampleType::I24, SampleType::I32] {
            let f = format(2, sample);
            let input = [0.5f32, -0.25, 2.0, -2.0, f32::NAN, 0.0];
            let mut raw = vec![0u8; 3 * f.frame_bytes()];
            encode(&f, &input, &mut raw);
            let mut back = [0f32; 6];
            decode(&f, &raw, &mut back);
            assert_eq!(&back[..2], &[0.5, -0.25], "{sample:?}");
            assert!((back[2] - 1.0).abs() < 1e-4 && back[3] == -1.0, "{sample:?} clips: {back:?}");
            assert_eq!(&back[4..], &[0.0, 0.0], "{sample:?}");
        }
    }

    #[test]
    fn three_byte_samples_keep_their_sign() {
        let f = format(2, SampleType::I24);
        let raw = [0x00, 0x00, 0xC0, 0xFF, 0xFF, 0x7F];
        let mut out = [0f32; 2];
        decode(&f, &raw, &mut out);
        assert_eq!(out[0], -0.5);
        assert!((out[1] - 1.0).abs() < 1e-6);
    }
}
