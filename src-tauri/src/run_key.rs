//! Autostart on Windows: one string value in the current user's Run key
//! (chapter 70 §3.2).
//!
//! The rules (the value's name and data, "get" is "exists", "off" deletes and
//! a value already gone is not an error) are written against a small store
//! trait, so they are tested on any platform. `RegistryRun` is the real
//! store and exists only on Windows.

use cachyq_protocol::product::APP;

use crate::window_policy::MINIMIZED_FLAG;

/// The key, below `HKEY_CURRENT_USER`.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The value's name.
pub fn value_name() -> &'static str {
    APP
}

/// The value's data: the executable's full path in double quotes, a space,
/// then `--minimized`. Windows paths cannot contain `"`, so nothing inside
/// the quotes is escaped; a path that did contain one is refused rather than
/// written as a command line that means something else.
pub fn value_data(exe: &str) -> Result<String, String> {
    if exe.is_empty() {
        return Err("the program's own path is unknown".into());
    }
    if exe.contains('"') {
        return Err(format!("{exe}: a path with a double quote cannot be written to the Run key"));
    }
    Ok(format!("\"{exe}\" {MINIMIZED_FLAG}"))
}

/// Where the value lives. Every method names the value; the key is the
/// store's own business.
pub trait RunStore {
    /// Whether the value exists.
    fn exists(&self, name: &str) -> Result<bool, String>;
    /// Writes (or replaces) a string value.
    fn write(&self, name: &str, data: &str) -> Result<(), String>;
    /// Deletes the value; `Ok(false)` when it was not there.
    fn delete(&self, name: &str) -> Result<bool, String>;
}

/// "Get autostart": whether the value exists. Task Manager's Startup apps
/// page can disable the entry without removing it; that still reads `true`
/// (chapter 70 §3.2, known effect).
pub fn get(store: &impl RunStore) -> Result<bool, String> {
    store.exists(value_name())
}

/// "Set autostart": writes the value for `exe`, or deletes it. Turning it
/// off when it is already off succeeds.
pub fn set(store: &impl RunStore, exe: &str, on: bool) -> Result<(), String> {
    if on {
        store.write(value_name(), &value_data(exe)?)
    } else {
        store.delete(value_name()).map(|_| ())
    }
}

#[cfg(windows)]
pub use registry::RegistryRun;

#[cfg(windows)]
mod registry {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    use super::{RunStore, RUN_KEY};

    /// The current user's Run key.
    pub struct RegistryRun;

