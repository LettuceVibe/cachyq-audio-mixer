//! The Easy route MUTE and SOLO keys while another app has the focus (owner
//! request, 2026-11-12): each bound control is registered with the desktop
//! portal's `org.freedesktop.portal.GlobalShortcuts`, and its `Activated` and
//! `Deactivated` signals reach the page as `global-key` events (`down` true
//! or false), so a hold-mode control is on while the key is held.
//!
//! The portal session is opened only once a key is bound. When the portal is
//! missing or refuses, the page's in-window listener stays the only one, and
//! the `global-keys` status says so. Every saved preference record comes here
//! (`rebind`); the portal is asked again only when the set of shortcuts
//! changed, since a new set may show the desktop's confirmation dialog.
//!
//! Everything talking D-Bus runs on plain threads: zbus's blocking calls
//! start their own runtime and must not run inside Tauri's.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use cachyq_protocol::EasyRoute;
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

/// One key went down (`down: true`) or up: `{ id, down }`.
pub const EVENT_KEY: &str = "global-key";
/// The portal's state changed: a [`Status`].
pub const EVENT_STATUS: &str = "global-keys";

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";

/// What the page needs to know: whether the portal took the shortcuts, and
/// which ones have a trigger there (the page leaves those keys to the portal
/// while its window has the focus, so a press is not counted twice).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Status {
    pub portal: bool,
    pub bound: Vec<String>,
}

/// One shortcut as the portal is asked for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
    pub id: String,
    pub description: String,
    pub trigger: Option<String>,
}

/// The shortcut's id for a control of a column bound to a key:
/// `mute|KeyN|in:Mic`. The key is part of the id because a desktop keeps the
/// trigger it first stored for an id and ignores a later `preferred_trigger`
/// (KDE does): with the key in the id, binding a new key is a new shortcut,
/// which the desktop takes with the key asked for. The page splits it at the
/// first two `|` (a label may hold one; the control and key never do).
pub fn shortcut_id(control: &str, key: &str, column: &str) -> String {
    format!("{control}|{key}|{column}")
}

/// How a key name is shown in the desktop's shortcut list: `Ctrl+KeyM` →
/// `Ctrl+M`, `Digit1` → `1`, `Numpad5` → `Num 5`, `ArrowUp` → `Up`.
pub fn key_label(name: &str) -> String {
    let code = &name[name.rfind('+').map_or(0, |i| i + 1)..];
    let mods = &name[..name.len() - code.len()];
    let label = if let Some(c) = code.strip_prefix("Key").filter(|c| c.len() == 1) {
        c.to_string()
    } else if let Some(d) = code.strip_prefix("Digit").filter(|d| d.len() == 1) {
        d.to_string()
    } else if let Some(n) = code.strip_prefix("Numpad") {
        format!("Num {n}")
    } else if let Some(a) = code.strip_prefix("Arrow") {
        a.to_string()
    } else {
        code.to_string()
    };
    format!("{mods}{label}")
}

/// Every bound control of the record, in column order, MUTE before SOLO.
pub fn shortcuts(route: &EasyRoute) -> Vec<Shortcut> {
    let mut out = Vec::new();
    for (column, keys) in &route.strips {
        let label = column.strip_prefix("in:").unwrap_or(column);
        for (control, key) in [("mute", &keys.mute_key), ("solo", &keys.solo_key)] {
            if let Some(key) = key {
                out.push(Shortcut {
                    id: shortcut_id(control, key, column),
                    description: format!("{} {label} ({})", control.to_uppercase(), key_label(key)),
                    trigger: trigger(key),
                });
            }
        }
    }
    out
}

