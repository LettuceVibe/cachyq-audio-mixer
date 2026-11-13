//! `ui.toml`: the per-person colours and EQ presets (chapter 30 §5.6, §6.2).

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cachyq_protocol::{
    BandKind, EasyRoute, EqBand, EqPreset, Look, StripKeys, Theme, UiPrefs, EQ_PRESET_MAX, EQ_PRESET_MAX_BANDS, EQ_PRESET_NAME_MAX,
};

/// Lights in a meter, so colours in a whole palette.
const PALETTE_LEN: usize = 75;
/// Longest column key kept, in characters.
const COLUMN_KEY_MAX: usize = 80;
/// Most column looks kept.
const COLUMNS_MAX: usize = 256;
/// Fewest bands a preset may have.
const PRESET_MIN_BANDS: usize = 4;

/// The stock record: every colour unset, no columns, no presets.
pub fn stock() -> UiPrefs {
    UiPrefs::default()
}

/// A cleaned colour (`#RRGGBB`, upper case) or `None` (chapter 30 §6.2).
pub fn clean_colour(text: &str) -> Option<String> {
    let hex = text.trim().strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let six: String = match hex.len() {
        6 => hex.to_string(),
        3 => hex.chars().flat_map(|c| [c, c]).collect(),
        _ => return None,
    };
    Some(format!("#{}", six.to_ascii_uppercase()))
}

fn clean_opt(c: Option<String>) -> Option<String> {
    c.as_deref().and_then(clean_colour)
}

/// A palette kept only when all 75 entries are valid; otherwise empty.
pub fn clean_palette(palette: &[String]) -> Vec<String> {
    if palette.len() != PALETTE_LEN {
        return Vec::new();
    }
    palette.iter().map(|c| clean_colour(c)).collect::<Option<Vec<_>>>().unwrap_or_default()
}

fn clean_look(look: Look) -> Look {
    Look {
        knob_color: clean_opt(look.knob_color),
        knob_pointer: clean_opt(look.knob_pointer),
        button_a: clean_opt(look.button_a),
        button_b: clean_opt(look.button_b),
        button_mute: clean_opt(look.button_mute),
        button_solo: clean_opt(look.button_solo),
        button_dyn: clean_opt(look.button_dyn),
        button_eq: clean_opt(look.button_eq),
        button_color: clean_opt(look.button_color),
        led_colors: clean_palette(&look.led_colors),
    }
}

fn column_key_ok(key: &str) -> bool {
    let label = key.strip_prefix("in:").or_else(|| key.strip_prefix("bus:"));
    label.is_some_and(|l| !l.is_empty())
        && key.chars().count() <= COLUMN_KEY_MAX
        && !key.chars().any(char::is_control)
}

fn clean_columns(columns: BTreeMap<String, Look>) -> BTreeMap<String, Look> {
    // A BTreeMap iterates in sorted key order, so "the first 256" are those.
    columns
        .into_iter()
        .filter(|(k, _)| column_key_ok(k))
        .map(|(k, look)| (k, clean_look(look)))
        .filter(|(_, look)| *look != Look::default())
        .take(COLUMNS_MAX)
        .collect()
}

fn clean_preset_name(name: &str) -> String {
    let no_controls: String = name.chars().filter(|c| !c.is_control()).collect();
    let cut: String = no_controls.trim().chars().take(EQ_PRESET_NAME_MAX).collect();
    cut.trim().to_string()
}

fn finite_or(v: f64, fallback: f64, lo: f64, hi: f64) -> f64 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

fn clean_band(i: usize, b: EqBand) -> EqBand {
    let kind = match i {
        0 => BandKind::LowShelf,
        3 => BandKind::HighShelf,
        _ => BandKind::Peak,
    };
    EqBand {
        kind,
        freq_hz: finite_or(b.freq_hz, 1000.0, 20.0, 20_000.0),
        gain_db: finite_or(b.gain_db, 0.0, -24.0, 24.0),
        q: finite_or(b.q, 1.0, 0.1, 10.0),
    }
}

fn clean_presets(presets: Vec<EqPreset>) -> Vec<EqPreset> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in presets {
        let name = clean_preset_name(&p.name);
        if name.is_empty() || p.bands.len() < PRESET_MIN_BANDS {
            continue;
        }
        // Same name ignoring case: the first one wins.
        if !seen.insert(name.to_lowercase()) {
            continue;
        }
        let bands = p.bands.into_iter().take(EQ_PRESET_MAX_BANDS).enumerate().map(|(i, b)| clean_band(i, b)).collect();
        out.push(EqPreset { name, bands });
        if out.len() == EQ_PRESET_MAX {
            break;
        }
    }
    out
}

