//! Registering a real-time thread with the multimedia class scheduler
//! (chapter 70 §2.1). Elsewhere than Windows there is nothing to register
//! with, and the tests do not need it.

/// Held for as long as the thread should keep its "Pro Audio" priority.
pub struct ProAudio {
    #[cfg(windows)]
    _registration: Option<super::win::clock::Registration>,
}

/// Registers the calling thread under the "Pro Audio" task. A refusal is
/// logged and the thread runs at its ordinary priority.
pub fn join_pro_audio() -> ProAudio {
    ProAudio {
        #[cfg(windows)]
        _registration: super::win::clock::Registration::pro_audio(),
    }
}
