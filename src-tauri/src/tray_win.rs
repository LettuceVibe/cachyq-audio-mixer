//! The tray item on Windows (chapter 70 §3.1): Tauri's own tray, whose
//! Windows implementation uses the notification area's system interface and
//! loads no GPL library. The same two menu items as on Linux, the tooltip,
//! and the icon as a single-colour symbol in the MAIN APP colour, which is black
//! (light taskbar) or white (dark taskbar) while none is chosen, and is drawn
//! black or white where the colour would disappear against the taskbar
//! (`tray_ink_rgb`).
//!
//! Explorer restarts: the notification area forgets every icon when Explorer
//! does, and the item has to add itself again when Windows announces that the
//! taskbar was created. Tauri's tray library registers the `TaskbarCreated`
//! message and re-adds the icon itself (its published source,
//! `platform_impl/windows`), so nothing is done here; the check is on a real
//! Windows by restarting Explorer.

use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use cachyq_protocol::product::APP_NAME;
use tauri::image::Image;
use tauri::menu::{Menu, MenuEvent, MenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager};

use crate::app::Shell;
use crate::app_icon::{pick_tray_size, tray_ink, tray_ink_rgb, Picture, MAIN_DEFAULT, TRAY_SIZES};
use crate::window_policy::on_show_mixer;

const TRAY_ID: &str = "main";
const SHOW: &str = "show";
const QUIT: &str = "quit";

/// The running item, so its icon can follow the MAIN APP colour (`app_icon`).
static RUNNING: OnceLock<TrayIcon> = OnceLock::new();

/// The MAIN APP colour in force, set before the pictures are.
static COLOUR: Mutex<String> = Mutex::new(String::new());

/// Keeps the MAIN APP colour the icons are drawn in.
pub fn set_colour(colour: &str) {
    if let Ok(mut c) = COLOUR.lock() {
        *c = colour.to_string();
    }
}

/// The ink for the taskbar's theme and the colour in force.
fn ink() -> [u8; 3] {
    let colour = COLOUR.lock().map(|c| c.clone()).unwrap_or_default();
    let colour = if colour.is_empty() { MAIN_DEFAULT.to_string() } else { colour };
    tray_ink_rgb(&colour, system_uses_light_theme())
}

/// The pictures last given, so the icon can be redrawn when the taskbar's
/// theme changes.
static LAST: Mutex<Vec<Picture>> = Mutex::new(Vec::new());

/// `SystemUsesLightTheme`: 0 when the taskbar is dark, 1 when it is light.
fn system_uses_light_theme() -> Option<u32> {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ};
    // SAFETY: plain registry calls on a key opened here and closed here; the
    // value is read into a four-byte buffer whose length is passed.
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), None, KEY_READ, &mut key).is_err() {
            return None;
        }
        let mut value = 0u32;
        let mut bytes = 4u32;
        let code = RegQueryValueExW(key, w!("SystemUsesLightTheme"), None, None, Some((&mut value as *mut u32).cast()), Some(&mut bytes));
        let _ = RegCloseKey(key);
        if code.is_ok() && bytes == 4 {
            Some(value)
        } else {
            None
        }
    }
}

/// The window's icon (the taskbar button, Alt-Tab), as the same black or
/// white symbol as the tray's, and the handle that draws it again.
static WINDOW: Mutex<Option<(AppHandle, Picture)>> = Mutex::new(None);

/// Sets the window's icon from `p`, in the symbol's colour for this taskbar.
pub fn set_window_icon(app: &AppHandle, p: &Picture) {
    if let Ok(mut held) = WINDOW.lock() {
        *held = Some((app.clone(), p.clone()));
    }
    draw_window_icon();
}

fn draw_window_icon() {
    let Some((app, p)) = WINDOW.lock().ok().and_then(|g| g.clone()) else { return };
    let image = Image::new_owned(tray_ink(&p.rgba, ink()), p.size, p.size);
    if let Some(window) = app.get_webview_window(crate::MAIN_WINDOW) {
        if let Err(e) = window.set_icon(image) {
            log::warn!("app icon: cannot set the window's icon: {e}");
        }
    }
}

/// Draws the tray icon and the window's icon again after the taskbar's light
/// or dark theme changed.
pub fn refresh() {
    let pictures = LAST.lock().map(|g| g.clone()).unwrap_or_default();
    if !pictures.is_empty() {
        set_icons(&pictures);
    }
    draw_window_icon();
}

/// The picture for this system's notification-area size, from those offered,
/// as a black or white symbol.
fn choose(pictures: &[Picture]) -> Option<Image<'static>> {
    let sizes: Vec<u32> = pictures.iter().map(|p| p.size).collect();
    let want = pick_tray_size(crate::win::small_icon_metric(), &sizes).or_else(|| TRAY_SIZES.first().copied())?;
    let p = pictures.iter().find(|p| p.size == want)?;
    Some(Image::new_owned(tray_ink(&p.rgba, ink()), p.size, p.size))
}

/// Shows `pictures` as the item's icon. Nothing before the item runs.
pub fn set_icons(pictures: &[Picture]) {
    if let Ok(mut last) = LAST.lock() {
        *last = pictures.to_vec();
    }
    let (Some(tray), Some(image)) = (RUNNING.get(), choose(pictures)) else { return };
    if let Err(e) = tray.set_icon(Some(image)) {
        log::warn!("tray: cannot change the icon: {e}");
    }
}

/// Takes the icon out of the notification area. The item lives in a static,
/// which is never dropped, so without this a quit leaves a ghost icon until
/// the pointer passes over it.
pub fn remove() {
    if let Some(tray) = RUNNING.get() {
        if let Err(e) = tray.set_visible(false) {
            log::warn!("tray: cannot remove the icon: {e}");
        }
    }
}

/// Starts the tray item. A tray that cannot be made leaves the application
/// running without an icon, with one log line.
pub fn start(shell: Arc<Shell>, app: AppHandle, pictures: &[Picture]) {
    let built = (|| -> tauri::Result<TrayIcon> {
        let show = MenuItem::with_id(&app, SHOW, "Show mixer", true, None::<&str>)?;
        let quit = MenuItem::with_id(&app, QUIT, "Quit", true, None::<&str>)?;
        let menu = Menu::with_items(&app, &[&show, &quit])?;
        let mut builder = TrayIconBuilder::with_id(TRAY_ID)
            .tooltip(APP_NAME)
            .menu(&menu)
            // Left and right click both open the menu, as on Linux.
            .show_menu_on_left_click(true)
            .on_menu_event(move |app: &AppHandle, event: MenuEvent| match event.id().as_ref() {
                SHOW => shell.apply(app, on_show_mixer()),
                QUIT => {
                    // The exit path waits; the menu callback must not.
                    let (shell, app) = (shell.clone(), app.clone());
                    thread::spawn(move || shell.leave(&app));
                }
                _ => {}
            });
        if let Some(image) = choose(pictures) {
            builder = builder.icon(image);
        }
        builder.build(&app)
    })();
    match built {
        Ok(tray) => {
            let _ = RUNNING.set(tray);
        }
        Err(e) => log::warn!("tray: not available ({e}); running without a tray icon"),
    }
}
