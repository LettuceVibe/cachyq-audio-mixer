//! The Easy route MUTE and SOLO keys while another app has the focus (owner
//! request, 2026-11-12; read from the keyboard devices since 2026-12-19).
//!
//! The shell reads the kernel's input devices (`/dev/input/event*`, the
//! evdev interface) and watches for the bound keys. Nothing is grabbed: the
//! focused app still gets every key, so a bound letter still types (the
//! owner's choice over the desktop portal's GlobalShortcuts, which takes a
//! bound key away from every app). It needs no particular desktop: any
//! distribution, Wayland or X11. Each press and release of a bound key
//! reaches the page as a `global-key` event (`down` true or false), so a
//! hold-mode control is on while the key is held.
//!
//! Reading the devices needs the user in the `input` group (and, in the
//! Flatpak, `--device=all`). When no device can be opened, nothing is
//! reported, the `global-keys` status says so, and the page's in-window
//! listener stays the only one.
//!
//! One thread looks for devices every two seconds (a keyboard plugged in
//! later is picked up); each open device has a thread that blocks on reads
//! and ends when the device goes away.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use cachyq_protocol::EasyRoute;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

/// One key went down (`down: true`) or up: `{ id, down }`.
pub const EVENT_KEY: &str = "global-key";
/// The reader's state changed: a [`Status`].
pub const EVENT_STATUS: &str = "global-keys";

const INPUT_DIR: &str = "/dev/input";
const SCAN_EVERY: Duration = Duration::from_secs(2);

/// What the page needs to know: whether the shell reads the keys
/// (`portal`, the field's name from the earlier portal build, kept for the
/// page), and which shortcut ids it watches (the page leaves those keys to
/// the shell while its window has the focus, so a press is not counted
/// twice).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Status {
    pub portal: bool,
    pub bound: Vec<String>,
}

/// One bound control: its id and the page key name it waits for.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
    pub id: String,
    pub key: String,
}

/// The id of a control of a column bound to a key: `mute|KeyN|in:Mic`. The
/// page splits it at the first two `|` (a label may hold one; the control
/// and key never do); a press of an id whose key is no longer the control's
/// is ignored there.
pub fn shortcut_id(control: &str, key: &str, column: &str) -> String {
    format!("{control}|{key}|{column}")
}

/// Every bound control of the record whose key the devices can report, in
/// column order, MUTE before SOLO.
pub fn shortcuts(route: &EasyRoute) -> Vec<Shortcut> {
    let mut out = Vec::new();
    for (column, keys) in &route.strips {
        for (control, key) in [("mute", &keys.mute_key), ("solo", &keys.solo_key)] {
            if let Some(key) = key {
                if parse_name(key).is_some() {
                    out.push(Shortcut { id: shortcut_id(control, key, column), key: key.clone() });
                }
            }
        }
    }
    out
}

/// The modifiers of a key name, as the page writes them.
const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
const SUPER: u8 = 8;

/// A page key name (`Ctrl+Shift+KeyM`) as modifiers and a device key code,
/// or None for an unknown modifier or a key the table does not hold.
pub fn parse_name(name: &str) -> Option<(u8, u16)> {
    let mut parts: Vec<&str> = name.split('+').collect();
    let code = parts.pop()?;
    let mut mods = 0;
    for m in parts {
        mods |= match m {
            "Ctrl" => CTRL,
            "Alt" => ALT,
            "Shift" => SHIFT,
            "Super" => SUPER,
            _ => return None,
        };
    }
    let code = KEYS.iter().find(|(n, _)| *n == code)?.1;
    Some((mods, code))
}

/// The modifier a device key code is, if it is one.
fn modifier(code: u16) -> Option<u8> {
    match code {
        29 | 97 => Some(CTRL),
        56 | 100 => Some(ALT),
        42 | 54 => Some(SHIFT),
        125 | 126 => Some(SUPER),
        _ => None,
    }
}

