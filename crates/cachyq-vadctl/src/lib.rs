//! The driver's test tool (chapter 90 §9): everything here talks to the real
//! `cachyqvad.sys` through its control device, so it exists on Windows only.

#[cfg(windows)]
pub mod audio;
#[cfg(windows)]
pub mod checks;
#[cfg(windows)]
pub mod control;
#[cfg(windows)]
pub mod engine;
#[cfg(windows)]
pub mod ks;
#[cfg(windows)]
pub mod stall;
pub mod latency;

/// The guard of chapter 70 §2.9: a run that would create real endpoints
/// stops here unless the test machine says so.
pub fn require_test_machine() -> Result<(), String> {
    match std::env::var("CACHYQ_TEST_DRIVER") {
        Ok(v) if v == "1" => Ok(()),
        _ => Err("CACHYQ_TEST_DRIVER=1 is not set: this creates real audio endpoints and runs only on the test machine".into()),
    }
}