/// Every cleaning rule of chapter 30 §6.2.
pub fn clean(prefs: UiPrefs) -> UiPrefs {
    let t = prefs.theme;
    UiPrefs {
        theme: Theme {
            knob_color: clean_opt(t.knob_color),
            knob_pointer: clean_opt(t.knob_pointer),
            button_a: clean_opt(t.button_a),
            button_b: clean_opt(t.button_b),
            button_mute: clean_opt(t.button_mute),
            button_solo: clean_opt(t.button_solo),
            button_dyn: clean_opt(t.button_dyn),
            button_eq: clean_opt(t.button_eq),
            button_color: clean_opt(t.button_color),
            led_colors: clean_palette(&t.led_colors),
            meter_bottom: clean_opt(t.meter_bottom),
            meter_top: clean_opt(t.meter_top),
            main_color: clean_opt(t.main_color),
            // Unset (the stock dim) unless a finite number; kept from 0 to 1,
            // 0 included (not dimmed has to be written down, since unset is
            // the stock 7 %); hundredths, halves up.
            main_dim: t.main_dim.filter(|d| d.is_finite()).map(|d| (d.clamp(0.0, 1.0) * 100.0 + 0.5).floor() / 100.0),
            columns: clean_columns(t.columns),
        },
        eq_presets: clean_presets(prefs.eq_presets),
        easy_route: clean_easy_route(prefs.easy_route),
    }
}

/// Longest key name kept, in characters.
const KEY_NAME_MAX: usize = 64;

fn clean_key(key: Option<String>) -> Option<String> {
    key.map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty() && k.chars().count() <= KEY_NAME_MAX && !k.chars().any(char::is_control))
}

/// Input columns only (`in:<label>`), at most 256, keys checked; an entry
/// left with nothing but stock values is dropped.
fn clean_easy_route(route: EasyRoute) -> EasyRoute {
    let strips = route
        .strips
        .into_iter()
        .filter(|(k, _)| k.starts_with("in:") && column_key_ok(k))
        .map(|(k, s)| {
            let s = StripKeys { mute_key: clean_key(s.mute_key), solo_key: clean_key(s.solo_key), ..s };
            (k, s)
        })
        .filter(|(_, s)| *s != StripKeys::default())
        .take(COLUMNS_MAX)
        .collect();
    EasyRoute { on: route.on, strips }
}

/// The record as the file holds it (stock values never written).
pub fn to_toml(prefs: &UiPrefs) -> String {
    // Unset colours are `None`, which TOML leaves out. Cleaning has made
    // every number finite, so serialising cannot fail.
    toml::to_string(prefs).unwrap_or_default()
}

/// The file's text, parsed but not cleaned.
pub fn from_toml(text: &str) -> Result<UiPrefs, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

/// `ui.toml` in one configuration directory. Saves never overlap.
#[derive(Debug)]
pub struct PrefsFile {
    dir: PathBuf,
    writing: Mutex<()>,
}

impl PrefsFile {
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        PrefsFile { dir: dir.into(), writing: Mutex::new(()) }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join("ui.toml")
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn broken_path(&self) -> PathBuf {
        self.dir.join("ui.toml.broken")
    }

    /// The cleaned record; the stock one when the file is absent, and when it
    /// does not parse (the file is then set aside as `ui.toml.broken`).
    pub fn load(&self) -> UiPrefs {
        // Reading while a save renames its file in place is safe (the rename
        // is atomic), but setting a broken file aside must not race a save.
        let _guard = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.path();
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::NotFound => return stock(),
            Err(e) => {
                log::warn!("cannot read {}: {e}", path.display());
                return stock();
            }
        };
        let parsed = std::str::from_utf8(&bytes).map_err(|e| e.to_string()).and_then(from_toml);
        match parsed {
            Ok(p) => clean(p),
            Err(e) => {
                log::error!("{} does not parse ({e}); set aside as ui.toml.broken", path.display());
                if let Err(e) = fs::rename(&path, self.broken_path()) {
                    log::error!("cannot set {} aside: {e}", path.display());
                }
                stock()
            }
        }
    }

    /// Cleans, writes atomically, and returns the cleaned record.
    pub fn save(&self, prefs: UiPrefs) -> Result<UiPrefs, String> {
        let cleaned = clean(prefs);
        let text = to_toml(&cleaned);
        let _guard = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        cachyq_engine::persist::write_atomic(&self.path(), text.as_bytes()).map_err(|e| e.to_string())?;
        Ok(cleaned)
    }
}
