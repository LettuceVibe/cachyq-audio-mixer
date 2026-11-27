//! A probe for moments when a processor ran nothing in time.
//!
//! One thread per processor, kept on that processor, and one more left free
//! to run anywhere, each under the "Pro Audio" task as the mixer's audio
//! thread is. Each waits on a high-resolution timer for the next step of a
//! fixed grid on the performance counter and prints a line whenever it was
//! woken late by the threshold or more. A late line of the mixer's audio
//! thread with a line here in the same second was the machine's doing: no
//! thread of that kind could run then. One without was the mixer's own.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, WAIT_FAILED};
use windows::Win32::System::SystemInformation::GetSystemTime;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateWaitableTimerExW, GetCurrentThread,
    SetThreadAffinityMask, SetWaitableTimer, WaitForSingleObject, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS,
};

use crate::control::{qpc, qpc_frequency};

#[derive(Debug, Default)]
pub struct StallReport {
    /// Probe threads: one per processor and the free one.
    pub threads: u32,
    /// How many of them the "Pro Audio" task took.
    pub pro_audio: u32,
    /// How many have a high-resolution timer; the others sleep coarsely and
    /// their lines mean nothing.
    pub fine_timers: u32,
    pub wakeups: u64,
    pub late: u64,
    /// The latest wake-up of all, in microseconds.
    pub latest_us: u64,
}

/// The time of day in UTC, as the mixer's log has it, with milliseconds.
fn utc() -> String {
    // SAFETY: no arguments.
    let t = unsafe { GetSystemTime() };
    format!("{:02}:{:02}:{:02}.{:03}Z", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

struct Totals {
    pro_audio: AtomicU64,
    fine_timers: AtomicU64,
    wakeups: AtomicU64,
    late: AtomicU64,
    latest_us: AtomicU64,
}

/// One probe thread's run. `cpu` is the processor it stays on, or none for
/// the free one.
fn watch(cpu: Option<u32>, step: i64, threshold: i64, frequency: i64, stop: &AtomicBool, totals: &Totals) {
    let name = match cpu {
        Some(n) => format!("CPU {n}"),
        None => "any CPU".to_string(),
    };
    if let Some(n) = cpu {
        // SAFETY: the pseudo-handle of this thread; a mask of one processor.
        if unsafe { SetThreadAffinityMask(GetCurrentThread(), 1usize << n) } == 0 {
            println!("{} {name}: could not be kept on its processor; not watched", utc());
            return;
        }
    }
    let mut index = 0u32;
    // SAFETY: a constant task name and a plain out-parameter.
    let task = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index) }.ok();
    if task.is_some() {
        totals.pro_audio.fetch_add(1, Ordering::Relaxed);
    }
    // SAFETY: no attributes, no name; closed below.
    let timer = unsafe { CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) }.ok();
    if timer.is_some() {
        totals.fine_timers.fetch_add(1, Ordering::Relaxed);
    }

    let start = qpc();
    let mut n = 1i64;
    while !stop.load(Ordering::Relaxed) {
        let due = start + n * step;
        loop {
            let left = due - qpc();
            if left <= 0 {
                break;
            }
            // The timer counts in units of 100 ns; a negative time is relative.
            let ticks = (i128::from(left) * 10_000_000 / i128::from(frequency)) as i64;
            if ticks == 0 {
                std::hint::spin_loop();
                continue;
            }
            let relative = -ticks;
            let waited = match timer {
                // SAFETY: this thread's own timer; `relative` outlives the call.
                Some(t) => unsafe {
                    SetWaitableTimer(t, &relative, 0, None, None, false).is_ok()
                        && WaitForSingleObject(t, (ticks / 10_000) as u32 + 50) != WAIT_FAILED
                },
                None => false,
            };
            if !waited {
                std::thread::sleep(Duration::from_nanos(ticks as u64 * 100));
            }
        }
        let woke = qpc();
        let behind = woke - due;
        totals.wakeups.fetch_add(1, Ordering::Relaxed);
        totals.latest_us.fetch_max((i128::from(behind.max(0)) * 1_000_000 / i128::from(frequency)) as u64, Ordering::Relaxed);
        if behind >= threshold {
            totals.late.fetch_add(1, Ordering::Relaxed);
            println!("{} {name}: woken {:.1} ms late", utc(), behind as f64 * 1000.0 / frequency as f64);
        }
        // The first step still ahead: a late wake-up is told once.
        n = (woke - start) / step + 1;
    }

    if let Some(t) = timer {
        // SAFETY: this thread's own timer.
        let _ = unsafe { CloseHandle(t) };
    }
    if let Some(handle) = task {
        // SAFETY: the registration above, on this thread.
        let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
    }
}

/// Watches for `run`, a wake-up every `step`; a wake-up `threshold` or more
/// late is printed at once, so a run that is killed keeps its lines.
pub fn probe(run: Duration, step: Duration, threshold: Duration) -> StallReport {
    let frequency = qpc_frequency().max(1);
    let ticks = |d: Duration| ((d.as_nanos() as i128 * i128::from(frequency) / 1_000_000_000) as i64).max(1);
    let (step, threshold) = (ticks(step), ticks(threshold));
    // The affinity mask of one group holds 64 processors at most.
    let cpus = std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(1).min(64);
    let stop = Arc::new(AtomicBool::new(false));
    let totals = Arc::new(Totals {
        pro_audio: AtomicU64::new(0),
        fine_timers: AtomicU64::new(0),
        wakeups: AtomicU64::new(0),
        late: AtomicU64::new(0),
        latest_us: AtomicU64::new(0),
    });
    println!("{} stall probe: {cpus} processor(s) and one free thread", utc());
    let threads: Vec<_> = (0..cpus)
        .map(Some)
        .chain([None])
        .map(|cpu| {
            let (stop, totals) = (stop.clone(), totals.clone());
            std::thread::spawn(move || watch(cpu, step, threshold, frequency, &stop, &totals))
        })
        .collect();
    std::thread::sleep(run);
    stop.store(true, Ordering::Relaxed);
    let count = threads.len() as u32;
    for t in threads {
        let _ = t.join();
    }
    println!("{} stall probe: ended", utc());
    StallReport {
        threads: count,
        pro_audio: totals.pro_audio.load(Ordering::Relaxed) as u32,
        fine_timers: totals.fine_timers.load(Ordering::Relaxed) as u32,
        wakeups: totals.wakeups.load(Ordering::Relaxed),
        late: totals.late.load(Ordering::Relaxed),
        latest_us: totals.latest_us.load(Ordering::Relaxed),
    }
}
