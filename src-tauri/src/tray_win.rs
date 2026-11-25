//! The tray item on Windows (chapter 70 §3.1): Tauri's own tray, whose
//! Windows implementation uses the notification area's system interface and
//! loads no GPL library. The same two menu items as on Linux, the tooltip,
//! and the icon recoloured with the MAIN APP colour.
//!
//! Explorer restarts: the notification area forgets every icon when Explorer
//! does, and the item has to add itself again when Windows announces that the
//! taskbar was created. Tauri's tray library registers the `TaskbarCreated`
//! message and re-adds the icon itself (its published source,
//! `platform_impl/windows`), so nothing is done here; the check is on a real
//! Windows by restarting Explorer.

use std::sync::{Arc, OnceLock};
use std::thread;

use cachyq_protocol::product::APP_NAME;
use tauri::image::Image;
use tauri::menu::{Menu, MenuEvent, MenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::AppHandle;

use crate::app::Shell;
use crate::app_icon::{pick_tray_size, Picture, TRAY_SIZES};
use crate::window_policy::on_show_mixer;

const TRAY_ID: &str = "main";
const SHOW: &str = "show";
const QUIT: &str = "quit";

/// The running item, so its icon can follow the MAIN APP colour (`app_icon`).
static RUNNING: OnceLock<TrayIcon> = OnceLock::new();

/// The picture for this system's notification-area size, from those offered.
fn choose(pictures: &[Picture]) -> Option<Image<'static>> {
    let sizes: Vec<u32> = pictures.iter().map(|p| p.size).collect();
    let want = pick_tray_size(crate::win::small_icon_metric(), &sizes).or_else(|| TRAY_SIZES.first().copied())?;
    let p = pictures.iter().find(|p| p.size == want)?;
    Some(Image::new_owned(p.rgba.clone(), p.size, p.size))
}

/// Shows `pictures` as the item's icon. Nothing before the item runs.
pub fn set_icons(pictures: &[Picture]) {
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
