//! The application icon (owner request, 2026-11-11: "make an application icon
//! and make it's neon change with the MAIN APP coloring"): the owner's neon
//! palm, whose neon takes the MAIN APP colour wherever the shell hands the
//! icon over at run time (the tray item's pixels and the window's icon). The
//! installed icons (`icons/NxN.png`, the menu and, on Wayland, the task bar)
//! are files fixed at install time, drawn in the stock colour by
//! `scripts/make-app-icons.py`; a desktop reads them itself, so they cannot
//! follow a colour chosen later.
//!
//! The rule is the palm pack's own: the artwork's red is the whole glow, its
//! blue the brighter half and its green only the white-hot cores, and each
//! output channel blends them by that channel's strength in the colour
//! scaled to full. So the tubes take the colour's hue and saturation, the
//! cores stay white and black stays black. The dim does not reach the icon.

use std::sync::{Mutex, OnceLock};

use cachyq_protocol::UiPrefs;
use tauri::AppHandle;
#[cfg(not(windows))]
use tauri::Manager;

use crate::prefs::clean_colour;
#[cfg(not(windows))]
use crate::MAIN_WINDOW;

/// The stock MAIN APP colour (`MAIN_DEFAULT` in `src/lib/utils/mainColor.ts`;
/// the installed icons are drawn in it).
pub const MAIN_DEFAULT: &str = "#3B3D3C";

/// Blue's strength next to red in the artwork's own pink `#FF008C`.
const KNOT: f64 = 140.0 / 255.0;

/// The artwork in its own pink at each size the shell hands over.
const SOURCES: [(u32, &[u8]); 8] = [
    (16, include_bytes!("../icons/palm/16x16.png")),
    (20, include_bytes!("../icons/palm/20x20.png")),
    (24, include_bytes!("../icons/palm/24x24.png")),
    (32, include_bytes!("../icons/palm/32x32.png")),
    (48, include_bytes!("../icons/palm/48x48.png")),
    (64, include_bytes!("../icons/palm/64x64.png")),
    (128, include_bytes!("../icons/palm/128x128.png")),
    (256, include_bytes!("../icons/palm/256x256.png")),
];
/// The sizes the Linux tray item offers its host, which picks one.
pub const LINUX_TRAY_SIZES: [u32; 5] = [16, 24, 32, 48, 64];
/// The Windows notification area's sizes at 100, 125, 150, 200 and 300 %
/// scaling (chapter 70 §3.1).
pub const WINDOWS_TRAY_SIZES: [u32; 5] = [16, 20, 24, 32, 48];
/// The sizes this platform's tray item uses.
pub const TRAY_SIZES: [u32; 5] = if cfg!(windows) { WINDOWS_TRAY_SIZES } else { LINUX_TRAY_SIZES };
/// The tray size that fits a notification area whose small-icon metric is
/// `metric` px: the offered size equal to it, else the nearest one (a metric
/// between two sizes takes the larger, which the system scales down).
pub fn pick_tray_size(metric: i32, sizes: &[u32]) -> Option<u32> {
    let want = u32::try_from(metric).ok().filter(|m| *m > 0)?;
    sizes
        .iter()
        .copied()
        .min_by_key(|s| (s.abs_diff(want), u32::MAX - *s))
}

/// The window's icon.
const WINDOW_SIZE: u32 = 256;

/// One square picture, RGBA.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub size: u32,
    pub rgba: Vec<u8>,
}

/// The colour the icon shows for a theme's `mainColor`: the one set, else the
/// stock one.
pub fn colour_in_force(main_color: Option<&str>) -> String {
    main_color.and_then(clean_colour).unwrap_or_else(|| MAIN_DEFAULT.to_string())
}

