//! WIN-18, the engine's part (chapter 90 §9.3; chapter 70 §2.9, §4): the
//! Windows profile-name rules, the rename retry and the test-only
//! configuration-directory override. The rules are pure, so they run on
//! every platform. (The autostart value is the shell's half of WIN-18.)

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cachyq_engine::persist::{config_dir_override, rename_retrying, windows_name_ok, ConfigOverride, RENAME_TRIES};

#[test]
fn win18_windows_refuses_these_profile_names() {
    for bad in ["a:b", "a?", "x.", "CON", "con.txt", "Lpt9", "nul", "a<b", "a>b", "a\"b", "a|b", "a*b", "COM1", "aux.tar.gz", "PRN"] {
        assert!(!windows_name_ok(bad), "{bad:?} must be refused");
    }
    for good in ["CONSOLE", "COM10", "Mix.1", "Default", "LPT", "nul2", "Streaming 2"] {
        assert!(windows_name_ok(good), "{good:?} must be accepted");
    }
}

fn held_error() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "held open by another program")
}

#[test]
fn win18_a_rename_held_for_200_ms_succeeds() {
    let until = Instant::now() + Duration::from_millis(200);
    let mut tries = 0;
    let r = rename_retrying(RENAME_TRIES, Duration::from_millis(50), || {
        tries += 1;
        if Instant::now() < until {
            Err(held_error())
        } else {
            Ok(())
        }
    });
    assert!(r.is_ok());
    assert!((4..=7).contains(&tries), "{tries} tries");
}

#[test]
fn win18_a_rename_held_throughout_fails_after_ten_tries() {
    let mut tries = 0;
    let t = Instant::now();
    let r = rename_retrying(RENAME_TRIES, Duration::from_millis(50), || {
        tries += 1;
        Err(held_error())
    });
    assert_eq!(r.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(tries, 10);
    assert!(t.elapsed() >= Duration::from_millis(450), "50 ms apart");
}

#[test]
fn a_rename_that_fails_for_another_reason_is_not_retried() {
    let mut tries = 0;
    let r = rename_retrying(RENAME_TRIES, Duration::from_millis(50), || {
        tries += 1;
        Err(io::Error::new(io::ErrorKind::NotFound, "gone"))
    });
    assert!(r.is_err());
    assert_eq!(tries, 1);
}

#[test]
fn the_config_dir_override_needs_both_conditions() {
    let test_dir = "C:\\Users\\t\\AppData\\Local\\Temp\\cachyq-audio-mixer-test.abc";
    assert_eq!(config_dir_override(Some(test_dir), Some("1")), ConfigOverride::Use(PathBuf::from(test_dir)));
    assert_eq!(config_dir_override(Some(test_dir), None), ConfigOverride::Ignored, "without the test-driver switch");
    assert_eq!(config_dir_override(Some(test_dir), Some("0")), ConfigOverride::Ignored);
    assert_eq!(config_dir_override(Some("C:\\Users\\t\\AppData\\Roaming\\x"), Some("1")), ConfigOverride::Ignored, "without the marker");
    assert_eq!(config_dir_override(None, Some("1")), ConfigOverride::Unset);
    assert_eq!(config_dir_override(Some(""), Some("1")), ConfigOverride::Unset);
}