/// Page key codes (`KeyboardEvent.code`) and the kernel's key codes for the
/// same physical keys (linux/input-event-codes.h).
const KEYS: &[(&str, u16)] = &[
    ("Escape", 1),
    ("Digit1", 2),
    ("Digit2", 3),
    ("Digit3", 4),
    ("Digit4", 5),
    ("Digit5", 6),
    ("Digit6", 7),
    ("Digit7", 8),
    ("Digit8", 9),
    ("Digit9", 10),
    ("Digit0", 11),
    ("Minus", 12),
    ("Equal", 13),
    ("Backspace", 14),
    ("Tab", 15),
    ("KeyQ", 16),
    ("KeyW", 17),
    ("KeyE", 18),
    ("KeyR", 19),
    ("KeyT", 20),
    ("KeyY", 21),
    ("KeyU", 22),
    ("KeyI", 23),
    ("KeyO", 24),
    ("KeyP", 25),
    ("BracketLeft", 26),
    ("BracketRight", 27),
    ("Enter", 28),
    ("KeyA", 30),
    ("KeyS", 31),
    ("KeyD", 32),
    ("KeyF", 33),
    ("KeyG", 34),
    ("KeyH", 35),
    ("KeyJ", 36),
    ("KeyK", 37),
    ("KeyL", 38),
    ("Semicolon", 39),
    ("Quote", 40),
    ("Backquote", 41),
    ("Backslash", 43),
    ("KeyZ", 44),
    ("KeyX", 45),
    ("KeyC", 46),
    ("KeyV", 47),
    ("KeyB", 48),
    ("KeyN", 49),
    ("KeyM", 50),
    ("Comma", 51),
    ("Period", 52),
    ("Slash", 53),
    ("NumpadMultiply", 55),
    ("Space", 57),
    ("F1", 59),
    ("F2", 60),
    ("F3", 61),
    ("F4", 62),
    ("F5", 63),
    ("F6", 64),
    ("F7", 65),
    ("F8", 66),
    ("F9", 67),
    ("F10", 68),
    ("NumLock", 69),
    ("ScrollLock", 70),
    ("Numpad7", 71),
    ("Numpad8", 72),
    ("Numpad9", 73),
    ("NumpadSubtract", 74),
    ("Numpad4", 75),
    ("Numpad5", 76),
    ("Numpad6", 77),
    ("NumpadAdd", 78),
    ("Numpad1", 79),
    ("Numpad2", 80),
    ("Numpad3", 81),
    ("Numpad0", 82),
    ("NumpadDecimal", 83),
    ("IntlBackslash", 86),
    ("F11", 87),
    ("F12", 88),
    ("NumpadEnter", 96),
    ("NumpadDivide", 98),
    ("PrintScreen", 99),
    ("Home", 102),
    ("ArrowUp", 103),
    ("PageUp", 104),
    ("ArrowLeft", 105),
    ("ArrowRight", 106),
    ("End", 107),
    ("ArrowDown", 108),
    ("PageDown", 109),
    ("Insert", 110),
    ("Delete", 111),
    ("NumpadEqual", 117),
    ("Pause", 119),
    ("ContextMenu", 127),
    ("F13", 183),
    ("F14", 184),
    ("F15", 185),
    ("F16", 186),
    ("F17", 187),
    ("F18", 188),
    ("F19", 189),
    ("F20", 190),
    ("F21", 191),
    ("F22", 192),
    ("F23", 193),
    ("F24", 194),
];

/// What the device threads share: the bound keys, the modifiers held on any
/// device, and the ids each held key started (so its release ends them even
/// when a modifier went up first).
#[derive(Default)]
struct Keys {
    /// (modifiers, key code) → shortcut ids.
    bound: HashMap<(u8, u16), Vec<String>>,
    /// Modifier key codes down, on any device.
    mods_down: HashSet<u16>,
    /// Key code → the ids its press started.
    held: HashMap<u16, Vec<String>>,
}

impl Keys {
    fn mods(&self) -> u8 {
        self.mods_down.iter().filter_map(|c| modifier(*c)).fold(0, |a, m| a | m)
    }

    /// A key went down (`value` 1), up (0) or repeated (2): the events to
    /// send, as (id, down).
    fn key(&mut self, code: u16, value: i32) -> Vec<(String, bool)> {
        if modifier(code).is_some() {
            if value == 1 {
                self.mods_down.insert(code);
            } else if value == 0 {
                self.mods_down.remove(&code);
            }
            return Vec::new();
        }
        match value {
            1 => {
                let ids = self.bound.get(&(self.mods(), code)).cloned().unwrap_or_default();
                if !ids.is_empty() {
                    self.held.insert(code, ids.clone());
                }
                ids.into_iter().map(|id| (id, true)).collect()
            }
            0 => self.held.remove(&code).unwrap_or_default().into_iter().map(|id| (id, false)).collect(),
            _ => Vec::new(),
        }
    }
}

/// The handle kept in Tauri's state.
pub struct GlobalKeys {
    keys: Arc<Mutex<Keys>>,
    status: Arc<Mutex<Status>>,
    app: AppHandle,
    /// Whether at least one device is open.
    reading: Arc<Mutex<bool>>,
}