/// The portal's trigger for a page key name (`Ctrl+Shift+KeyM` →
/// `CTRL+SHIFT+m`): the XDG shortcuts format, modifiers CTRL, ALT, SHIFT and
/// LOGO, then an xkb key name. None for a key with no known name; the desktop
/// then asks the user for one.
///
/// A number-pad key also carries NUM (`Numpad5` → `NUM+KP_5`): KDE's portal
/// reads NUM as Qt's keypad flag and does not add it for a `KP_` name by
/// itself, so without it the shortcut lands on the main-row key (`KP_Decimal`
/// was stored as `.`, and the number-pad `.` never fired it).
pub fn trigger(name: &str) -> Option<String> {
    let mut parts: Vec<&str> = name.split('+').collect();
    let code = parts.pop()?;
    let mut out = Vec::new();
    for m in parts {
        out.push(match m {
            "Ctrl" => "CTRL",
            "Alt" => "ALT",
            "Shift" => "SHIFT",
            "Super" => "LOGO",
            _ => return None,
        });
    }
    let key = keysym(code)?;
    if code.starts_with("Numpad") {
        out.push("NUM");
    }
    out.push(&key);
    Some(out.join("+"))
}

/// The xkb key name for a page key code (the physical key, US layout).
fn keysym(code: &str) -> Option<String> {
    if let Some(c) = code.strip_prefix("Key") {
        if c.len() == 1 && c.as_bytes()[0].is_ascii_uppercase() {
            return Some(c.to_ascii_lowercase());
        }
    }
    if let Some(d) = code.strip_prefix("Digit") {
        if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() {
            return Some(d.to_string());
        }
    }
    if let Some(n) = code.strip_prefix('F') {
        if n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) {
            return Some(code.to_string());
        }
    }
    if let Some(n) = code.strip_prefix("Numpad") {
        let kp = match n {
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => d,
            "Add" => "Add",
            "Subtract" => "Subtract",
            "Multiply" => "Multiply",
            "Divide" => "Divide",
            "Decimal" => "Decimal",
            "Enter" => "Enter",
            "Equal" => "Equal",
            _ => return None,
        };
        return Some(format!("KP_{kp}"));
    }
    let named = match code {
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "Space" => "space",
        "Enter" => "Return",
        "Escape" => "Escape",
        "Tab" => "Tab",
        "Backspace" => "BackSpace",
        "Insert" => "Insert",
        "Delete" => "Delete",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "Prior",
        "PageDown" => "Next",
        "Pause" => "Pause",
        "ScrollLock" => "Scroll_Lock",
        "PrintScreen" => "Print",
        "ContextMenu" => "Menu",
        "NumLock" => "Num_Lock",
        "Minus" => "minus",
        "Equal" => "equal",
        "BracketLeft" => "bracketleft",
        "BracketRight" => "bracketright",
        "Backslash" => "backslash",
        "Semicolon" => "semicolon",
        "Quote" => "apostrophe",
        "Backquote" => "grave",
        "Comma" => "comma",
        "Period" => "period",
        "Slash" => "slash",
        "IntlBackslash" => "less",
        _ => return None,
    };
    Some(named.to_string())
}

/// The handle kept in Tauri's state.
pub struct GlobalKeys {
    tx: Mutex<Sender<EasyRoute>>,
    status: Arc<Mutex<Status>>,
}

impl GlobalKeys {
    /// Starts the worker thread with the saved record.
    pub fn start(app: AppHandle, route: EasyRoute) -> Self {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let _ = tx.send(route);
        let shared = Arc::clone(&status);
        let started = thread::Builder::new().name("cachyq-global-keys".into()).spawn(move || run(app, rx, shared));
        if let Err(e) = started {
            log::warn!("global keys: cannot start the thread ({e}); keys act in the window only");
        }
        Self { tx: Mutex::new(tx), status }
    }

    /// After a save: bind again if the shortcuts changed.
    pub fn rebind(&self, route: EasyRoute) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(route);
        }
    }

    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

fn publish(app: &AppHandle, status: &Mutex<Status>, next: Status) {
    if let Ok(mut s) = status.lock() {
        if *s == next {
            return;
        }
        *s = next.clone();
    }
    log::info!("global keys: portal {}, bound {:?}", if next.portal { "on" } else { "off" }, next.bound);
    let _ = app.emit(EVENT_STATUS, next);
}

