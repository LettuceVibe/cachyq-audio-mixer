//! The desktop shell: hosts the interface in a Tauri window, owns the engine
//! handle, forwards commands and events, and handles the tray, autostart, the
//! single-instance rule, signals and exit (chapter 30 §7).
//!
//! The rules live in small modules that the unit tests drive (group S and the
//! shell's share of group F); `app`, `commands`, `tray` and `run` connect
//! them to Tauri and the engine.

pub mod app_icon;
pub mod autostart;
pub mod cursor_hold;
pub mod edge_band;
pub mod edge_resize;
pub mod exit;
#[cfg(target_os = "linux")]
pub mod global_keys;
#[cfg(not(target_os = "linux"))]
#[path = "global_keys_none.rs"]
pub mod global_keys;
pub mod log_file;
pub mod move_handle;
#[cfg(target_os = "linux")]
pub mod nvidia;
pub mod notices;
pub mod prefs;
pub mod pump;
pub mod restart;
pub mod run_key;
pub mod session_events;
pub mod state_cell;
pub mod tray_presence;
pub mod supervisor;
pub mod tiled;
pub mod webview_band;
pub mod window_geometry;
pub mod window_policy;

mod app;
mod commands;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(windows)]
#[path = "tray_win.rs"]
mod tray;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
use std::path::Path;
use std::sync::Arc;

use cachyq_protocol::product::APP;
use tauri::{Manager, RunEvent, WindowEvent};

use crate::app::Shell;
use crate::move_handle::MoveHandle;
use crate::prefs::PrefsFile;
use crate::tiled::TiledState;
use crate::window_policy::{on_close_request, on_second_launch, on_start, wants_minimized};

/// The error text of a command when no engine can take it.
pub const ENGINE_UNAVAILABLE: &str = "engine unavailable";
/// The error text of "get state" when no snapshot arrived in time.
pub const ENGINE_NOT_READY: &str = "engine not ready";
/// The label of the one window (`tauri.conf.json`).
pub const MAIN_WINDOW: &str = "main";

/// Starts the application.
pub fn run() {
    #[cfg(target_os = "linux")]
    init_linux_logging();
    #[cfg(windows)]
    win::init_logging(restart::is_marked(std::env::var_os(restart::marker_name()).as_deref()));

    let config_dir = match cachyq_engine::persist::env_config_dir() {
        Ok(dir) => dir,
        Err(e) => {
            #[cfg(not(windows))]
            eprintln!("{APP}: cannot find the configuration directory ({e}); set HOME or XDG_CONFIG_HOME");
            #[cfg(windows)]
            log::error!("{APP}: cannot find the configuration directory ({e})");
            std::process::exit(1);
        }
    };

    let args: Vec<String> = std::env::args().collect();
    let hidden = wants_minimized(&args);

    // A process the shell re-executed after a stuck engine (chapter 30
    // §7.17) first waits for the replaced process's single-instance claim to
    // go (§7.8), then applies the rule as usual.
    let marked = restart::is_marked(std::env::var_os(restart::marker_name()).as_deref());
    if marked {
        let free = restart::wait_for_claim(restart::claim_owned, std::thread::sleep);
        log::info!("restarted after a stuck engine; the old instance's claim is {}", if free { "gone" } else { "still held after 2 s" });
    }

    // The window-move flag (chapter 30 §7.15): set by the command, read by the
    // Linux press handler.
    let move_handle = MoveHandle::default();
    // The window's tiled edges (chapter 30 §7.16): kept by the Linux watcher,
    // answered by "get window tiled".
    let tiled = TiledState::default();

    let built = tauri::Builder::default()
        // First, so a second launch hands over its arguments and leaves
        // before an engine exists (chapter 30 §7.8).
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if let Some(shell) = app.try_state::<Arc<Shell>>() {
                shell.apply(app, on_second_launch(&argv));
            }
        }))
        .invoke_handler(tauri::generate_handler![
            cursor_hold::note_cursor,
            cursor_hold::clip_cursor,
            cursor_hold::unclip_cursor,
            cursor_hold::restore_cursor,
            commands::get_state,
            commands::get_ui_prefs,
            commands::set_ui_prefs,
            commands::get_start_retry,
            commands::get_reconnecting,
            commands::get_autostart,
            commands::set_autostart,
            commands::set_window_move_handle,
            commands::get_window_tiled,
            commands::get_global_keys,
            commands::get_tray,
            commands::quit,
            commands::set_gain,
            commands::set_mute,
            commands::set_solo,
            commands::set_route,
            commands::set_gate,
            commands::set_comp,
            commands::set_eq,
            commands::set_limiter,
            commands::set_strip_device,
            commands::set_bus_target,
            commands::set_default_output,
            commands::set_label,
            commands::move_stream,
            commands::release_stream,
            commands::assign_app,
            commands::add_strip,
            commands::remove_strip,
            commands::reset_strip,
            commands::set_rack_order,
            commands::add_bus_pair,
            commands::remove_bus_pair,
            commands::add_bus,
            commands::remove_bus,
            commands::set_app_gain,
            commands::load_profile,
            commands::save_profile_as,
            commands::new_profile,
            commands::delete_profile,
            commands::rename_profile,
            commands::set_mini_mode,
            commands::restart_engine,
            commands::reset_mixer,
        ])
        .on_window_event(|window, event| {
            #[cfg(windows)]
            win::on_window_event(window, event);
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Closing hides to the tray, or minimises with no tray; the
                // engine and devices stay.
                api.prevent_close();
                if let Some(shell) = window.app_handle().try_state::<Arc<Shell>>() {
                    shell.apply(window.app_handle(), on_close_request(tray_presence::present()));
                }
            }
        })
        .manage(move_handle.clone())
        .manage(tiled.clone())
        .setup(move |app| {
            let handle = app.handle().clone();
            #[cfg(target_os = "linux")]
            connect_press_handlers(app, move_handle, tiled.clone());
            #[cfg(target_os = "linux")]
            connect_tiled_watcher(app, tiled);
            #[cfg(windows)]
            win::setup_window(app);
            let shell = app::start(&handle, PrefsFile::at(config_dir), hidden, marked);
            app.manage(shell.clone());
            shell.apply(&handle, on_start(&args));
            // The icon's neon in the saved MAIN APP colour, from the first frame.
            app_icon::start(&handle, shell.prefs.load().theme.main_color.as_deref());
            tray::start(shell.clone(), handle.clone(), &app_icon::tray_pictures(&app_icon::applied()));
            // The Easy route keys system-wide, read from the keyboard devices.
            app.manage(global_keys::GlobalKeys::start(handle.clone(), shell.prefs.load().easy_route));
            #[cfg(target_os = "linux")]
            signals::start(shell, handle);
            #[cfg(windows)]
            win::install_exit_paths(&handle, shell);
            Ok(())
        })
        .build(tauri::generate_context!());

    let app = match built {
        Ok(app) => app,
        Err(e) => {
            log::error!("cannot start the window: {e}");
            std::process::exit(1);
        }
    };
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            if let Some(shell) = handle.try_state::<Arc<Shell>>() {
                shell.on_process_exit();
                #[cfg(windows)]
                shell.remove_notice_icon(handle);
                #[cfg(windows)]
                tray::remove();
            }
        }
    });
}