/// The 3 × 3 blend for `colour` (`#RRGGBB`): rows are the output's red, green
/// and blue, columns the weights of the artwork's red, green and blue. Black,
/// which has no hue, is treated as grey (a white neon).
pub fn neon_matrix(colour: &str) -> [[f64; 3]; 3] {
    let hex = clean_colour(colour).unwrap_or_else(|| MAIN_DEFAULT.to_string());
    let byte = |i: usize| f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0)) / 255.0;
    let mut c = [byte(1), byte(3), byte(5)];
    let mut top = c[0].max(c[1]).max(c[2]);
    if top == 0.0 {
        c = [1.0; 3];
        top = 1.0;
    }
    c.map(|x| {
        let v = x / top;
        if v <= KNOT {
            let u = v / KNOT;
            [0.0, 1.0 - u, u]
        } else {
            let w = (v - KNOT) / (1.0 - KNOT);
            [w, 0.0, 1.0 - w]
        }
    })
}

/// Recolours RGBA pixels in place (alpha untouched). The same arithmetic as
/// `scripts/make-app-icons.py`, so both give the same bytes.
pub fn recolour(rgba: &mut [u8], m: &[[f64; 3]; 3]) {
    for px in rgba.chunks_exact_mut(4) {
        let (r, g, b) = (f64::from(px[0]), f64::from(px[1]), f64::from(px[2]));
        for (k, row) in m.iter().enumerate() {
            let v = (row[0] * r + row[1] * g + row[2] * b + 0.5).floor();
            px[k] = v.clamp(0.0, 255.0) as u8;
        }
    }
}

/// How much a Windows tray picture's alpha is multiplied. The artwork is a thin
/// neon glow that all but vanishes at 16 to 24 pixels, so as a single-colour
/// symbol its alpha is doubled, which makes the palm and its frame solid.
pub const TRAY_INK_ALPHA_GAIN: u32 = 2;

/// The red, green and blue of a `#RRGGBB` colour.
fn rgb_of(hex: &str) -> Option<[u8; 3]> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// The colour the Windows tray symbol and window icon are drawn in. It is the
/// MAIN APP colour; the stock colour (nothing chosen) is drawn black on a light
/// taskbar and white on a dark one. Two exceptions keep it visible: a white or
/// near-white colour on a light taskbar is drawn black, and a black or
/// near-black one on a dark taskbar is drawn white. `system_uses_light_theme`
/// is the value of `SystemUsesLightTheme` in the user's Personalize key (0 =
/// dark taskbar); a missing value is a light taskbar.
pub fn tray_ink_rgb(colour: &str, system_uses_light_theme: Option<u32>) -> [u8; 3] {
    let dark_bar = system_uses_light_theme == Some(0);
    let (black, white) = ([0, 0, 0], [255, 255, 255]);
    let theme = if dark_bar { white } else { black };
    if colour.eq_ignore_ascii_case(MAIN_DEFAULT) {
        return theme;
    }
    let Some(rgb) = rgb_of(colour) else { return theme };
    let luma = (0.2126 * f64::from(rgb[0]) + 0.7152 * f64::from(rgb[1]) + 0.0722 * f64::from(rgb[2])) / 255.0;
    if !dark_bar && luma >= NEAR_WHITE {
        black
    } else if dark_bar && luma <= NEAR_BLACK {
        white
    } else {
        rgb
    }
}

/// How light a colour is (0 to 1) for "white or near white", and how dark for
/// "black or nearly black".
const NEAR_WHITE: f64 = 0.85;
const NEAR_BLACK: f64 = 0.15;

/// The picture as a single-colour symbol: every pixel `rgb`, its alpha taken
/// from the artwork's and multiplied by `TRAY_INK_ALPHA_GAIN`.
pub fn tray_ink(rgba: &[u8], rgb: [u8; 3]) -> Vec<u8> {
    rgba.chunks_exact(4).flat_map(|px| [rgb[0], rgb[1], rgb[2], (u32::from(px[3]) * TRAY_INK_ALPHA_GAIN).min(255) as u8]).collect()
}

/// The pink sources, decoded once.
fn sources() -> &'static [Picture] {
    static DECODED: OnceLock<Vec<Picture>> = OnceLock::new();
    DECODED.get_or_init(|| {
        SOURCES
            .iter()
            .filter_map(|(size, png)| match tauri::image::Image::from_bytes(png) {
                Ok(image) if image.width() == *size && image.height() == *size => Some(Picture { size: *size, rgba: image.rgba().to_vec() }),
                Ok(_) | Err(_) => {
                    log::warn!("app icon: the {size} px source does not decode as {size} × {size}");
                    None
                }
            })
            .collect()
    })
}