fn run(app: AppHandle, rx: Receiver<EasyRoute>, status: Arc<Mutex<Status>>) {
    let mut portal: Option<Portal> = None;
    let mut unavailable = false;
    let mut last: Option<Vec<Shortcut>> = None;
    while let Ok(mut route) = rx.recv() {
        // Only the newest record counts.
        while let Ok(newer) = rx.try_recv() {
            route = newer;
        }
        let wanted = shortcuts(&route);
        if last.as_ref() == Some(&wanted) || unavailable {
            continue;
        }
        if portal.is_none() {
            if wanted.is_empty() {
                last = Some(wanted);
                continue;
            }
            match Portal::open(&app, Arc::clone(&status)) {
                Ok(p) => portal = Some(p),
                Err(e) => {
                    log::info!("global keys: no portal ({e}); keys act in the window only");
                    unavailable = true;
                    publish(&app, &status, Status::default());
                    continue;
                }
            }
        }
        let Some(p) = portal.as_mut() else { continue };
        match p.bind(&wanted) {
            Ok(bound) => publish(&app, &status, Status { portal: true, bound }),
            Err(e) => {
                log::warn!("global keys: the portal did not bind ({e}); keys act in the window only");
                publish(&app, &status, Status::default());
            }
        }
        last = Some(wanted);
    }
}

type Options<'a> = HashMap<&'a str, Value<'a>>;
type Results = HashMap<String, OwnedValue>;

struct Portal {
    conn: Connection,
    session: Arc<Mutex<Option<OwnedObjectPath>>>,
    tokens: AtomicU32,
}

impl Portal {
    fn open(app: &AppHandle, status: Arc<Mutex<Status>>) -> zbus::Result<Self> {
        let portal = Self::connect(&app.config().identifier)?;
        listen(portal.conn.clone(), Arc::clone(&portal.session), app.clone(), status)?;
        Ok(portal)
    }

    /// The session bus, the app registered, the portal's version checked.
    fn connect(app_id: &str) -> zbus::Result<Self> {
        let conn = Connection::session()?;
        // Outside a sandbox the portal knows the app by what it registers,
        // before any other portal call on this connection (portal 1.19 and
        // later; an older one has no registry and the call fails harmlessly).
        if std::env::var_os("FLATPAK_ID").is_none() {
            let registry = Proxy::new(&conn, DEST, PATH, "org.freedesktop.host.portal.Registry")?;
            if let Err(e) = registry.call_method("Register", &(app_id, Options::new())) {
                log::debug!("global keys: registry: {e}");
            }
        }
        let gs = Proxy::new(&conn, DEST, PATH, IFACE)?;
        let version: u32 = gs.get_property("version")?;
        log::info!("global keys: portal GlobalShortcuts version {version}");
        Ok(Self { conn, session: Arc::new(Mutex::new(None)), tokens: AtomicU32::new(0) })
    }

    fn token(&self) -> String {
        format!("cachyq{}_{}", std::process::id(), self.tokens.fetch_add(1, Ordering::Relaxed))
    }

