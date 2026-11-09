//! The tray item (chapter 30 §7.4): StatusNotifierItem and DBusMenu spoken
//! directly over D-Bus by `ksni`, with no tray library loaded into the
//! process. The icon goes as pixel data, so a host outside the Flatpak
//! sandbox never has to resolve a path or a theme name.

use std::sync::Arc;
use std::thread;

use cachyq_protocol::product::{APP, APP_NAME};
use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;
use ksni::{Category, Icon, MenuItem, OfflineReason, Status, ToolTip, Tray};
use tauri::AppHandle;

use crate::app::Shell;
use crate::window_policy::on_show_mixer;

/// The icon sizes sent to the host.
const ICONS: [&[u8]; 2] = [include_bytes!("../icons/32x32.png"), include_bytes!("../icons/64x64.png")];

struct MixerTray {
    shell: Arc<Shell>,
    app: AppHandle,
    icons: Vec<Icon>,
}

/// RGBA pixels as ARGB32 in network byte order.
fn argb_icon(png: &[u8]) -> Option<Icon> {
    let image = tauri::image::Image::from_bytes(png).ok()?;
    let data = image.rgba().chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
    Some(Icon { width: i32::try_from(image.width()).ok()?, height: i32::try_from(image.height()).ok()?, data })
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
    }

    fn watcher_offline(&self, reason: OfflineReason) -> bool {
        log::info!("tray: no status notifier host ({reason:?}); running without a tray icon until one appears");
        // Keep the service, so the icon appears when a host does.
        true
    }
}

/// Starts the tray item on its own thread. Without a session bus there is no
/// icon; the application carries on.
pub fn start(shell: Arc<Shell>, app: AppHandle) {
    let icons = ICONS.iter().filter_map(|png| argb_icon(png)).collect();
    let in_flatpak = std::env::var("FLATPAK_ID").is_ok_and(|v| !v.is_empty());
    let tray = MixerTray { shell, app, icons };
    // Inside the sandbox only names under the app id may be owned, so the
    // item registers under its connection's unique name instead.
    let spawned = tray.disable_dbus_name(in_flatpak).assume_sni_available(true).spawn();
    match spawned {
        // The service runs on its own thread whether or not the handle is kept.
        Ok(_handle) => {}
        Err(e) => log::info!("tray: not available ({e}); running without a tray icon"),
    }
}
