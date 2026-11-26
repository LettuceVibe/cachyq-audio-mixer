//! WIN-09's latency measurement (chapter 90; chapter 70 §2.4): impulses
//! played into one endpoint, their arrival timed on another. This part is
//! the bookkeeping, the same on every platform; the streams are in `audio`.
//!
//! Times are in 100 ns units of the performance counter, the unit Windows
//! stamps capture packets with.

/// The impulse's length: 1 ms at 48 kHz. A single sample is smeared to
/// almost nothing by a converter's filters on a loopback cable (and was, on
/// the test VM's path through Windows' audio engine), a millisecond is not.
pub const IMPULSE_FRAMES: usize = 48;
/// How long an impulse is waited for before it counts as lost.
pub const LOST_AFTER: u64 = 10_000_000; // 1 s
/// After an arrival, what follows within this long is the same impulse's
/// ringing (resampler, filters), not a new one.
pub const RINGING: u64 = 1_000_000; // 100 ms
/// A sample louder than this on any channel is an arrival. The impulse is
/// played at 0.5; the reference chain passes it at that level.
pub const THRESHOLD: f32 = 0.1;

/// One impulse as the player wrote it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sent {
    /// When the player handed the buffer holding it to Windows.
    pub written: u64,
    /// Frames queued in the render buffer ahead of it at that moment: its
    /// estimated play-out is this many frames later.
    pub queued_ahead: u32,
    pub rate: u32,
}

impl Sent {
    pub fn played_out(&self) -> u64 {
        self.written + self.queued_ahead as u64 * 10_000_000 / self.rate.max(1) as u64
    }
}

/// One impulse that arrived.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arrival {
    pub sent: Sent,
    pub arrived: u64,
    /// The loudest sample of the frame it arrived in.
    pub level: f32,
}

impl Arrival {
    /// From the player's write to the arrival, the render buffer included.
    pub fn from_write_ms(&self) -> f64 {
        self.arrived.saturating_sub(self.sent.written) as f64 / 10_000.0
    }
    /// From the estimated play-out to the arrival: the render buffer left out.
    pub fn from_play_out_ms(&self) -> f64 {
        self.arrived.saturating_sub(self.sent.played_out()) as f64 / 10_000.0
    }
}

/// Pairs each loud moment on the capture side with the impulse that caused
/// it: the oldest one still waiting that was written before it.
#[derive(Debug, Default)]
pub struct Matcher {
    waiting: std::collections::VecDeque<Sent>,
    last_arrival: Option<u64>,
    pub arrivals: Vec<Arrival>,
    pub lost: u32,
    /// Loud moments with no impulse waiting (noise, or the tone of another program).
    pub strays: u32,
}

impl Matcher {
    pub fn sent(&mut self, s: Sent) {
        self.waiting.push_back(s);
    }

    /// A sample louder than the threshold at time `at`, `level` the loudest
    /// sample of that frame.
    pub fn loud(&mut self, at: u64, level: f32) {
        if self.last_arrival.is_some_and(|last| at.saturating_sub(last) < RINGING) {
            return;
        }
        self.expire(at);
        match self.waiting.front() {
            Some(s) if s.written <= at => {
                let sent = self.waiting.pop_front().unwrap();
                self.arrivals.push(Arrival { sent, arrived: at, level });
                self.last_arrival = Some(at);
            }
            _ => self.strays += 1,
        }
    }

    /// Impulses waited for longer than `LOST_AFTER` by `now` are lost.
    pub fn expire(&mut self, now: u64) {
        while self.waiting.front().is_some_and(|s| now.saturating_sub(s.written) > LOST_AFTER) {
            self.waiting.pop_front();
            self.lost += 1;
        }
    }

    /// At the end: whatever still waits is lost.
    pub fn finish(&mut self) {
        self.lost += self.waiting.len() as u32;
        self.waiting.clear();
    }
}

/// Average and largest of the measured delays, in ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Summary {
    pub count: usize,
    pub from_write_avg: f64,
    pub from_write_max: f64,
    pub from_play_out_avg: f64,
    pub from_play_out_max: f64,
    /// The render buffer's queued frames ahead of an impulse, on average.
    pub queued_avg: f64,
}

pub fn summarise(arrivals: &[Arrival]) -> Option<Summary> {
    if arrivals.is_empty() {
        return None;
    }
    let n = arrivals.len() as f64;
    let avg = |f: &dyn Fn(&Arrival) -> f64| arrivals.iter().map(f).sum::<f64>() / n;
    let max = |f: &dyn Fn(&Arrival) -> f64| arrivals.iter().map(f).fold(f64::MIN, f64::max);
    Some(Summary {
        count: arrivals.len(),
        from_write_avg: avg(&|a| a.from_write_ms()),
        from_write_max: max(&|a| a.from_write_ms()),
        from_play_out_avg: avg(&|a| a.from_play_out_ms()),
        from_play_out_max: max(&|a| a.from_play_out_ms()),
        queued_avg: avg(&|a| a.sent.queued_ahead as f64),
    })
}

