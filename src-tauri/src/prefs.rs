//! `ui.toml`: the per-person colours and EQ presets (chapter 30 §5.6, §6.2).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cachyq_protocol::UiPrefs;

/// The stock record: every colour unset, no columns, no presets.
pub fn stock() -> UiPrefs {
    UiPrefs::default()
}

/// A cleaned colour (`#RRGGBB`, upper case) or `None` (chapter 30 §6.2).
pub fn clean_colour(_text: &str) -> Option<String> {
    todo!("B3: chapter 30 §6.2")
}

/// A palette kept only when all 75 entries are valid; otherwise empty.
pub fn clean_palette(_palette: &[String]) -> Vec<String> {
    todo!("B3: chapter 30 §6.2")
}

/// Every cleaning rule of chapter 30 §6.2.
pub fn clean(_prefs: UiPrefs) -> UiPrefs {
    todo!("B3: chapter 30 §6.2")
}

/// The record as the file holds it (stock values never written).
pub fn to_toml(_prefs: &UiPrefs) -> String {
    todo!("B3: chapter 30 §5.6")
}

/// The file's text, parsed but not cleaned.
pub fn from_toml(_text: &str) -> Result<UiPrefs, String> {
    todo!("B3: chapter 30 §5.6")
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

    /// The cleaned record; the stock one when the file is absent, and when it
    /// does not parse (the file is then set aside as `ui.toml.broken`).
    pub fn load(&self) -> UiPrefs {
        let _ = &self.writing;
        todo!("B3: chapter 30 §6.2")
    }

    /// Cleans, writes atomically, and returns the cleaned record.
    pub fn save(&self, _prefs: UiPrefs) -> Result<UiPrefs, String> {
        todo!("B3: chapter 30 §5.2, §6.2")
    }
}
