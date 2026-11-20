//! Restarting the application after a stuck engine (chapter 30 §7.17), and
//! the restarted process's wait for the old single-instance claim (§7.8).
//!
//! The pieces that decide are plain functions the tests drive; `reexec` and
//! `claim_owned` are the two seams that touch the system.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use cachyq_protocol::product::{APP_ID, ENV_PREFIX};

use crate::window_policy::MINIMIZED_FLAG;

/// The restart marker's value when set.
pub const MARKER_ON: &str = "1";
/// How long a marked process waits for the replaced process's claim.
pub const CLAIM_WAIT: Duration = Duration::from_secs(2);
/// How often it looks.
pub const CLAIM_CHECK_EVERY: Duration = Duration::from_millis(50);

/// The restart marker's name: `CACHYQ_RESTARTED`.
pub fn marker_name() -> String {
    format!("{ENV_PREFIX}_RESTARTED")
}

/// Whether a marker value says this process was restarted.
pub fn is_marked(value: Option<&OsStr>) -> bool {
    value == Some(OsStr::new(MARKER_ON))
}

/// The arguments for the restarted process (without the program): the same
/// ones, plus `--minimized` when the window is hidden now and they lack it.
pub fn restart_args(args: &[OsString], window_hidden: bool) -> Vec<OsString> {
    let mut out = args.to_vec();
    if window_hidden && !out.iter().any(|a| a == MINIMIZED_FLAG) {
        out.push(OsString::from(MINIMIZED_FLAG));
    }
    out
}

/// The environment additions for the restarted process.
pub fn restart_env() -> Vec<(OsString, OsString)> {
    vec![(OsString::from(marker_name()), OsString::from(MARKER_ON))]
}

/// The program to re-execute: this executable, or `argv[0]` when it cannot
/// be found (or the file was replaced since launch).
pub fn program(current_exe: io::Result<PathBuf>, argv0: Option<&OsStr>) -> Option<PathBuf> {
    match current_exe {
        Ok(p) if !p.to_string_lossy().ends_with(" (deleted)") => Some(p),
        _ => argv0.map(PathBuf::from),
    }
}

/// The seam that replaces the process image. On success it never returns;
/// the error says why it could not.
pub type Reexec = fn(&std::path::Path, &[OsString], &[(OsString, OsString)]) -> io::Error;

/// Replaces this process with `program args`, adding `env`.
pub fn reexec(program: &std::path::Path, args: &[OsString], env: &[(OsString, OsString)]) -> io::Error {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new(program);
        cmd.args(args);
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.exec()
    }
    #[cfg(not(unix))]
    {
        // Windows cannot replace a running process's image (chapter 70
        // §3.6): start the new process, then end this one at once, without
        // the exit path's save. Ending it closes the stuck engine's driver
        // handle, which removes its endpoints.
        let mut cmd = std::process::Command::new(program);
        cmd.args(args);
        for (k, v) in env {
            cmd.env(k, v);
        }
        match cmd.spawn() {
            Ok(_) => std::process::exit(0),
            Err(e) => e,
        }
    }
}

/// The single-instance plugin's D-Bus name: the application id with
/// `.SingleInstance` appended (chapter 30 §7.8).
pub fn claim_name() -> String {
    format!("{APP_ID}.SingleInstance")
}

/// The single-instance plugin's named mutex on Windows: the application
/// identifier with `-sim` appended, as the plugin's published source builds
/// it without its `semver` feature (chapter 70 §3.3).
pub fn claim_mutex_name() -> String {
    format!("{APP_ID}-sim")
}

/// Waits until `owned` says the claim is free, checking every
/// `CLAIM_CHECK_EVERY` for at most `CLAIM_WAIT`; `sleep` does the waiting.
/// Returns whether it became free. The single-instance rule applies after
/// this either way.
pub fn wait_for_claim(mut owned: impl FnMut() -> bool, mut sleep: impl FnMut(Duration)) -> bool {
    let mut waited = Duration::ZERO;
    loop {
        if !owned() {
            return true;
        }
        if waited >= CLAIM_WAIT {
            return false;
        }
        sleep(CLAIM_CHECK_EVERY);
        waited += CLAIM_CHECK_EVERY;
    }
}

/// Whether the claim's name has an owner on the session bus now. A bus that
/// cannot be reached counts as no owner (the plugin then launches normally).
#[cfg(target_os = "linux")]
pub fn claim_owned() -> bool {
    use gtk::gio;
    use gtk::glib::{ToVariant, VariantTy};
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return false };
    let reply = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        Some(&(claim_name(),).to_variant()),
        Some(VariantTy::new("(b)").expect("a valid type string")),
        gio::DBusCallFlags::NONE,
        500,
        gio::Cancellable::NONE,
    );
    match reply {
        Ok(v) => v.get::<(bool,)>().is_some_and(|(owned,)| owned),
        Err(_) => false,
    }
}

/// Whether the claim's named mutex exists now. The claim goes with the
/// process that made it, so this is false once the replaced process is gone.
#[cfg(windows)]
pub fn claim_owned() -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};

    // SAFETY: the handle is closed at once; only its existence is asked for.
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE.0, false, &HSTRING::from(claim_mutex_name())) {
            Ok(handle) => {
                let _ = CloseHandle(handle);
                true
            }
            Err(_) => false,
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn claim_owned() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_and_claim_names() {
        assert_eq!(marker_name(), "CACHYQ_RESTARTED");
        assert_eq!(claim_name(), "io.github.LettuceVibe.CachyQ.SingleInstance");
        assert_eq!(claim_mutex_name(), "io.github.LettuceVibe.CachyQ-sim");
        assert!(is_marked(Some(OsStr::new("1"))));
        assert!(!is_marked(Some(OsStr::new("0"))));
        assert!(!is_marked(None));
    }

    #[test]
    fn the_program_falls_back_to_argv0() {
        let argv0 = Some(OsStr::new("cachyq-audio-mixer"));
        assert_eq!(program(Ok("/app/bin/cachyq-audio-mixer".into()), argv0), Some("/app/bin/cachyq-audio-mixer".into()));
        assert_eq!(program(Ok("/app/bin/cachyq-audio-mixer (deleted)".into()), argv0), Some("cachyq-audio-mixer".into()));
        assert_eq!(program(Err(io::Error::other("no")), argv0), Some("cachyq-audio-mixer".into()));
        assert_eq!(program(Err(io::Error::other("no")), None), None);
    }
}
