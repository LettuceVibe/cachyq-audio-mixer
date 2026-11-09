//! The autostart desktop entry (chapter 30 §7.7).

use std::path::PathBuf;

/// Everything the entry depends on, read from the environment by the caller.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutostartEnv {
    pub xdg_config_home: Option<String>,
    pub home: Option<String>,
    /// `FLATPAK_ID`; set and not empty inside the Flatpak.
    pub flatpak_id: Option<String>,
    pub host_xdg_config_home: Option<String>,
    /// The running executable's absolute path.
    pub exe: PathBuf,
}

/// The executable path as written after `Exec=`.
pub fn quote_exec(_path: &str) -> String {
    todo!("B3: chapter 30 §7.7")
}

/// Where the entry lives.
pub fn entry_path(_env: &AutostartEnv) -> Result<PathBuf, String> {
    todo!("B3: chapter 30 §7.7")
}

/// The entry's text.
pub fn entry_text(_env: &AutostartEnv) -> String {
    todo!("B3: chapter 30 §7.7")
}

/// Whether the entry exists.
pub fn get(_env: &AutostartEnv) -> Result<bool, String> {
    todo!("B3: chapter 30 §7.7")
}

/// Writes or removes the entry.
pub fn set(_env: &AutostartEnv, _on: bool) -> Result<(), String> {
    todo!("B3: chapter 30 §7.7")
}