/// Linux logging: standard error, filtered by `RUST_LOG`, and the NVIDIA
/// web-view settings that must be in the environment before any thread or the
/// toolkit exists (chapter 30 §7.11, §7.1).
#[cfg(target_os = "linux")]
fn init_linux_logging() {
    let nvidia_env = nvidia::env_overrides(|name| std::env::var_os(name).map(|v| v.to_string_lossy().into_owned()), Path::new("/"));
    for (name, value) in &nvidia_env {
        std::env::set_var(name, value);
    }

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    if !nvidia_env.is_empty() {
        let set: Vec<String> = nvidia_env.iter().map(|(name, value)| format!("{name}={value}")).collect();
        log::info!("NVIDIA GPU found: {}", set.join(" "));
    }
}

/// Connects the margin-resize and window-move press handlers to the main
/// window's web view (chapter 30 §7.20, §7.15). They run on the toolkit's
/// main thread, and since the window exists but has not been shown, before
/// the first press can happen.
#[cfg(target_os = "linux")]
fn connect_press_handlers(app: &tauri::App, handle: MoveHandle, tiled: TiledState) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        log::warn!("window move and resize: no main window, the page's own requests do them");
        return;
    };
    let connected = window.with_webview(move |webview| {
        // Before any handler of the shell's own: Tauri's resize band on the
        // web view goes (chapter 30 §7.21), or it would take every event
        // within 5 × the scale factor of an edge before the shell or the page.
        crate::webview_band::disconnect(&webview.inner());
        // The margin's resize first (chapter 30 §7.20): it is decided by the
        // press's position alone, whatever the move-handle flag says.
        crate::edge_resize::connect(&webview.inner(), tiled);
        log::debug!("window resize: press handler connected");
        crate::move_handle::connect(&webview.inner(), handle);
        log::debug!("window move: press handler connected");
    });
    if let Err(e) = connected {
        log::warn!("window move and resize: cannot reach the web view ({e}); the page's own requests do them");
    }
}

/// Connects the tiled watcher to the main window's GTK top-level (chapter 30
/// §7.16), on the toolkit's main thread and before the window is first shown.
#[cfg(target_os = "linux")]
fn connect_tiled_watcher(app: &tauri::App, state: TiledState) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        log::warn!("window tiled: no main window, the margin stays on every edge");
        return;
    };
    match window.gtk_window() {
        Ok(top) => crate::tiled::connect(&top, state, app.handle().clone()),
        Err(e) => log::warn!("window tiled: cannot reach the top-level ({e}); the margin stays on every edge"),
    }
}

#[cfg(target_os = "linux")]
mod signals {
    //! SIGTERM, SIGINT and SIGHUP leave through the normal exit path
    //! (chapter 30 §7.9) instead of ending the process at once.

    use std::sync::Arc;
    use std::thread;

    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    use signal_hook::iterator::Signals;
    use tauri::AppHandle;

    use crate::app::Shell;

    pub fn start(shell: Arc<Shell>, app: AppHandle) {
        let mut signals = match Signals::new([SIGTERM, SIGINT, SIGHUP]) {
            Ok(s) => s,
            Err(e) => {
                log::error!("cannot catch termination signals: {e}");
                return;
            }
        };
        let started = thread::Builder::new().name("cachyq-signals".into()).spawn(move || {
            if let Some(sig) = signals.forever().next() {
                log::info!("signal {sig}: quitting");
                shell.leave(&app);
            }
        });
        if let Err(e) = started {
            log::error!("cannot start the signal thread: {e}");
        }
    }
}