/// The first frame in an interleaved packet with a sample louder than the
/// threshold, if any, and the loudest sample of that frame.
pub fn first_loud(samples: &[f32], channels: usize) -> Option<(usize, f32)> {
    samples
        .chunks(channels.max(1))
        .enumerate()
        .find(|(_, frame)| frame.iter().any(|s| s.abs() > THRESHOLD))
        .map(|(i, frame)| (i, frame.iter().fold(0f32, |p, s| p.max(s.abs()))))
}

/// Where in a period of `period` ms each arrival time (ms, on any common
/// clock) falls, from 0 up to the period.
pub fn places(times_ms: &[f64], start_ms: f64, period: f64) -> Vec<f64> {
    times_ms.iter().map(|t| (t - start_ms).rem_euclid(period)).collect()
}

/// The circular mean of places in a period, or None for no places.
fn circular_mean(places: &[f64], period: f64) -> Option<f64> {
    if places.is_empty() {
        return None;
    }
    let tau = std::f64::consts::TAU;
    let (s, c) = places.iter().fold((0.0, 0.0), |(s, c), p| (s + (p / period * tau).sin(), c + (p / period * tau).cos()));
    Some((s.atan2(c) / tau * period).rem_euclid(period))
}

/// The signed distance a − b around a period, in −period/2 … period/2.
fn around(a: f64, b: f64, period: f64) -> f64 {
    (a - b + period / 2.0).rem_euclid(period) - period / 2.0
}

/// How far the places of `a` lie from those of `b` on average (ms,
/// positive when later), around the period.
pub fn circular_apart(a: &[f64], b: &[f64], period: f64) -> Option<f64> {
    Some(around(circular_mean(a, period)?, circular_mean(b, period)?, period))
}

/// The widest distance of any place from the places' circular mean (ms).
pub fn spread(places: &[f64], period: f64) -> f64 {
    let Some(mean) = circular_mean(places, period) else { return 0.0 };
    places.iter().map(|p| around(*p, mean, period).abs()).fold(0.0, f64::max)
}

/// How far level `a` is from level `b`, in decibels.
pub fn decibels(a: f32, b: f32) -> f64 {
    20.0 * (a.abs() as f64 / b.abs() as f64).log10()
}

