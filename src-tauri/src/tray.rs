//! The tray item (chapter 30 §7.4): StatusNotifierItem and DBusMenu spoken
//! directly over D-Bus by `ksni`, with no tray library loaded into the
//! process. The icon goes as pixel data, so a host outside the Flatpak
//! sandbox never has to resolve a path or a theme name.

use std::sync::{Arc, OnceLock};
use std::thread;

use cachyq_protocol::product::{APP, APP_NAME};
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use ksni::{Category, Icon, MenuItem, OfflineReason, Status, ToolTip, Tray};
use tauri::AppHandle;

use crate::app::Shell;
use crate::app_icon::Picture;
use crate::window_policy::on_show_mixer;

struct MixerTray {
    shell: Arc<Shell>,
    app: AppHandle,
    icons: Vec<Icon>,
}

/// The running item, so its icon can follow the MAIN APP colour (`app_icon`).
static RUNNING: OnceLock<Handle<MixerTray>> = OnceLock::new();

/// RGBA pixels as ARGB32 in network byte order.
fn argb_icon(p: &Picture) -> Option<Icon> {
    let side = i32::try_from(p.size).ok()?;
    let data = p.rgba.chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
    Some(Icon { width: side, height: side, data })
}

fn argb_icons(pictures: &[Picture]) -> Vec<Icon> {
    pictures.iter().filter_map(argb_icon).collect()
}

/// Shows `pictures` as the item's icon (the host is told it changed). Nothing
/// before the item runs.
pub fn set_icons(pictures: &[Picture]) {
    if let Some(handle) = RUNNING.get() {
        let icons = argb_icons(pictures);
        handle.update(move |t: &mut MixerTray| t.icons = icons);
    }
}

impl Tray for MixerTray {
    // A left click opens the menu too (the item is a menu).
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        APP.into()
    }

    fn title(&self) -> String {
        APP_NAME.into()
    }

    fn category(&self) -> Category {
        Category::ApplicationStatus
    }

    fn status(&self) -> Status {
        Status::Active
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icons.clone()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip { title: APP_NAME.into(), ..ToolTip::default() }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: "Show mixer".into(),
                activate: Box::new(|t: &mut Self| t.shell.apply(&t.app, on_show_mixer())),
                ..StandardItem::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|t: &mut Self| {
                    // The exit path waits; the tray thread must not.
                    let (shell, app) = (t.shell.clone(), t.app.clone());
                    thread::spawn(move || shell.leave(&app));
                }),
                ..StandardItem::default()
            }
            .into(),
        ]
    }

    fn watcher_online(&self) {
        log::info!("tray: registered with the status notifier watcher");
        crate::tray_presence::set(&self.app, true);
    }

    fn watcher_offline(&self, reason: OfflineReason) -> bool {
        log::info!("tray: no status notifier host ({reason:?}); running without a tray icon until one appears");
        crate::tray_presence::set(&self.app, false);
        // Keep the service, so the icon appears when a host does.
        true
    }
}

/// Starts the tray item on its own thread, showing `pictures`. Without a
/// session bus there is no icon; the application carries on.
pub fn start(shell: Arc<Shell>, app: AppHandle, pictures: &[Picture]) {
    let icons = argb_icons(pictures);
    let in_flatpak = std::env::var("FLATPAK_ID").is_ok_and(|v| !v.is_empty());
    let tray = MixerTray { shell, app: app.clone(), icons };
    // Inside the sandbox only names under the app id may be owned, so the
    // item registers under its connection's unique name instead.
    let spawned = tray.disable_dbus_name(in_flatpak).assume_sni_available(true).spawn();
    match spawned {
        // The service runs on its own thread; the handle is kept to change the icon.
        Ok(handle) => {
            let _ = RUNNING.set(handle);
            crate::tray_presence::started(&app);
        }
        Err(e) => {
            log::info!("tray: not available ({e}); running without a tray icon");
            crate::tray_presence::set(&app, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Probe {
        icons: Vec<Icon>,
    }

    impl Tray for Probe {
        fn id(&self) -> String {
            "cachyq-test-probe".into()
        }
        fn icon_pixmap(&self) -> Vec<Icon> {
            self.icons.clone()
        }
    }

    /// The icon change as "set UI preferences" makes it: from a blocking task
    /// of the commands' async runtime, through a plain thread. Needs a session
    /// bus and shows a tray item for a moment, so it is run by hand:
    /// `cargo test -p cachyq-audio-mixer --lib tray -- --ignored`.
    #[test]
    #[ignore = "needs a session bus; shows a tray item for a moment"]
    fn the_icon_changes_from_a_commands_thread() {
        let handle = Probe { icons: Vec::new() }.disable_dbus_name(true).assume_sni_available(true).spawn().expect("session bus");
        let icon = || Icon { width: 1, height: 1, data: vec![255, 1, 2, 3] };

        // Straight from an async task the library's blocking call panics
        // (what the first build did).
        let direct = handle.clone();
        let crashed = tauri::async_runtime::block_on(tauri::async_runtime::spawn(async move {
            direct.update(|t: &mut Probe| t.icons = vec![]);
        }));
        assert!(crashed.is_err(), "a blocking tray call inside the async runtime panics");

        // The way the shell does it.
        let via = handle.clone();
        let len = tauri::async_runtime::block_on(tauri::async_runtime::spawn_blocking(move || {
            std::thread::scope(|s| s.spawn(|| via.update(|t: &mut Probe| { t.icons = vec![icon()]; t.icons.len() })).join())
        }));
        assert_eq!(len.expect("task ran").expect("thread ran"), Some(1));
        assert_eq!(handle.update(|t: &mut Probe| t.icons.len()), Some(1));
        handle.shutdown().wait();
    }
}
