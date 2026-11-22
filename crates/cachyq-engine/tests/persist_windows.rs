//! WIN-18, the engine's part (chapter 90 §9.3; chapter 70 §2.9, §4): the
//! Windows profile-name rules, the rename retry and the test-only
//! configuration-directory override. The rules are pure, so they run on
//! every platform. (The autostart value is the shell's half of WIN-18.)

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cachyq_engine::app_routes::AppRoutes;
use cachyq_engine::mixer::{starter_layout, Devices, Shape};
use cachyq_engine::persist::{
    config_dir_override, held_from_toml, profile_from_toml, profile_to_toml, profile_to_toml_held, rename_retrying,
    windows_name_ok, ConfigOverride, HeldRoutes, Profile, Store, RENAME_TRIES,
};
use cachyq_protocol::RackOrder;

mod fixtures;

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

fn brave_profile() -> Profile {
    let devices = Devices { sinks: vec!["speakers".into()], default_sink: Some("speakers".into()), ..Devices::default() };
    let (strips, buses) = starter_layout(Shape::Full, &devices);
    let app_routes = AppRoutes::from([("Output/Audio:bin:brave".to_string(), "cachyq.strip.3".to_string())]);
    Profile { take_default_output: false, mini_mode: false, strips, buses, order: RackOrder::default(), app_routes }
}

/// The held keys (chapter 30 §5.4): omitted when empty, written sorted with
/// the top-level keys before the arrays of tables, read back as written.
#[test]
fn held_routes_are_written_with_the_top_level_keys_and_read_back() {
    let p = brave_profile();
    assert!(!profile_to_toml_held(&p, &HeldRoutes::new()).contains("held_routes"));
    let held = HeldRoutes::from(["Output/Audio:bin:zed".to_string(), "Output/Audio:bin:brave".to_string()]);
    let text = profile_to_toml_held(&p, &held);
    let line = text.find("held_routes = [\"Output/Audio:bin:brave\", \"Output/Audio:bin:zed\"]").expect("sorted");
    assert!(line < text.find("[[strips]]").unwrap());
    assert_eq!(held_from_toml(&text).unwrap(), held);
    assert_eq!(profile_from_toml(&text).unwrap(), p, "the rest of the file is unchanged");
    assert_eq!(held_from_toml(&profile_to_toml(&p)).unwrap(), HeldRoutes::new(), "absent: nothing held");
    assert!(held_from_toml("held_routes = \"x\"\nstrips = []\nbuses = []").is_err());

    let dir = fixtures::scratch("persist-held");
    let store = Store::at(&dir);
    store.save_profile_held("Default", &p, &held).unwrap();
    assert_eq!(store.load_held("Default"), held);
    assert_eq!(store.load_held("Missing"), HeldRoutes::new());
}

/// F-33: on Linux the key is ignored on load and never written, so a save
/// drops it and changes nothing else.
#[test]
fn f33_a_linux_save_drops_held_routes() {
    let p = brave_profile();
    let with = profile_to_toml_held(&p, &HeldRoutes::from(["Output/Audio:bin:brave".to_string()]));
    let loaded = profile_from_toml(&with).expect("loads without error");
    assert_eq!(loaded.app_routes.get("Output/Audio:bin:brave").map(String::as_str), Some("cachyq.strip.3"));
    let saved = profile_to_toml(&loaded);
    assert!(!saved.contains("held_routes"));
    let without: String = with.lines().filter(|l| !l.starts_with("held_routes")).map(|l| format!("{l}\n")).collect();
    assert_eq!(saved, without, "nothing else changes");
}

/// A held_routes value of the wrong type holds nothing and the profile
/// still opens (owner decision, 2026-11-22: "Nothing held").
#[test]
fn a_held_routes_value_of_the_wrong_type_holds_nothing() {
    let dir = fixtures::scratch("persist-held-bad");
    let store = Store::at(&dir);
    let p = brave_profile();
    store.save_profile("Default", &p).unwrap();
    let path = store.profile_path("Default");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("held_routes = \"Output/Audio:bin:brave\"\n{text}")).unwrap();
    assert_eq!(store.load_held("Default"), HeldRoutes::new());
    assert_eq!(store.load_profile("Default").unwrap(), p, "the profile still opens");
}