    fn check(code: WIN32_ERROR, what: &str) -> Result<(), String> {
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("{what}: Windows error {}", code.0))
        }
    }

    /// The key, opened (created if missing) with `access`, closed on drop.
    struct Key(HKEY);

    impl Key {
        fn open(access: windows::Win32::System::Registry::REG_SAM_FLAGS) -> Result<Key, String> {
            let path = HSTRING::from(RUN_KEY);
            let mut key = HKEY::default();
            // SAFETY: `path` outlives the call and `key` is a valid out pointer.
            let code = unsafe {
                RegCreateKeyExW(HKEY_CURRENT_USER, &path, None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, access, None, &mut key, None)
            };
            check(code, "the Run key")?;
            Ok(Key(key))
        }
    }

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the handle was opened by `Key::open` and is closed once.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    impl RegistryRun {
        /// The string value's data, or `None` when it is not there. Used by the
        /// test that checks the real key; the shell itself only asks whether
        /// the value exists.
        pub fn read(&self, name: &str) -> Result<Option<String>, String> {
            let key = Key::open(KEY_QUERY_VALUE)?;
            let name = HSTRING::from(name);
            let mut bytes = 0u32;
            // SAFETY: the first call only asks for the size.
            let code = unsafe { RegQueryValueExW(key.0, &name, None, None, None, Some(&mut bytes)) };
            if code == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            check(code, "reading the Run value")?;
            let mut buf = vec![0u8; bytes as usize];
            // SAFETY: `buf` holds `bytes` bytes, and `bytes` says so.
            let code = unsafe { RegQueryValueExW(key.0, &name, None, None, Some(buf.as_mut_ptr()), Some(&mut bytes)) };
            check(code, "reading the Run value")?;
            let units: Vec<u16> = buf[..bytes as usize].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let text = String::from_utf16_lossy(&units);
            Ok(Some(text.trim_end_matches('\0').to_string()))
        }
    }

    impl RunStore for RegistryRun {
        fn exists(&self, name: &str) -> Result<bool, String> {
            let key = Key::open(KEY_QUERY_VALUE)?;
            let name = HSTRING::from(name);
            // SAFETY: only the existence is asked for; no buffer is passed.
            let code = unsafe { RegQueryValueExW(key.0, &name, None, None, None, None) };
            if code == ERROR_FILE_NOT_FOUND {
                return Ok(false);
            }
            check(code, "reading the Run value")?;
            Ok(true)
        }

        fn write(&self, name: &str, data: &str) -> Result<(), String> {
            let key = Key::open(KEY_SET_VALUE)?;
            let name = HSTRING::from(name);
            // REG_SZ data is UTF-16 with a terminating NUL, counted in bytes.
            let wide: Vec<u8> = data.encode_utf16().chain(std::iter::once(0)).flat_map(u16::to_le_bytes).collect();
            // SAFETY: `wide` outlives the call.
            let code = unsafe { RegSetValueExW(key.0, &name, None, REG_SZ, Some(&wide)) };
            check(code, "writing the Run value")
        }

        fn delete(&self, name: &str) -> Result<bool, String> {
            let key = Key::open(KEY_SET_VALUE)?;
            let name = HSTRING::from(name);
            // SAFETY: plain call with a valid key and name.
            let code = unsafe { RegDeleteValueW(key.0, &name) };
            if code == ERROR_FILE_NOT_FOUND {
                return Ok(false);
            }
            check(code, "removing the Run value")?;
            Ok(true)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    /// An in-memory Run key. `fail` makes every call fail, like a key that
    /// cannot be opened.
    #[derive(Default)]
    struct Fake {
        values: RefCell<BTreeMap<String, String>>,
        fail: bool,
    }

    impl RunStore for Fake {
        fn exists(&self, name: &str) -> Result<bool, String> {
            if self.fail {
                return Err("denied".into());
            }
            Ok(self.values.borrow().contains_key(name))
        }
        fn write(&self, name: &str, data: &str) -> Result<(), String> {
            if self.fail {
                return Err("denied".into());
            }
            self.values.borrow_mut().insert(name.into(), data.into());
            Ok(())
        }
        fn delete(&self, name: &str) -> Result<bool, String> {
            if self.fail {
                return Err("denied".into());
            }
            Ok(self.values.borrow_mut().remove(name).is_some())
        }
    }

    const EXE: &str = r"C:\Program Files\CachyQ Virtual Audio Mixer\cachyq-audio-mixer.exe";

    #[test]
    fn the_value_is_the_quoted_path_then_the_minimized_flag() {
        assert_eq!(
            value_data(EXE).unwrap(),
            r#""C:\Program Files\CachyQ Virtual Audio Mixer\cachyq-audio-mixer.exe" --minimized"#
        );
        // A path with nothing special is quoted all the same.
        assert_eq!(value_data(r"C:\a.exe").unwrap(), r#""C:\a.exe" --minimized"#);
    }

    #[test]
    fn the_value_is_named_after_the_app_and_a_bad_path_is_refused() {
        assert_eq!(value_name(), "cachyq-audio-mixer");
        assert!(value_data("").is_err());
        assert!(value_data(r#"C:\x"y.exe"#).is_err());
    }

    #[test]
    fn get_is_whether_the_value_exists() {
        let store = Fake::default();
        assert_eq!(get(&store), Ok(false));
        set(&store, EXE, true).unwrap();
        assert_eq!(get(&store), Ok(true));
    }

    #[test]
    fn set_on_writes_the_value_and_set_on_again_replaces_it() {
        let store = Fake::default();
        set(&store, r"C:\old\m.exe", true).unwrap();
        set(&store, EXE, true).unwrap();
        let values = store.values.borrow();
        assert_eq!(values.len(), 1);
        assert_eq!(values["cachyq-audio-mixer"], value_data(EXE).unwrap());
    }

    #[test]
    fn set_off_removes_it_and_a_value_already_gone_is_not_an_error() {
        let store = Fake::default();
        set(&store, EXE, true).unwrap();
        assert_eq!(set(&store, EXE, false), Ok(()));
        assert_eq!(get(&store), Ok(false));
        assert_eq!(set(&store, EXE, false), Ok(()));
    }

    #[test]
    fn a_store_that_fails_reports_it() {
        let store = Fake { fail: true, ..Fake::default() };
        assert!(get(&store).is_err());
        assert!(set(&store, EXE, true).is_err());
        assert!(set(&store, EXE, false).is_err());
    }
}

/// WIN-18's shell part against the real current-user Run key. Uses a value
/// name of its own, so the app's real autostart value is never touched.
#[cfg(all(test, windows))]
mod registry_tests {
    use super::*;

    #[test]
    fn the_real_run_key_round_trips() {
        let store = RegistryRun;
        let name = "cachyq-shell-test-run-value";
        let _ = store.delete(name);
        assert_eq!(store.exists(name), Ok(false));
        let data = value_data(r"C:\Program Files\CachyQ Virtual Audio Mixer\cachyq-audio-mixer.exe").unwrap();
        store.write(name, &data).unwrap();
        assert_eq!(store.exists(name), Ok(true));
        assert_eq!(store.read(name), Ok(Some(data.clone())));
        // Writing again replaces it.
        store.write(name, &value_data(r"C:\b.exe").unwrap()).unwrap();
        assert_eq!(store.read(name), Ok(Some(r#""C:\b.exe" --minimized"#.to_string())));
        assert_eq!(store.delete(name), Ok(true));
        assert_eq!(store.exists(name), Ok(false));
        // A value already gone is not an error.
        assert_eq!(store.delete(name), Ok(false));
    }
}
