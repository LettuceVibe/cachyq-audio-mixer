//! The Windows parts of the shell (chapter 70 §3, §4.3): logging to a file,
//! the console, the window's settings, the exit paths and the notification.
//! Compiled on Windows only; the decisions they carry out are in
//! `session_events`, `window_geometry`, `log_file` and `notices`, which the
//! unit tests drive on any platform.

use std::fs::OpenOptions;
use std::os::windows::io::IntoRawHandle;
use std::sync::{Arc, Mutex, OnceLock};

use cachyq_protocol::product::{APP, APP_NAME};
use tauri::{AppHandle, Emitter, Manager, Size, WebviewWindow, Window, WindowEvent};
use windows::core::BOOL;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Console::{
    AttachConsole, GetConsoleWindow, SetConsoleCtrlHandler, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
    STD_OUTPUT_HANDLE,
};
use windows::Win32::UI::Shell::{
    DefSubclassProc, SetWindowSubclass, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, LoadIconW, IDI_APPLICATION, SM_CXSMICON, WM_SETTINGCHANGE, GetWindowRect};

use crate::app::Shell;
use crate::log_file::{self, Tee, TeeWriter};
use crate::session_events::{console_event_leaves, on_window_message, Reply};
use crate::tiled::{snapped_edges, Rect, TiledState, EVENT_WINDOW_TILED};
use crate::window_geometry::MaximiseWatch;
use crate::MAIN_WINDOW;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- the console and the log --------------------------------------------------

/// A program started from the Start menu has no console. Started from one,
/// the shell (a Windows-subsystem program) attaches to its parent's console
/// and points its standard handles at it, so the log can go to standard
/// error as well and Ctrl-C reaches it (chapter 70 §4.3, §3.4). True when it
/// has a console now.
fn attach_parent_console() -> bool {
    // SAFETY: plain calls; the console output file is opened by name and its
    // handle is handed over to the process's standard handles for good.
    unsafe {
        if !GetConsoleWindow().is_invalid() {
            return true;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            return false;
        }
        if let Ok(out) = OpenOptions::new().write(true).open("CONOUT$") {
            let handle = HANDLE(out.into_raw_handle());
            let _ = SetStdHandle(STD_OUTPUT_HANDLE, handle);
            let _ = SetStdHandle(STD_ERROR_HANDLE, handle);
        }
        true
    }
}

/// Logging for the Windows shell: one file per launch in the logs folder,
/// five kept, filtered by `RUST_LOG` (default `info`), and standard error
/// too when started from a console. A plain second launch writes no file, so
/// it does not rotate the running instance's log away (`log_file::writes_file`).
pub fn init_logging(restarted: bool) {
    let console = attach_parent_console();
    let mut builder = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    if log_file::writes_file(crate::restart::claim_owned(), restarted) {
        let opened = log_file::local_app_data()
            .map(|base| log_file::logs_dir_under(&base))
            .ok_or_else(|| "the Local AppData folder cannot be found".to_string())
            .and_then(|dir| log_file::open_launch_log(&dir, APP, log_file::KEEP).map_err(|e| format!("{}: {e}", dir.display())));
        match opened {
            Ok(file) => {
                builder.target(env_logger::Target::Pipe(Box::new(TeeWriter(Arc::new(Tee::new(file, console))))));
                builder.write_style(env_logger::WriteStyle::Never);
            }
            // Without a file the log goes to standard error, if there is one.
            Err(e) => eprintln!("{APP}: cannot open the log file ({e})"),
        }
    }
    builder.init();
}

// ---- the window ---------------------------------------------------------------

/// The window's Windows settings (chapter 70 §3.5), before it is first shown:
/// no system shadow or border (or a frame floats 6 px outside the mixer), and
/// a transparent web view background, so nothing paints the margin.
pub fn setup_window(app: &tauri::App) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        log::warn!("window: no main window to set up");
        return;
    };
    if let Err(e) = window.set_shadow(false) {
        log::warn!("window: cannot switch the shadow off: {e}");
    }
    if let Err(e) = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0))) {
        log::warn!("window: cannot make the web view background transparent: {e}");
    }
}

static MAXIMISE: Mutex<MaximiseWatch> = Mutex::new(MaximiseWatch::new());

