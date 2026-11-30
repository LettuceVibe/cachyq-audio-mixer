//! The engine's clock on Windows (chapter 70 §1.6, §2.4): the performance
//! counter, a high-resolution waitable timer to wait on it, and the
//! multimedia class scheduler registration of the real-time threads.

use std::ffi::c_void;
use std::sync::atomic::AtomicBool;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_FAILED};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateWaitableTimerExW, GetCurrentThread, SetWaitableTimer,
    WaitForSingleObject, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS,
};

use windows::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use crate::native::seams::BlockClock;

/// The processor cycles the calling thread has used; 0 if the system
/// does not say.
pub fn thread_cycles() -> u64 {
    let mut cycles = 0u64;
    // SAFETY: the pseudo-handle of the calling thread and a plain
    // out-parameter.
    match unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) } {
        Ok(()) => cycles,
        Err(_) => 0,
    }
}

/// The waitable timer counts in units of 100 ns.
const TIMER_HZ: i128 = 10_000_000;

/// The performance counter, with a timer of its own for the thread that
/// waits on it. The timer is made at the first wait, so a handle that only
/// reads the counter costs nothing.
pub struct QpcClock {
    frequency: i64,
    /// The timer's handle, or 0 while there is none.
    timer: isize,
    /// Making a timer failed; waits fall back to sleeping.
    no_timer: bool,
}

impl QpcClock {
    pub fn new() -> QpcClock {
        let mut frequency = 0i64;
        // SAFETY: a plain out-parameter. The call cannot fail on any
        // Windows the engine runs on.
        let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
        QpcClock { frequency: frequency.max(1), timer: 0, no_timer: false }
    }

    fn timer(&mut self) -> Option<HANDLE> {
        if self.timer == 0 && !self.no_timer {
            // SAFETY: no attributes, no name; the handle is closed in Drop.
            let made = unsafe {
                CreateWaitableTimerExW(
                    None,
                    PCWSTR::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS.0,
                )
            };
            match made {
                Ok(handle) => self.timer = handle.0 as isize,
                Err(e) => {
                    log::warn!("no high-resolution timer ({e}); block wake-ups will be coarse");
                    self.no_timer = true;
                }
            }
        }
        (self.timer != 0).then(|| HANDLE(self.timer as *mut c_void))
    }
}

impl Default for QpcClock {
    fn default() -> Self {
        QpcClock::new()
    }
}

impl Drop for QpcClock {
    fn drop(&mut self) {
        if self.timer != 0 {
            // SAFETY: the handle is this clock's own timer.
            let _ = unsafe { CloseHandle(HANDLE(self.timer as *mut c_void)) };
        }
    }
}

impl BlockClock for QpcClock {
    fn now(&self) -> i64 {
        let mut count = 0i64;
        // SAFETY: a plain out-parameter.
        let _ = unsafe { QueryPerformanceCounter(&mut count) };
        count
    }

    fn frequency(&self) -> i64 {
        self.frequency
    }

    /// Waits until the counter reaches `due`. The timer is set, each time,
    /// to what is left until that absolute counter value, so a late or
    /// early wake-up never carries over into the next wait. (A waitable
    /// timer's own absolute times are wall-clock times, which do not follow
    /// the performance counter; the remaining time is the same thing
    /// measured on the right clock.) The caller's waits are a period long,
    /// so `cancel` need not be watched.
    fn wait_until(&mut self, due: i64, _cancel: &AtomicBool) {
        loop {
            let left = i128::from(due) - i128::from(self.now());
            if left <= 0 {
                return;
            }
            let ticks = (left * TIMER_HZ / i128::from(self.frequency)) as i64;
            if ticks == 0 {
                // Less than 100 ns to go.
                std::hint::spin_loop();
                continue;
            }
            let Some(timer) = self.timer() else {
                std::thread::sleep(std::time::Duration::from_nanos(ticks as u64 * 100));
                continue;
            };
            // A negative due time is relative. No period, no completion
            // routine, and the machine is not woken from sleep for it.
            let relative = -ticks;
            // SAFETY: the timer is this clock's own; `relative` outlives
            // the call.
            let armed = unsafe { SetWaitableTimer(timer, &relative, 0, None, None, false) };
            // SAFETY: waiting on this clock's own timer, with a time-out a
            // little past the due time in case the timer is lost.
            let waited = armed.is_ok() && unsafe { WaitForSingleObject(timer, (ticks / 10_000) as u32 + 50) } != WAIT_FAILED;
            if !waited {
                std::thread::sleep(std::time::Duration::from_nanos(ticks as u64 * 100));
            }
        }
    }

    fn another(&self) -> Box<dyn BlockClock> {
        Box::new(QpcClock { frequency: self.frequency, timer: 0, no_timer: false })
    }
}

/// A thread's registration with the multimedia class scheduler, undone
/// when dropped (on the same thread).
pub struct Registration {
    handle: isize,
}

impl Registration {
    /// Registers the calling thread under the "Pro Audio" task.
    pub fn pro_audio() -> Option<Registration> {
        let mut index = 0u32;
        // SAFETY: a constant task name and a plain out-parameter.
        match unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index) } {
            Ok(handle) => Some(Registration { handle: handle.0 as isize }),
            Err(e) => {
                log::warn!("the multimedia class scheduler refused the \"Pro Audio\" task: {e}");
                None
            }
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: the handle came from the registration above.
        let _ = unsafe { AvRevertMmThreadCharacteristics(HANDLE(self.handle as *mut c_void)) };
    }
}
