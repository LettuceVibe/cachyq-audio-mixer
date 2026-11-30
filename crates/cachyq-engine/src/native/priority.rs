//! Registering a real-time thread with the multimedia class scheduler
//! (chapter 70 §2.1). Elsewhere than Windows there is nothing to register
//! with, and the tests do not need it.

/// Held for as long as the thread should keep its "Pro Audio" priority.
pub struct ProAudio {
    #[cfg(windows)]
    _registration: Option<super::win::clock::Registration>,
}

/// Registers the calling thread under the "Pro Audio" task. A refusal is
/// logged and the thread runs at its ordinary priority. With `wanted`
/// false nothing is asked for: a thread on a clock that spins instead of
/// sleeping would be throttled by the scheduler, not helped.
pub fn join_pro_audio(wanted: bool) -> ProAudio {
    #[cfg(not(windows))]
    let _ = wanted;
    ProAudio {
        #[cfg(windows)]
        _registration: if wanted { super::win::clock::Registration::pro_audio() } else { None },
    }
}

/// The processor cycles the calling thread has used so far, where the
/// system counts them (Windows: `QueryThreadCycleTime`, which leaves out
/// the time the thread was taken off its processor and the time interrupts
/// took); 0 elsewhere. Real-time safe: no allocation, no lock.
pub fn thread_cycles() -> u64 {
    #[cfg(windows)]
    {
        super::win::clock::thread_cycles()
    }
    #[cfg(not(windows))]
    {
        0
    }
}