impl GlobalKeys {
    /// Starts looking for devices, with the saved record.
    pub fn start(app: AppHandle, route: EasyRoute) -> Self {
        let me = Self {
            keys: Arc::new(Mutex::new(Keys::default())),
            status: Arc::new(Mutex::new(Status::default())),
            app,
            reading: Arc::new(Mutex::new(false)),
        };
        me.rebind(route);
        let (app, keys, status, reading) =
            (me.app.clone(), Arc::clone(&me.keys), Arc::clone(&me.status), Arc::clone(&me.reading));
        let started = thread::Builder::new()
            .name("cachyq-global-keys".into())
            .spawn(move || scan(app, keys, status, reading));
        if let Err(e) = started {
            log::warn!("global keys: cannot start the thread ({e}); keys act in the window only");
        }
        me
    }

    /// After a save: watch the record's keys.
    pub fn rebind(&self, route: EasyRoute) {
        let wanted = shortcuts(&route);
        if let Ok(mut k) = self.keys.lock() {
            k.bound.clear();
            for s in &wanted {
                if let Some(at) = parse_name(&s.key) {
                    k.bound.entry(at).or_default().push(s.id.clone());
                }
            }
        }
        let reading = self.reading.lock().map(|r| *r).unwrap_or(false);
        publish(&self.app, &self.status, &self.keys, reading);
    }

    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

fn publish(app: &AppHandle, status: &Mutex<Status>, keys: &Mutex<Keys>, reading: bool) {
    let next = if reading {
        let mut bound: Vec<String> =
            keys.lock().map(|k| k.bound.values().flatten().cloned().collect()).unwrap_or_default();
        bound.sort();
        Status { portal: true, bound }
    } else {
        Status::default()
    };
    if let Ok(mut s) = status.lock() {
        if *s == next {
            return;
        }
        *s = next.clone();
    }
    log::info!("global keys: devices {}, watching {:?}", if next.portal { "read" } else { "not read" }, next.bound);
    let _ = app.emit(EVENT_STATUS, next);
}

/// Every two seconds: open the event devices not open yet.
fn scan(app: AppHandle, keys: Arc<Mutex<Keys>>, status: Arc<Mutex<Status>>, reading: Arc<Mutex<bool>>) {
    let open: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));
    let mut told = false;
    loop {
        let mut denied = 0;
        let mut found = 0;
        if let Ok(dir) = fs::read_dir(INPUT_DIR) {
            for entry in dir.flatten() {
                let path = entry.path();
                if !path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("event")) {
                    continue;
                }
                found += 1;
                if open.lock().map(|o| o.contains(&path)).unwrap_or(true) {
                    continue;
                }
                match File::open(&path) {
                    Ok(file) => {
                        log::debug!("global keys: reading {}", path.display());
                        if let Ok(mut o) = open.lock() {
                            o.insert(path.clone());
                        }
                        let (d_app, d_keys, d_status, d_reading, d_open) =
                            (app.clone(), Arc::clone(&keys), Arc::clone(&status), Arc::clone(&reading), Arc::clone(&open));
                        let spawned = thread::Builder::new().name("cachyq-key-device".into()).spawn(move || {
                            read_device(&d_app, file, &d_keys);
                            log::debug!("global keys: {} closed", path.display());
                            let none_left = d_open
                                .lock()
                                .map(|mut o| {
                                    o.remove(&path);
                                    o.is_empty()
                                })
                                .unwrap_or(false);
                            if none_left {
                                set_reading(&d_app, &d_status, &d_keys, &d_reading, false);
                            }
                        });
                        if spawned.is_ok() {
                            set_reading(&app, &status, &keys, &reading, true);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => denied += 1,
                    Err(_) => {}
                }
            }
        }
        let none_open = open.lock().map(|o| o.is_empty()).unwrap_or(true);
        if none_open && !told {
            told = true;
            if denied > 0 {
                log::warn!(
                    "global keys: no permission to read the keyboard devices ({denied} of {found} refused); \
                     add the user to the input group and log in again. Keys act in the window only"
                );
            } else {
                log::info!("global keys: no input devices found in {INPUT_DIR}; keys act in the window only");
            }
        }
        thread::sleep(SCAN_EVERY);
    }
}

fn set_reading(app: &AppHandle, status: &Mutex<Status>, keys: &Mutex<Keys>, reading: &Mutex<bool>, on: bool) {
    if let Ok(mut r) = reading.lock() {
        *r = on;
    }
    publish(app, status, keys, on);
}