/// The icon at `sizes`, its neon in `colour`.
pub fn pictures(colour: &str, sizes: &[u32]) -> Vec<Picture> {
    let m = neon_matrix(colour);
    sources()
        .iter()
        .filter(|p| sizes.contains(&p.size))
        .map(|p| {
            let mut out = p.clone();
            recolour(&mut out.rgba, &m);
            out
        })
        .collect()
}

/// The tray item's pictures in `colour`.
pub fn tray_pictures(colour: &str) -> Vec<Picture> {
    pictures(colour, &TRAY_SIZES)
}

/// Where the icon goes: the tray item (its host is told the icon changed)
/// and the window.
pub trait IconSink {
    /// The colour about to be shown, before `tray` and `window` get pictures
    /// drawn in it (only Windows uses it).
    fn colour(&mut self, _colour: &str) {}
    fn tray(&mut self, pictures: &[Picture]);
    fn window(&mut self, picture: Picture);
}

/// Remembers the colour the icon was last given, so a save that leaves the
/// colour in force alone (another colour, the dim) replaces nothing.
#[derive(Debug, Default)]
pub struct Follower {
    applied: Option<String>,
}

impl Follower {
    pub const fn new() -> Self {
        Follower { applied: None }
    }

    /// The colour the icon shows now (the stock one before any was applied).
    pub fn applied(&self) -> String {
        self.applied.clone().unwrap_or_else(|| MAIN_DEFAULT.to_string())
    }

    /// Gives `sink` the icon for a theme's `mainColor` if it is not the colour
    /// in force already. True when it did.
    pub fn follow(&mut self, main_color: Option<&str>, sink: &mut impl IconSink) -> bool {
        let colour = colour_in_force(main_color);
        if self.applied.as_deref() == Some(colour.as_str()) {
            return false;
        }
        sink.colour(&colour);
        sink.tray(&tray_pictures(&colour));
        if let Some(p) = pictures(&colour, &[WINDOW_SIZE]).pop() {
            sink.window(p);
        }
        self.applied = Some(colour);
        true
    }

    /// After "set UI preferences": follows the saved record; a failed save
    /// changes nothing.
    pub fn after_save<E>(&mut self, saved: &Result<UiPrefs, E>, sink: &mut impl IconSink) -> bool {
        match saved {
            Ok(prefs) => self.follow(prefs.theme.main_color.as_deref(), sink),
            Err(_) => false,
        }
    }
}

/// The running application's tray item and window.
struct AppSink<'a>(&'a AppHandle);

impl IconSink for AppSink<'_> {
    #[cfg(windows)]
    fn colour(&mut self, colour: &str) {
        crate::tray::set_colour(colour);
    }

    fn tray(&mut self, pictures: &[Picture]) {
        crate::tray::set_icons(pictures);
    }

    #[cfg(windows)]
    fn window(&mut self, p: Picture) {
        // The same black or white symbol as the tray's.
        crate::tray::set_window_icon(self.0, &p);
    }

    #[cfg(not(windows))]
    fn window(&mut self, p: Picture) {
        if let Some(window) = self.0.get_webview_window(MAIN_WINDOW) {
            if let Err(e) = window.set_icon(tauri::image::Image::new_owned(p.rgba, p.size, p.size)) {
                log::warn!("app icon: cannot set the window's icon: {e}");
            }
        }
    }
}

static FOLLOWER: Mutex<Follower> = Mutex::new(Follower::new());

fn follower() -> std::sync::MutexGuard<'static, Follower> {
    FOLLOWER.lock().unwrap_or_else(|e| e.into_inner())
}

/// The colour the running icon shows.
pub fn applied() -> String {
    follower().applied()
}

/// At start-up: the icon in the saved MAIN APP colour. The tray item is
/// started afterwards with `tray_pictures(&applied())`.
pub fn start(app: &AppHandle, main_color: Option<&str>) {
    follower().follow(main_color, &mut AppSink(app));
    log::info!("app icon: neon in {}", applied());
}