    /// Calls a portal method that answers through a Request object and waits
    /// for its `Response` (the desktop may first show a dialog).
    fn request<B>(&self, method: &str, token: &str, body: &B) -> Result<Results, String>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        let sender = self.conn.unique_name().ok_or("no bus name")?.trim_start_matches(':').replace('.', "_");
        let path = format!("{PATH}/request/{sender}/{token}");
        let req = Proxy::new(&self.conn, DEST, path.as_str(), "org.freedesktop.portal.Request").map_err(|e| e.to_string())?;
        let mut responses = req.receive_signal("Response").map_err(|e| e.to_string())?;
        let gs = Proxy::new(&self.conn, DEST, PATH, IFACE).map_err(|e| e.to_string())?;
        let reply = gs.call_method(method, body).map_err(|e| format!("{method}: {e}"))?;
        let handle: OwnedObjectPath = reply.body().deserialize().map_err(|e| e.to_string())?;
        if handle.as_str() != path {
            return Err(format!("{method}: unexpected request path {}", handle.as_str()));
        }
        let msg = responses.next().ok_or("no response")?;
        let (code, results): (u32, Results) = msg.body().deserialize().map_err(|e| e.to_string())?;
        match code {
            0 => Ok(results),
            1 => Err(format!("{method}: cancelled by the user")),
            n => Err(format!("{method}: failed ({n})")),
        }
    }

    fn close_session(&self) {
        let old = self.session.lock().ok().and_then(|mut s| s.take());
        if let Some(path) = old {
            let closed = Proxy::new(&self.conn, DEST, path.as_str(), "org.freedesktop.portal.Session")
                .and_then(|p| p.call_method("Close", &()).map(|_| ()));
            if let Err(e) = closed {
                log::debug!("global keys: closing the old session: {e}");
            }
        }
    }

    /// A new session, kept as the current one.
    fn create_session(&self) -> Result<OwnedObjectPath, String> {
        let token = self.token();
        let session_token = self.token();
        let mut options = Options::new();
        options.insert("handle_token", Value::from(token.as_str()));
        options.insert("session_handle_token", Value::from(session_token.as_str()));
        let results = self.request("CreateSession", &token, &(options,))?;
        let session = session_path(&results).ok_or("CreateSession: no session handle")?;
        if let Ok(mut s) = self.session.lock() {
            *s = Some(session.clone());
        }
        Ok(session)
    }

    /// A fresh session with exactly `wanted`; returns the ids with a trigger.
    fn bind(&mut self, wanted: &[Shortcut]) -> Result<Vec<String>, String> {
        self.close_session();
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let session = self.create_session()?;

        let list: Vec<(&str, Options)> = wanted
            .iter()
            .map(|s| {
                let mut o = Options::new();
                o.insert("description", Value::from(s.description.as_str()));
                if let Some(t) = &s.trigger {
                    o.insert("preferred_trigger", Value::from(t.as_str()));
                }
                (s.id.as_str(), o)
            })
            .collect();
        let token = self.token();
        let mut options = Options::new();
        options.insert("handle_token", Value::from(token.as_str()));
        let path = ObjectPath::try_from(session.as_str()).map_err(|e| e.to_string())?;
        let results = self.request("BindShortcuts", &token, &(path, list, "", options))?;
        let bound = results.get("shortcuts").map(triggered).unwrap_or_default();
        for s in wanted {
            log::debug!("global keys: {} asked {:?}", s.id, s.trigger);
        }
        Ok(bound)
    }
}

/// `session_handle` is a string by the portal's documentation; some send an
/// object path.
fn session_path(results: &Results) -> Option<OwnedObjectPath> {
    let v = results.get("session_handle")?;
    if let Ok(s) = <&str>::try_from(&**v) {
        return OwnedObjectPath::try_from(s.to_string()).ok();
    }
    v.try_clone().ok().and_then(|v| OwnedObjectPath::try_from(v).ok())
}

/// The ids of an `a(sa{sv})` shortcut list whose `trigger_description` is not
/// empty, each logged with that description.
fn triggered(v: &OwnedValue) -> Vec<String> {
    let Ok(list) = v.try_clone().map(Vec::<(String, Results)>::try_from) else { return Vec::new() };
    let Ok(list) = list else { return Vec::new() };
    let mut out = Vec::new();
    for (id, props) in list {
        let shown = props.get("trigger_description").and_then(|t| <&str>::try_from(&**t).ok().map(str::to_string));
        log::info!("global keys: {id} → {}", shown.as_deref().unwrap_or("(no trigger)"));
        if shown.is_some_and(|t| !t.is_empty()) {
            out.push(id);
        }
    }
    out
}