/// The impulses in one channel: (frame, height) of the loudest sample of
/// each loud stretch. Loud frames less than a millisecond after an impulse
/// belong to it (a filter's ringing), as in `Matcher`.
pub fn impulses(samples: &[f32], threshold: f32) -> Vec<(usize, f32)> {
    let mut found: Vec<(usize, f32)> = Vec::new();
    let mut last_loud = None::<usize>;
    for (frame, sample) in samples.iter().enumerate() {
        if sample.abs() <= threshold {
            continue;
        }
        match (last_loud, found.last_mut()) {
            (Some(at), Some(top)) if frame - at < 48 => {
                if sample.abs() > top.1.abs() {
                    *top = (frame, *sample);
                }
            }
            _ => found.push((frame, *sample)),
        }
        last_loud = Some(frame);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 10_000;

    fn sent(at_ms: u64, queued: u32) -> Sent {
        Sent { written: at_ms * MS, queued_ahead: queued, rate: 48_000 }
    }

    #[test]
    fn an_arrival_is_paired_with_the_oldest_waiting_impulse() {
        let mut m = Matcher::default();
        m.sent(sent(1000, 960));
        m.loud(1050 * MS, 0.5);
        m.sent(sent(2000, 480));
        m.loud(2030 * MS, 0.5);
        assert_eq!(m.arrivals.len(), 2);
        assert_eq!(m.arrivals[0].from_write_ms(), 50.0);
        // 960 frames at 48 kHz are 20 ms of render buffer ahead of it.
        assert_eq!(m.arrivals[0].from_play_out_ms(), 30.0);
        assert_eq!(m.arrivals[1].from_write_ms(), 30.0);
        assert_eq!(m.arrivals[1].from_play_out_ms(), 20.0);
        assert_eq!((m.lost, m.strays), (0, 0));
    }

    #[test]
    fn ringing_after_an_arrival_is_not_a_new_one() {
        let mut m = Matcher::default();
        m.sent(sent(1000, 0));
        m.loud(1040 * MS, 0.5);
        m.loud(1041 * MS, 0.5);
        m.loud(1139 * MS, 0.5);
        assert_eq!(m.arrivals.len(), 1);
        assert_eq!(m.strays, 0);
        // Past the ringing, with nothing waiting: a stray.
        m.loud(1141 * MS, 0.5);
        assert_eq!(m.strays, 1);
    }

    #[test]
    fn a_loud_moment_before_any_impulse_is_a_stray() {
        let mut m = Matcher::default();
        m.sent(sent(1000, 0));
        m.loud(900 * MS, 0.5);
        assert_eq!((m.arrivals.len(), m.strays), (0, 1));
        m.loud(1010 * MS, 0.5);
        assert_eq!(m.arrivals.len(), 1);
    }

    #[test]
    fn an_impulse_that_never_arrives_is_lost_and_does_not_take_the_next_arrival() {
        let mut m = Matcher::default();
        m.sent(sent(1000, 0));
        m.sent(sent(2500, 0));
        // The first was lost; this arrival belongs to the second.
        m.loud(2540 * MS, 0.5);
        assert_eq!(m.lost, 1);
        assert_eq!(m.arrivals.len(), 1);
        assert_eq!(m.arrivals[0].sent.written, 2500 * MS);
        m.sent(sent(4000, 0));
        m.finish();
        assert_eq!(m.lost, 2);
    }

    #[test]
    fn the_summary_has_the_average_and_the_largest() {
        let mut m = Matcher::default();
        for (i, delay) in [40, 50, 60].into_iter().enumerate() {
            let at = 1000 * (i as u64 + 1);
            m.sent(sent(at, 480));
            m.loud((at + delay) * MS, 0.5);
        }
        let s = summarise(&m.arrivals).unwrap();
        assert_eq!(s.count, 3);
        assert_eq!(s.from_write_avg, 50.0);
        assert_eq!(s.from_write_max, 60.0);
        assert_eq!(s.from_play_out_avg, 40.0);
        assert_eq!(s.from_play_out_max, 50.0);
        assert_eq!(s.queued_avg, 480.0);
        assert_eq!(summarise(&[]), None);
    }

    #[test]
    fn places_in_a_period_and_their_distance_wrap_around() {
        let p = places(&[1000.0 + 299.6, 1300.0 + 299.8, 1600.0 + 0.1], 1000.0, 300.0);
        assert!((p[0] - 299.6).abs() < 1e-9 && (p[1] - 299.8).abs() < 1e-9 && (p[2] - 0.1).abs() < 1e-9);
        // Around 0: -0.4, -0.2 and +0.1 ms.
        assert!(spread(&p, 300.0) < 0.31, "{}", spread(&p, 300.0));
        let raw = places(&[1900.0 + 299.0, 2200.0 + 299.0], 1000.0, 300.0);
        let apart = circular_apart(&p, &raw, 300.0).unwrap();
        assert!((apart - 0.833).abs() < 0.01, "{apart}");
        assert_eq!(circular_apart(&[], &raw, 300.0), None);
    }

    #[test]
    fn a_level_in_decibels() {
        assert!(decibels(0.5, 0.5).abs() < 1e-12);
        assert!((decibels(0.25, 0.5) + 6.0206).abs() < 1e-3);
    }

    #[test]
    fn the_first_loud_frame_is_found_on_any_channel() {
        assert_eq!(first_loud(&[0.0, 0.0, 0.0, 0.05, 0.0, -0.3], 2), Some((2, 0.3)));
        assert_eq!(first_loud(&[0.0, 0.09, 0.1, 0.0], 2), None, "at the threshold is not above it");
        assert_eq!(first_loud(&[], 2), None);
    }

    #[test]
    fn a_level_is_compared_in_decibels() {
        assert!(decibels(0.5, 0.5).abs() < 1e-9);
        assert!((decibels(0.25, 0.5) + 6.0206).abs() < 1e-3);
        // What Windows' noise suppression left of a tone at 0.5.
        assert!(decibels(0.013, 0.5) < -30.0);
        assert!(decibels(0.5057, 0.5) < 0.1 && decibels(0.4943, 0.5) > -0.1);
    }

    #[test]
    fn each_loud_stretch_is_one_impulse_at_its_loudest_sample() {
        let mut samples = vec![0.0f32; 30_000];
        samples[100] = 0.5;
        samples[12_100] = 0.2;
        samples[12_101] = -0.5;
        samples[12_130] = 0.01;
        samples[24_100] = 0.0005;
        assert_eq!(impulses(&samples, 0.005), vec![(100, 0.5), (12_101, -0.5)]);
        assert_eq!(impulses(&[0.0; 64], 0.005), vec![]);
    }
}