/// Tauri's window events: leaving maximise restores 808 × 428 logical px
/// (chapter 70 §3.5), once per transition, and a snapped window is told to the
/// page as tiled on every edge, as on Linux, so that it has no margin.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if !matches!(event, WindowEvent::Resized(_) | WindowEvent::Moved(_)) || window.label() != MAIN_WINDOW {
        return;
    }
    let Ok(maximized) = window.is_maximized() else { return };
    if matches!(event, WindowEvent::Resized(_)) {
        let restore = lock(&MAXIMISE).on_state(maximized);
        if let Some((w, h)) = restore {
            if let Err(e) = window.set_size(Size::Logical(tauri::LogicalSize::new(f64::from(w), f64::from(h)))) {
                log::warn!("window: cannot restore the default size: {e}");
            }
        }
    }
    report_tiled(window, maximized);
}

/// The window's rectangle and the work area of its monitor, in screen pixels.
fn rects(window: &Window) -> Option<(Rect, Rect)> {
    let hwnd = window.hwnd().ok()?;
    // SAFETY: plain queries on the window's own handle; the out-structures
    // are local and `cbSize` is set before the call that needs it.
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let w = info.rcWork;
        Some((Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, Rect { left: w.left, top: w.top, right: w.right, bottom: w.bottom }))
    }
}

/// Keeps the tiled flags for the window's shape and tells the page when they
/// change (chapter 30 §7.16).
fn report_tiled(window: &Window, maximized: bool) {
    let Some((win, work)) = rects(window) else { return };
    let tiled = snapped_edges(win, work, maximized);
    // The shape the decision was made on, once for each (debug level).
    static LAST_SHAPE: Mutex<Option<(Rect, Rect, bool)>> = Mutex::new(None);
    {
        let mut last = lock(&LAST_SHAPE);
        if *last != Some((win, work, maximized)) {
            *last = Some((win, work, maximized));
            log::debug!("window shape: {win:?} in work area {work:?}, maximised {maximized}: {}", tiled.log_line());
        }
    }
    let Some(state) = window.app_handle().try_state::<TiledState>() else { return };
    if state.update(tiled) {
        log::debug!("{}", tiled.log_line());
        if let Err(e) = window.app_handle().emit(EVENT_WINDOW_TILED, tiled) {
            log::warn!("window tiled: cannot tell the page ({e})");
        }
    }
}

/// The notification area's icon size for this system: the small-icon metric
/// (16, 20, 24, 32 or 48 at 100, 125, 150, 200 and 300 % scaling).
pub fn small_icon_metric() -> i32 {
    // SAFETY: a plain query.
    unsafe { GetSystemMetrics(SM_CXSMICON) }
}

// ---- the exit paths -----------------------------------------------------------

struct Exit {
    shell: Arc<Shell>,
    app: AppHandle,
}

static EXIT: OnceLock<Exit> = OnceLock::new();

/// `WM_SETTINGCHANGE` announcing a colour theme change names "ImmersiveColorSet".
fn setting_is_theme(lparam: LPARAM) -> bool {
    if lparam.0 == 0 {
        return false;
    }
    // SAFETY: for this message `lparam` is a pointer to a NUL-ended wide string
    // (or zero, handled above); at most 32 units are read from it.
    let name: Vec<u16> = unsafe { (0..32).map(|i| *(lparam.0 as *const u16).add(i)).take_while(|&c| c != 0).collect() };
    String::from_utf16_lossy(&name) == "ImmersiveColorSet"
}

/// Window procedure of the subclass on the main window: answers Windows'
/// end-of-session query and runs the exit path on the end-of-session message.
unsafe extern "system" fn session_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    // The taskbar's light or dark theme changed: the tray symbol is redrawn.
    if msg == WM_SETTINGCHANGE && setting_is_theme(lparam) {
        crate::tray::refresh();
    }
    let reply = on_window_message(msg, wparam.0);
    if reply != Reply::PassOn {
        log::debug!("session message {msg:#x} (wparam {}): {reply:?}", wparam.0);
    }
    match reply {
        Reply::PassOn => DefSubclassProc(hwnd, msg, wparam, lparam),
        Reply::Answer(v) => LRESULT(v),
        Reply::LeaveThenAnswer(v) => {
            if let Some(exit) = EXIT.get() {
                log::info!("the Windows session is ending: quitting");
                // Windows allows a few seconds for this, more than the exit
                // path's 2 s cap, and the process may end as soon as this
                // returns, so it runs here rather than on another thread.
                exit.shell.leave(&exit.app);
            }
            LRESULT(v)
        }
    }
}