/// Forwards the session's `Activated` and `Deactivated` signals to the page,
/// and follows `ShortcutsChanged` (a trigger changed in the desktop's settings).
fn listen(
    conn: Connection,
    session: Arc<Mutex<Option<OwnedObjectPath>>>,
    app: AppHandle,
    status: Arc<Mutex<Status>>,
) -> zbus::Result<()> {
    let gs = Proxy::new(&conn, DEST, PATH, IFACE)?;
    let signals = gs.receive_all_signals()?;
    let started = thread::Builder::new().name("cachyq-global-keys-signals".into()).spawn(move || {
        let _keep = conn;
        for msg in signals {
            let header = msg.header();
            let Some(member) = header.member() else { continue };
            let current = session.lock().ok().and_then(|s| s.clone());
            match member.as_str() {
                "Activated" | "Deactivated" => {
                    let Ok((path, id, _ts, _o)) = msg.body().deserialize::<(OwnedObjectPath, String, u64, Results)>()
                    else {
                        continue;
                    };
                    if current.as_ref() != Some(&path) {
                        continue;
                    }
                    let down = member.as_str() == "Activated";
                    log::debug!("global keys: {id} {}", if down { "down" } else { "up" });
                    let _ = app.emit(EVENT_KEY, serde_json::json!({ "id": id, "down": down }));
                }
                "ShortcutsChanged" => {
                    let Ok((path, list)) = msg.body().deserialize::<(OwnedObjectPath, Vec<(String, Results)>)>() else {
                        continue;
                    };
                    if current.as_ref() != Some(&path) {
                        continue;
                    }
                    let bound = list
                        .into_iter()
                        .filter(|(_, p)| {
                            p.get("trigger_description").and_then(|t| <&str>::try_from(&**t).ok()).is_some_and(|t| !t.is_empty())
                        })
                        .map(|(id, _)| id)
                        .collect();
                    publish(&app, &status, Status { portal: true, bound });
                }
                _ => {}
            }
        }
        log::debug!("global keys: signal stream ended");
    });
    started.map(|_| ()).map_err(|e| zbus::Error::Failure(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cachyq_protocol::StripKeys;

    #[test]
    fn triggers_follow_the_xdg_shortcut_format() {
        assert_eq!(trigger("Ctrl+KeyM").as_deref(), Some("CTRL+m"));
        assert_eq!(trigger("Ctrl+Alt+Shift+Super+Digit1").as_deref(), Some("CTRL+ALT+SHIFT+LOGO+1"));
        assert_eq!(trigger("F13").as_deref(), Some("F13"));
        assert_eq!(trigger("Numpad5").as_deref(), Some("NUM+KP_5"));
        assert_eq!(trigger("Shift+NumpadAdd").as_deref(), Some("SHIFT+NUM+KP_Add"));
        assert_eq!(trigger("NumpadDecimal").as_deref(), Some("NUM+KP_Decimal"));
        assert_eq!(trigger("ArrowUp").as_deref(), Some("Up"));
        assert_eq!(trigger("Alt+Backquote").as_deref(), Some("ALT+grave"));
        assert_eq!(trigger("PageDown").as_deref(), Some("Next"));
        assert_eq!(trigger("F25"), None);
        assert_eq!(trigger("Lang1"), None);
        assert_eq!(trigger("Hyper+KeyA"), None);
        assert_eq!(trigger(""), None);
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
        assert_eq!(
            list,
            [
                Shortcut { id: "mute|Ctrl+KeyM|in:Mic".into(), description: "MUTE Mic (Ctrl+M)".into(), trigger: Some("CTRL+m".into()) },
                Shortcut { id: "solo|Lang1|in:Mic".into(), description: "SOLO Mic (Lang1)".into(), trigger: None },
            ]
        );
        assert_eq!(shortcut_id("solo", "KeyN", "in:Game|1"), "solo|KeyN|in:Game|1");
        assert_eq!(key_label("NumpadDecimal"), "Num Decimal");
        assert_eq!(key_label("Shift+Digit3"), "Shift+3");
        assert_eq!(key_label("ArrowUp"), "Up");
    }

    /// By hand, on a desktop with the portal (opens and closes a session on
    /// the real session bus; binds nothing, so no dialog):
    /// `cargo test -p cachyq-audio-mixer --lib global_keys -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn the_desktop_portal_opens_a_session() {
        let portal = Portal::connect("io.github.LettuceVibe.CachyQ").expect("portal reachable");
        let session = portal.create_session().expect("session");
        println!("session {}", session.as_str());
        portal.close_session();
        assert!(portal.session.lock().unwrap().is_none());
    }
}
