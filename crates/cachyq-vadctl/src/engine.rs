//! A stand-in for the engine's audio thread, for the driver's side of
//! WIN-07: at every period boundary it publishes the engine's frame counter
//! in a mapped endpoint's control block, feeds a capture endpoint a tone,
//! and can stand still for a while on purpose.

use crate::control::{qpc, qpc_frequency};
use cachyq_vad_contract::{self as contract, EndpointControl, EndpointKind, EndpointLayout};
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{
    CreateWaitableTimerExW, GetCurrentThread, SetThreadPriority, SetWaitableTimer, WaitForSingleObject,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, THREAD_PRIORITY_TIME_CRITICAL, TIMER_ALL_ACCESS,
};

pub struct Stall {
    /// Milliseconds after the start at which the stand-in stops.
    pub at_ms: u64,
    /// How long it stands still.
    pub for_ms: u64,
}

/// What the stand-in writes into a capture endpoint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Feed {
    /// 1 kHz at half scale.
    Tone,
    /// One sample at half scale at every stream frame that is a multiple of
    /// `every`, silence between.
    Impulses { every: u64 },
}

pub struct Outcome {
    pub blocks: u64,
    /// Blocks that began more than a period after their boundary.
    pub late_blocks: u64,
    /// Times the stand-in itself began a block three periods late or more,
    /// apart from the stall it was asked for. Each is a free run of its own.
    pub own_stalls: u64,
    /// The loudest sample read from a render endpoint, as a fraction of full scale.
    pub render_peak: f64,
}

fn wait_until(timer: HANDLE, due_qpc: i64) {
    let ticks = due_qpc - qpc();
    if ticks <= 0 {
        return;
    }
    // Relative due time, in 100 ns units, negative.
    let hns = -(ticks as i128 * 10_000_000 / qpc_frequency() as i128) as i64;
    unsafe {
        if SetWaitableTimer(timer, &hns, 0, None, None, false).is_ok() {
            WaitForSingleObject(timer, INFINITE);
        }
    }
}

/// Runs blocks for `run_ms` on the endpoint whose block is mapped at `block`.
///
/// # Safety
/// `block` must be the address Map endpoint returned, and the endpoint must
/// not be removed while this runs.
pub unsafe fn run(block: usize, kind: EndpointKind, run_ms: u64, stall: Option<Stall>) -> Outcome {
    run_feeding(block, kind, run_ms, stall, Feed::Tone)
}

/// `run`, with a choice of what a capture endpoint is fed.
///
/// # Safety
/// As for `run`.
pub unsafe fn run_feeding(block: usize, kind: EndpointKind, run_ms: u64, stall: Option<Stall>, feed: Feed) -> Outcome {
    let control = &*(block as *const EndpointControl);
    let epoch = control.epoch_qpc.load(Ordering::Relaxed);
    let frequency = control.qpc_frequency.load(Ordering::Relaxed);
    let period = contract::PERIOD_FRAMES as u64;
    let timer = CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).expect("a high-resolution timer");

    // It only ever waits on its timer, so the highest priority starves nobody.
    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    let start = qpc();
    let ticks_per_ms = frequency / 1000;
    let end = start + run_ms as i64 * ticks_per_ms;
    let mut stalled = false;
    let mut out = Outcome { blocks: 0, late_blocks: 0, own_stalls: 0, render_peak: 0.0 };
    // The first boundary still ahead.
    let mut n = contract::stream_position(start - epoch, frequency) / period + 1;

    loop {
        let due = contract::boundary_qpc(epoch, frequency, n);
        if due > end {
            break;
        }
        wait_until(timer, due);
        let now = qpc();
        if let Some(s) = &stall {
            if !stalled && now - start >= s.at_ms as i64 * ticks_per_ms {
                stalled = true;
                std::thread::sleep(std::time::Duration::from_millis(s.for_ms));
                // Like the engine's clock: skip what was missed.
                n = contract::stream_position(qpc() - epoch, frequency) / period + 1;
                continue;
            }
        }
        let one_period = contract::boundary_qpc(0, frequency, 1);
        if now - due > one_period {
            out.late_blocks += 1;
        }
        if now - due >= 3 * one_period {
            out.own_stalls += 1;
            n = contract::stream_position(now - epoch, frequency) / period + 1;
            continue;
        }

        if control.running.load(Ordering::Acquire) == 1 {
            let run_qpc = control.stream_run_qpc.load(Ordering::Acquire);
            let frames = control.buffer_frames.load(Ordering::Acquire);
            if frames == contract::BUFFER_FRAMES {
                let position = contract::stream_position(due - run_qpc, frequency);
                match kind {
                    EndpointKind::Render => {
                        if let Some(first) = contract::render_read_start(position) {
                            for i in 0..period {
                                let at = block + EndpointLayout::frame(first + i, frames);
                                let sample = std::ptr::read_volatile(at as *const i32);
                                out.render_peak = out.render_peak.max((sample as f64 / 2_147_483_648.0).abs());
                            }
                        }
                    }
                    EndpointKind::Capture => {
                        let first = contract::capture_write_start(position);
                        for i in 0..period {
                            let frame = first + i;
                            // Both are placed by the stream's own frames.
                            let level = match feed {
                                Feed::Tone => ((frame % 48) as f64 / 48.0 * std::f64::consts::TAU).sin() * 0.5,
                                Feed::Impulses { every } if frame % every.max(1) == 0 => 0.5,
                                Feed::Impulses { .. } => 0.0,
                            };
                            let sample = (level * 2_147_483_647.0) as i32;
                            let at = block + EndpointLayout::frame(frame, frames);
                            std::ptr::write_volatile(at as *mut i32, sample);
                            std::ptr::write_volatile((at + 4) as *mut i32, sample);
                        }
                    }
                }
            }
        }

        // Block n is done.
        control.engine_frames.store((n + 1) * period, Ordering::Release);
        control.engine_updated_qpc.store(qpc(), Ordering::Release);
        out.blocks += 1;
        n += 1;
    }
    let _ = CloseHandle(timer);
    out
}