/// A console control event: Ctrl-C, Ctrl-Break or closing the console leave
/// through the exit path (chapter 70 §3.4). Runs on a thread Windows starts;
/// for "close" the system ends the process when this returns, so it waits.
unsafe extern "system" fn console_proc(event: u32) -> BOOL {
    if !console_event_leaves(event) {
        return BOOL(0);
    }
    if let Some(exit) = EXIT.get() {
        log::info!("console control event {event}: quitting");
        exit.shell.leave(&exit.app);
    }
    BOOL(1)
}

/// Installs both exit paths. The window's subclass must be set from the
/// thread that owns the window, which is where Tauri's setup runs.
pub fn install_exit_paths(app: &AppHandle, shell: Arc<Shell>) {
    let _ = EXIT.set(Exit { shell, app: app.clone() });
    match app.get_webview_window(MAIN_WINDOW).map(|w| w.hwnd()) {
        Some(Ok(hwnd)) => {
            // SAFETY: the procedure is a plain function and uses no reference data.
            let ok = unsafe { SetWindowSubclass(hwnd, Some(session_proc), 1, 0) };
            if !ok.as_bool() {
                log::warn!("exit: cannot watch for the end of the Windows session");
            }
        }
        _ => log::warn!("exit: no window to watch for the end of the Windows session"),
    }
    // SAFETY: the handler is a plain function.
    if let Err(e) = unsafe { SetConsoleCtrlHandler(Some(console_proc), true) } {
        log::warn!("exit: cannot catch console control events: {e}");
    }
}

// ---- notifications --------------------------------------------------------------

/// Identifies the notification's own (hidden) icon among the window's.
const TOAST_ID: u32 = 0xC0DE;

fn put(dst: &mut [u16], text: &str) {
    let n = dst.len() - 1;
    let mut i = 0;
    for unit in text.encode_utf16().take(n) {
        dst[i] = unit;
        i += 1;
    }
    dst[i] = 0;
}

/// How long the notification's icon stays in the notification area. A
/// balloon belongs to its icon and goes with it, so the icon outlives the
/// time Windows shows the toast.
const TOAST_ICON_LIFE: std::time::Duration = std::time::Duration::from_secs(20);

fn toast_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: TOAST_ID, ..Default::default() }
}

/// Shows one Windows notification: a balloon from a short-lived
/// notification-area icon of the main window, which Windows 10 and 11
/// present as a toast. The icon is removed after `TOAST_ICON_LIFE` (and at
/// exit). A balloon from a hidden icon showed nothing on Windows 11, so the
/// icon is visible while it lasts.
pub fn toast(window: &WebviewWindow, text: &str) {
    let Ok(hwnd) = window.hwnd() else {
        log::warn!("notification: no window to show it from: {text}");
        return;
    };
    // SAFETY: a plain query for the stock application icon.
    let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default();
    let mut data = NOTIFYICONDATAW { uFlags: NIF_ICON | NIF_INFO, hIcon: icon, dwInfoFlags: NIIF_INFO, ..toast_data(hwnd) };
    put(&mut data.szInfoTitle, APP_NAME);
    put(&mut data.szInfo, text);
    // SAFETY: `data` is fully initialised and outlives both calls.
    unsafe {
        if !Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() && !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
            log::warn!("notification: Windows did not take it: {text}");
            return;
        }
    }
    log::info!("notification shown: {text}");
    let raw = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("cachyq-toast-icon".into()).spawn(move || {
        std::thread::sleep(TOAST_ICON_LIFE);
        let data = toast_data(HWND(raw as *mut _));
        // SAFETY: `data` is fully initialised.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
    });
}

/// Removes the notification's icon at exit.
pub fn remove_toast_icon(app: &AppHandle) {
    let Some(Ok(hwnd)) = app.get_webview_window(MAIN_WINDOW).map(|w| w.hwnd()) else { return };
    let data = toast_data(hwnd);
    // SAFETY: `data` is fully initialised.
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
}