/// The kernel's `struct input_event`: a `timeval` (two longs), then type,
/// code (u16) and value (i32).
const TIME_BYTES: usize = 2 * std::mem::size_of::<std::ffi::c_long>();
const EVENT_BYTES: usize = TIME_BYTES + 8;
const EV_KEY: u16 = 1;

/// Reads one device's events until it goes away.
fn read_device(app: &AppHandle, mut file: File, keys: &Mutex<Keys>) {
    let mut buf = [0u8; EVENT_BYTES * 64];
    loop {
        let n = match file.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        for ev in buf[..n].chunks_exact(EVENT_BYTES) {
            let t = &ev[TIME_BYTES..];
            let kind = u16::from_ne_bytes([t[0], t[1]]);
            if kind != EV_KEY {
                continue;
            }
            let code = u16::from_ne_bytes([t[2], t[3]]);
            let value = i32::from_ne_bytes([t[4], t[5], t[6], t[7]]);
            let sends = keys.lock().map(|mut k| k.key(code, value)).unwrap_or_default();
            for (id, down) in sends {
                let _ = app.emit(EVENT_KEY, serde_json::json!({ "id": id, "down": down }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cachyq_protocol::StripKeys;

    #[test]
    fn key_names_map_to_device_codes() {
        assert_eq!(parse_name("KeyN"), Some((0, 49)));
        assert_eq!(parse_name("Ctrl+Shift+KeyM"), Some((CTRL | SHIFT, 50)));
        assert_eq!(parse_name("Ctrl+Alt+Shift+Super+Digit1"), Some((CTRL | ALT | SHIFT | SUPER, 2)));
        assert_eq!(parse_name("NumpadDecimal"), Some((0, 83)));
        assert_eq!(parse_name("F13"), Some((0, 183)));
        assert_eq!(parse_name("ArrowUp"), Some((0, 103)));
        assert_eq!(parse_name("F25"), None);
        assert_eq!(parse_name("Lang1"), None);
        assert_eq!(parse_name("Hyper+KeyA"), None);
        assert_eq!(parse_name(""), None);
    }

    #[test]
    fn one_shortcut_per_bound_control() {
        let mut strips = std::collections::BTreeMap::new();
        strips.insert(
            "in:Mic".to_string(),
            StripKeys { mute_key: Some("Ctrl+KeyM".into()), solo_key: Some("Lang1".into()), ..StripKeys::default() },
        );
        strips.insert("in:Game|1".to_string(), StripKeys { solo_hold: true, ..StripKeys::default() });
        let list = shortcuts(&EasyRoute { on: false, strips });
        assert_eq!(list, [Shortcut { id: "mute|Ctrl+KeyM|in:Mic".into(), key: "Ctrl+KeyM".into() }]);
        assert_eq!(shortcut_id("solo", "KeyN", "in:Game|1"), "solo|KeyN|in:Game|1");
    }

    fn keys_with(binds: &[(&str, &str)]) -> Keys {
        let mut k = Keys::default();
        for (name, id) in binds {
            k.bound.entry(parse_name(name).unwrap()).or_default().push(id.to_string());
        }
        k
    }

    #[test]
    fn a_press_and_its_release_are_reported_and_repeats_are_not() {
        let mut k = keys_with(&[("KeyN", "mute|KeyN|in:Mic")]);
        assert_eq!(k.key(49, 1), [("mute|KeyN|in:Mic".to_string(), true)]);
        assert!(k.key(49, 2).is_empty());
        assert_eq!(k.key(49, 0), [("mute|KeyN|in:Mic".to_string(), false)]);
        assert!(k.key(48, 1).is_empty());
    }

    #[test]
    fn modifiers_must_match_and_a_release_ends_what_its_press_started() {
        let mut k = keys_with(&[("Ctrl+KeyM", "mute|Ctrl+KeyM|in:Mic"), ("KeyM", "solo|KeyM|in:Mic")]);
        k.key(97, 1); // right Ctrl down
        assert_eq!(k.key(50, 1), [("mute|Ctrl+KeyM|in:Mic".to_string(), true)]);
        k.key(97, 0); // Ctrl up before M
        assert_eq!(k.key(50, 0), [("mute|Ctrl+KeyM|in:Mic".to_string(), false)]);
        assert_eq!(k.key(50, 1), [("solo|KeyM|in:Mic".to_string(), true)]);
        k.key(50, 0);
        k.key(42, 1); // Shift: no bind for Shift+M
        assert!(k.key(50, 1).is_empty());
    }

    #[test]
    fn the_event_size_is_the_kernels() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(EVENT_BYTES, 24);
        #[cfg(target_pointer_width = "32")]
        assert_eq!(EVENT_BYTES, 16);
    }
}
