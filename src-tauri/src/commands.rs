//! The operations the interface calls (chapter 30 §7.2). Each forwards one
//! engine command and answers only whether it was delivered; the engine
//! answers through events. The few marked "shell" answer here.
//!
//! Names and argument names are the ones `src/lib/ipc.ts` uses. Tauri turns
//! the interface's camel-case argument names into these snake-case ones.

use std::sync::Arc;

use cachyq_protocol::{
    AppState, BusId, CompParams, EqParams, GateParams, LimiterParams, RackOrder, StreamKind, StripKind, Target,
    UiPrefs,
};
use cachyq_protocol::EngineCommand as C;
use tauri::{Manager, State};

use crate::app::Shell;
#[cfg(not(windows))]
use crate::autostart::{self, AutostartEnv};
use crate::move_handle::MoveHandle;
use crate::tiled::{Tiled, TiledState};

type Shared<'a> = State<'a, Arc<Shell>>;
type Answer = Result<(), String>;

// ---- shell operations -------------------------------------------------------

/// The latest snapshot, waiting up to 5 s for the first one.
#[tauri::command]
pub async fn get_state(shell: Shared<'_>) -> Result<AppState, String> {
    let shell = Arc::clone(&shell);
    tauri::async_runtime::spawn_blocking(move || shell.latest.get_waiting(std::thread::sleep))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_ui_prefs(shell: Shared<'_>) -> Result<UiPrefs, String> {
    let shell = Arc::clone(&shell);
    tauri::async_runtime::spawn_blocking(move || shell.prefs.load()).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_ui_prefs(app: tauri::AppHandle, shell: Shared<'_>, prefs: UiPrefs) -> Result<UiPrefs, String> {
    let shell = Arc::clone(&shell);
    tauri::async_runtime::spawn_blocking(move || {
        let saved = shell.prefs.save(prefs);
        // The application icon's neon follows the MAIN APP colour (app_icon.rs).
        crate::app_icon::after_save_off_runtime(&app, &saved);
        // The Easy route keys follow the saved record (global_keys.rs).
        if let (Ok(p), Some(keys)) = (&saved, app.try_state::<crate::global_keys::GlobalKeys>()) {
            keys.rebind(p.easy_route.clone());
        }
        saved
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Whether a tray icon is shown now (chapter 30 §7.4).
#[tauri::command]
pub fn get_tray() -> bool {
    crate::tray_presence::present()
}

/// Quits through the normal exit path, as the tray's Quit does (chapter 30
/// §7.2, §7.5); offered by the page only while there is no tray.
#[tauri::command]
pub fn quit(app: tauri::AppHandle, shell: Shared<'_>) {
    let shell = shell.inner().clone();
    // The exit path waits; the command must not.
    std::thread::spawn(move || shell.leave(&app));
}

/// Whether the shell reads the Easy route keys from the keyboard devices, and which.
#[tauri::command]
pub fn get_global_keys(keys: State<'_, crate::global_keys::GlobalKeys>) -> crate::global_keys::Status {
    keys.status()
}

#[tauri::command]
pub fn get_start_retry(shell: Shared<'_>) -> u8 {
    shell.start_retry()
}

#[tauri::command]
pub fn get_reconnecting(shell: Shared<'_>) -> bool {
    shell.reconnecting()
}

#[cfg(not(windows))]
#[tauri::command]
pub fn get_autostart() -> Result<bool, String> {
    autostart::get(&AutostartEnv::from_process())
}

#[cfg(not(windows))]
#[tauri::command]
pub fn set_autostart(on: bool) -> Answer {
    autostart::set(&AutostartEnv::from_process(), on)
}

/// Windows: the Run key's value (chapter 70 §3.2).
#[cfg(windows)]
#[tauri::command]
pub fn get_autostart() -> Result<bool, String> {
    crate::run_key::get(&crate::run_key::RegistryRun)
}

#[cfg(windows)]
#[tauri::command]
pub fn set_autostart(on: bool) -> Answer {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    crate::run_key::set(&crate::run_key::RegistryRun, &exe.to_string_lossy(), on)
}

/// Whether the pointer is over the top bar's bare surface (chapter 30 §7.15).
/// Fire-and-forget: stores the flag, never fails, does nothing else.
#[tauri::command]
pub fn set_window_move_handle(handle: State<'_, MoveHandle>, over: bool) {
    handle.set(over);
}

/// The window's tiled edges as the shell last saw them (chapter 30 §7.16):
/// all `false` before the first report and on platforms that report none.
#[tauri::command]
pub fn get_window_tiled(state: State<'_, TiledState>) -> Tiled {
    state.get()
}

// ---- forwarded to the engine ------------------------------------------------

#[tauri::command]
pub fn set_gain(shell: Shared<'_>, target: Target, db: f64) -> Answer {
    shell.send(C::SetGain { target, db })
}

#[tauri::command]
pub fn set_mute(shell: Shared<'_>, target: Target, on: bool) -> Answer {
    shell.send(C::SetMute { target, on })
}

#[tauri::command]
pub fn set_solo(shell: Shared<'_>, strip: u32, on: bool) -> Answer {
    shell.send(C::SetSolo { strip, on })
}

#[tauri::command]
pub fn set_route(shell: Shared<'_>, strip: u32, bus: BusId, on: bool) -> Answer {
    shell.send(C::SetRoute { strip, bus, on })
}

#[tauri::command]
pub fn set_gate(shell: Shared<'_>, strip: u32, gate: GateParams) -> Answer {
    shell.send(C::SetGate { strip, gate })
}

#[tauri::command]
pub fn set_comp(shell: Shared<'_>, strip: u32, comp: CompParams) -> Answer {
    shell.send(C::SetComp { strip, comp })
}

#[tauri::command]
pub fn set_eq(shell: Shared<'_>, strip: u32, eq: EqParams) -> Answer {
    shell.send(C::SetEq { strip, eq })
}

#[tauri::command]
pub fn set_limiter(shell: Shared<'_>, bus: BusId, limiter: LimiterParams) -> Answer {
    shell.send(C::SetLimiter { bus, limiter })
}

#[tauri::command]
pub fn set_strip_device(shell: Shared<'_>, strip: u32, device: Option<String>) -> Answer {
    shell.send(C::SetStripDevice { strip, device })
}

#[tauri::command]
pub fn set_bus_target(shell: Shared<'_>, bus: BusId, device: Option<String>) -> Answer {
    shell.send(C::SetBusTarget { bus, device })
}

#[tauri::command]
pub fn set_default_output(shell: Shared<'_>, on: bool) -> Answer {
    shell.send(C::SetDefaultOutput { on })
}

#[tauri::command]
pub fn set_label(shell: Shared<'_>, target: Target, label: String) -> Answer {
    shell.send(C::SetLabel { target, label })
}

#[tauri::command]
pub fn move_stream(shell: Shared<'_>, stream: u32, target: String) -> Answer {
    shell.send(C::MoveStream { stream, target })
}

#[tauri::command]
pub fn release_stream(shell: Shared<'_>, stream: u32) -> Answer {
    shell.send(C::ReleaseStream { stream })
}

#[tauri::command]
pub fn assign_app(shell: Shared<'_>, app: String, kind: StreamKind, target: Option<String>) -> Answer {
    shell.send(C::AssignApp { app, kind, target })
}

#[tauri::command]
pub fn add_strip(shell: Shared<'_>, kind: StripKind, mini: Option<bool>) -> Answer {
    shell.send(C::AddStrip { kind, mini: mini.unwrap_or(false) })
}

#[tauri::command]
pub fn remove_strip(shell: Shared<'_>, strip: u32) -> Answer {
    shell.send(C::RemoveStrip { strip })
}

#[tauri::command]
pub fn reset_strip(shell: Shared<'_>, strip: u32) -> Answer {
    shell.send(C::ResetStrip { strip })
}

#[tauri::command]
pub fn set_rack_order(shell: Shared<'_>, order: RackOrder) -> Answer {
    shell.send(C::SetOrder { order })
}

#[tauri::command]
pub fn add_bus_pair(shell: Shared<'_>) -> Answer {
    shell.send(C::AddBusPair)
}

#[tauri::command]
pub fn remove_bus_pair(shell: Shared<'_>, n: u8) -> Answer {
    shell.send(C::RemoveBusPair { n })
}

#[tauri::command]
pub fn add_bus(shell: Shared<'_>, bus: BusId) -> Answer {
    shell.send(C::AddBus { bus })
}

#[tauri::command]
pub fn remove_bus(shell: Shared<'_>, bus: BusId) -> Answer {
    shell.send(C::RemoveBus { bus })
}

#[tauri::command]
pub fn set_app_gain(shell: Shared<'_>, strip: u32, app: String, db: f64) -> Answer {
    shell.send(C::SetAppGain { strip, app, db })
}

#[tauri::command]
pub fn load_profile(shell: Shared<'_>, name: String) -> Answer {
    shell.send(C::LoadProfile { name })
}

#[tauri::command]
pub fn save_profile_as(shell: Shared<'_>, name: String) -> Answer {
    shell.send(C::SaveProfileAs { name })
}

#[tauri::command]
pub fn new_profile(shell: Shared<'_>, name: String, mini: Option<bool>) -> Answer {
    shell.send(C::NewProfile { name, mini: mini.unwrap_or(false) })
}

#[tauri::command]
pub fn delete_profile(shell: Shared<'_>, name: String) -> Answer {
    shell.send(C::DeleteProfile { name })
}

#[tauri::command]
pub fn rename_profile(shell: Shared<'_>, from: String, to: String) -> Answer {
    shell.send(C::RenameProfile { from, to })
}

#[tauri::command]
pub fn set_mini_mode(shell: Shared<'_>, on: bool) -> Answer {
    shell.send(C::SetMiniMode { on })
}

#[tauri::command]
pub fn restart_engine(shell: Shared<'_>) -> Answer {
    shell.send(C::RestartEngine)
}

#[tauri::command]
pub fn reset_mixer(shell: Shared<'_>) -> Answer {
    shell.send(C::ResetMixer)
}