/// After every "set UI preferences", from a command's thread. The tray
/// library's blocking calls start a runtime of their own, which panics on
/// any thread that belongs to the commands' async runtime (the first build of
/// this did, so the tray only changed at the next start). So the follow runs
/// on a plain thread of its own and is waited for, which keeps saves in order.
pub fn after_save_off_runtime<E: Sync>(app: &AppHandle, saved: &Result<UiPrefs, E>) {
    let done = std::thread::scope(|s| s.spawn(|| after_save(app, saved)).join());
    if done.is_err() {
        log::error!("app icon: following the saved colour failed");
    }
}

/// After every "set UI preferences" (on a thread outside any async runtime).
pub fn after_save<E>(app: &AppHandle, saved: &Result<UiPrefs, E>) {
    if follower().after_save(saved, &mut AppSink(app)) {
        log::info!("app icon: neon in {}", applied());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_stock_colour_is_black_on_a_light_taskbar_and_white_on_a_dark_one() {
        assert_eq!(tray_ink_rgb("#3B3D3C", None), [0, 0, 0]);
        assert_eq!(tray_ink_rgb("#3b3d3c", Some(1)), [0, 0, 0]);
        assert_eq!(tray_ink_rgb("#3B3D3C", Some(0)), [255, 255, 255]);
    }

    #[test]
    fn a_chosen_colour_is_used_unless_it_would_disappear() {
        // An ordinary colour is drawn as chosen on either taskbar.
        assert_eq!(tray_ink_rgb("#29C878", Some(1)), [0x29, 0xC8, 0x78]);
        assert_eq!(tray_ink_rgb("#29C878", Some(0)), [0x29, 0xC8, 0x78]);
        // White and near white on a light taskbar become black, and are kept on a dark one.
        assert_eq!(tray_ink_rgb("#FFFFFF", Some(1)), [0, 0, 0]);
        assert_eq!(tray_ink_rgb("#F2F2F2", None), [0, 0, 0]);
        assert_eq!(tray_ink_rgb("#FFFFFF", Some(0)), [255, 255, 255]);
        // Black and near black on a dark taskbar become white, and are kept on a light one.
        assert_eq!(tray_ink_rgb("#000000", Some(0)), [255, 255, 255]);
        assert_eq!(tray_ink_rgb("#101010", Some(0)), [255, 255, 255]);
        assert_eq!(tray_ink_rgb("#000000", Some(1)), [0, 0, 0]);
        assert_eq!(tray_ink_rgb("#101010", Some(1)), [0x10, 0x10, 0x10]);
        // A colour that cannot be read falls back to the theme's ink.
        assert_eq!(tray_ink_rgb("nonsense", Some(0)), [255, 255, 255]);
    }

    #[test]
    fn the_tray_ink_is_one_colour_with_the_alpha_doubled() {
        let src = [10, 200, 30, 0, 90, 90, 90, 100, 1, 2, 3, 200, 255, 255, 255, 255];
        assert_eq!(tray_ink(&src, [0, 0, 0]), vec![0, 0, 0, 0, 0, 0, 0, 200, 0, 0, 0, 255, 0, 0, 0, 255]);
        assert_eq!(tray_ink(&src, [1, 2, 3]), vec![1, 2, 3, 0, 1, 2, 3, 200, 1, 2, 3, 255, 1, 2, 3, 255]);
    }

    use super::*;
    use cachyq_protocol::Theme;

    fn decode(png: &[u8]) -> Picture {
        let image = tauri::image::Image::from_bytes(png).expect("decodes");
        assert_eq!(image.width(), image.height());
        Picture { size: image.width(), rgba: image.rgba().to_vec() }
    }

    fn pixel(px: [u8; 4], colour: &str) -> [u8; 4] {
        let mut out = px;
        recolour(&mut out, &neon_matrix(colour));
        out
    }

    /// The Windows tray offers one picture per scaling step and the system's
    /// small-icon metric picks it (16, 20, 24, 32, 48 at 100 to 300 %).
    #[test]
    fn the_windows_tray_size_follows_the_icon_metric() {
        for (metric, want) in [(16, 16), (20, 20), (24, 24), (32, 32), (48, 48)] {
            assert_eq!(pick_tray_size(metric, &WINDOWS_TRAY_SIZES), Some(want), "metric {metric}");
        }
        // Between two steps the nearer one; a tie takes the larger.
        assert_eq!(pick_tray_size(22, &WINDOWS_TRAY_SIZES), Some(24));
        assert_eq!(pick_tray_size(18, &WINDOWS_TRAY_SIZES), Some(20));
        assert_eq!(pick_tray_size(64, &WINDOWS_TRAY_SIZES), Some(48));
        assert_eq!(pick_tray_size(0, &WINDOWS_TRAY_SIZES), None);
        assert_eq!(pick_tray_size(-3, &WINDOWS_TRAY_SIZES), None);
    }

    /// Every size either tray offers has a source (the Windows 20 px one is new).
    #[test]
    fn every_tray_size_has_a_source() {
        for size in LINUX_TRAY_SIZES.iter().chain(WINDOWS_TRAY_SIZES.iter()) {
            assert!(sources().iter().any(|p| p.size == *size), "{size} px");
        }
    }

    /// S-19 (a): the artwork's own pink changes nothing, every byte.
    #[test]
    fn s19_the_artworks_own_pink_changes_nothing() {
        assert_eq!(neon_matrix("#FF008C"), [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        for size in [16, 24, 32, 48, 64, 128, 256] {
            let src = sources().iter().find(|p| p.size == size).expect("source").clone();
            assert_eq!(pictures("#ff008c", &[size]), vec![src], "{size} px");
        }
    }

    /// S-19 (b): black stays black and white stays white, alpha unchanged.
    #[test]
    fn s19_black_stays_black_and_white_stays_white_in_any_colour() {
        for colour in ["#FF008C", "#00FF00", "#4DA3FF", "#808080", "#000000"] {
            for px in [[0, 0, 0, 255], [255, 255, 255, 255], [0, 0, 0, 0]] {
                assert_eq!(pixel(px, colour), px, "{colour}");
            }
        }
    }

    /// S-19 (c), (d): the tubes take the colour's hue and saturation.
    #[test]
    fn s19_the_tubes_take_the_colours_hue() {
        let tube = [255, 0, 140, 255];
        assert_eq!(pixel(tube, "#00FF00"), [0, 255, 0, 255]);
        assert_eq!(pixel(tube, "#0000FF"), [0, 0, 255, 255]);
        assert_eq!(pixel(tube, "#336699"), pixel(tube, "#224466"), "only hue and saturation count");
        assert_eq!(pixel(tube, "#808080"), [255, 255, 255, 255]);
        assert_eq!(pixel(tube, "#000000"), [255, 255, 255, 255]);
        assert_eq!(pixel(tube, "#3B3D3C"), [247, 255, 251, 255]);
        assert_eq!(pixel([255, 0, 140, 77], "#00FF00"), [0, 255, 0, 77], "alpha kept");
    }

    /// S-20: the colour in force is the saved one, else the stock one, which
    /// is the interface's; the dim plays no part.
    #[test]
    fn s20_the_colour_in_force() {
        let ts = include_str!("../../src/lib/utils/mainColor.ts");
        assert!(ts.contains(&format!("export const MAIN_DEFAULT = \"{MAIN_DEFAULT}\";")), "mainColor.ts names the same stock colour");
        assert_eq!(colour_in_force(None), "#3B3D3C");
        assert_eq!(colour_in_force(Some("#4DA3FF")), "#4DA3FF");
        assert_eq!(colour_in_force(Some("#4da3ff")), "#4DA3FF");
        assert_eq!(colour_in_force(Some("green")), MAIN_DEFAULT);
        let dimmed = Theme { main_dim: Some(0.5), ..Theme::default() };
        assert_eq!(colour_in_force(dimmed.main_color.as_deref()), "#3B3D3C");
    }

    /// S-21: the installed icons are the runtime icon at the stock colour,
    /// byte for byte, and the Flatpak installs all eight sizes.
    #[test]
    fn s21_the_installed_icons_are_the_runtime_icon_in_the_stock_colour() {
        let installed: [(u32, &[u8]); 7] = [
            (16, include_bytes!("../icons/16x16.png")),
            (24, include_bytes!("../icons/24x24.png")),
            (32, include_bytes!("../icons/32x32.png")),
            (48, include_bytes!("../icons/48x48.png")),
            (64, include_bytes!("../icons/64x64.png")),
            (128, include_bytes!("../icons/128x128.png")),
            (256, include_bytes!("../icons/256x256.png")),
        ];
        for (size, png) in installed {
            let want = decode(png);
            assert_eq!(want.size, size);
            assert!(pictures(MAIN_DEFAULT, &[size]) == vec![want], "{size} px");
        }
        // icon.png is 512 px, a size the shell does not keep: drawn from the
        // full artwork by the script, by the same arithmetic.
        assert_eq!(decode(include_bytes!("../icons/icon.png")).size, 512);
        let manifest = include_str!("../../packaging/flatpak/io.github.LettuceVibe.CachyQ.yml");
        assert!(manifest.contains("for size in 16 24 32 48 64 128 256; do"), "the manifest installs 16 to 256");
        assert!(manifest.contains("src-tauri/icons/icon.png /app/share/icons/hicolor/512x512/apps/"), "and icon.png as 512");
    }

    #[derive(Default)]
    struct Fake {
        tray: Vec<Vec<Picture>>,
        window: Vec<Picture>,
    }

    impl IconSink for Fake {
        fn tray(&mut self, pictures: &[Picture]) {
            self.tray.push(pictures.to_vec());
        }
        fn window(&mut self, picture: Picture) {
            self.window.push(picture);
        }
    }

    fn saved(main_color: Option<&str>, main_dim: Option<f64>) -> Result<UiPrefs, String> {
        Ok(UiPrefs { theme: Theme { main_color: main_color.map(str::to_string), main_dim, ..Theme::default() }, ..UiPrefs::default() })
    }

    /// S-22: what the tray and the window are given, at start and after saves.
    #[test]
    fn s22_the_icon_follows_the_saved_main_app_colour() {
        let sizes = |f: &Fake| f.tray.last().expect("tray given").iter().map(|p| p.size).collect::<Vec<_>>();
        let mut f = Fake::default();
        let mut follower = Follower::new();

        // (a) Start with #4DA3FF saved.
        assert!(follower.follow(Some("#4DA3FF"), &mut f));
        assert_eq!(sizes(&f), TRAY_SIZES.to_vec());
        assert_eq!(f.tray[0], tray_pictures("#4DA3FF"));
        assert_eq!(f.window, pictures("#4DA3FF", &[256]));
        // (b) The same colour with another dim: nothing.
        assert!(!follower.after_save(&saved(Some("#4DA3FF"), Some(0.3)), &mut f));
        assert_eq!((f.tray.len(), f.window.len()), (1, 1));
        // (c) Another colour: both replaced.
        assert!(follower.after_save(&saved(Some("#FF4FD8"), None), &mut f));
        assert_eq!(f.tray.last().unwrap(), &tray_pictures("#FF4FD8"));
        assert_eq!(f.window.last().unwrap(), &pictures("#FF4FD8", &[256])[0]);
        // (d) Unset: the stock ones, the installed icons' pixels.
        assert!(follower.after_save(&saved(None, None), &mut f));
        assert_eq!(f.tray.last().unwrap(), &tray_pictures(MAIN_DEFAULT));
        let at_32 = f.tray.last().unwrap().iter().find(|p| p.size == 32).expect("a 32 px picture");
        assert_eq!(at_32, &decode(include_bytes!("../icons/32x32.png")));
        // (e) The stock colour written out: already in force.
        assert!(!follower.after_save(&saved(Some("#3B3D3C"), None), &mut f));
        // (f) A save that failed: nothing.
        assert!(!follower.after_save(&Err::<UiPrefs, _>("cannot write".to_string()), &mut f));
        assert_eq!((f.tray.len(), f.window.len()), (3, 3));

        // (g) A start with no saved colour: the stock ones from the start.
        let (mut g, mut fresh) = (Fake::default(), Follower::new());
        assert_eq!(fresh.applied(), MAIN_DEFAULT);
        assert!(fresh.follow(None, &mut g));
        assert_eq!(g.tray, vec![tray_pictures(MAIN_DEFAULT)]);
        assert_eq!(fresh.applied(), MAIN_DEFAULT);
    }
}
