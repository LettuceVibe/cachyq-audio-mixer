//! Files on disk: the configuration file, the profiles, the backup copy and
//! the legacy app-route memory (chapter 30 §5–§6).
//!
//! The free functions at the top are the ones the carried-over tests call;
//! they work on `config_dir()`. Everything else goes through `Store`, which is
//! given its directory, so tests can point it at a scratch directory.

use std::fmt;
use std::path::{Path, PathBuf};

use cachyq_protocol::{BusState, RackOrder, StripState};

use crate::app_routes::AppRoutes;

/// Name of the configuration directory under the base directory.
pub const DIR_NAME: &str = cachyq_protocol::product::APP;
/// Profile opened when the configuration file names none.
pub const DEFAULT_PROFILE: &str = "Default";

/// One saved mixer.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub take_default_output: bool,
    pub mini_mode: bool,
    pub strips: Vec<StripState>,
    pub buses: Vec<BusState>,
    pub order: RackOrder,
    pub app_routes: AppRoutes,
}

/// The configuration file's content.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub last_profile: String,
}

// ---- the seam the carried-over tests use ------------------------------------

/// `{{CONFIG_DIR}}`: `$XDG_CONFIG_HOME/<app>`, else `$HOME/.config/<app>`.
pub fn config_dir() -> PathBuf {
    todo!("B2: resolve the configuration directory (chapter 30 §5.1)")
}

/// The named profile, cleaned as on load, or `None` when it is missing or
/// unreadable.
pub fn load_profile(_name: &str) -> Option<Profile> {
    todo!("B2: load a profile (chapter 30 §5.4, §6.1)")
}

/// The configuration file, or its defaults.
pub fn load_config() -> Config {
    todo!("B2: read config.toml (chapter 30 §5.3)")
}

// ---- directory resolution ---------------------------------------------------

/// Neither `XDG_CONFIG_HOME` nor `HOME` is set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoConfigDir;

impl fmt::Display for NoConfigDir {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("neither XDG_CONFIG_HOME nor HOME is set")
    }
}

/// The configuration directory for the given environment values.
pub fn config_dir_from(_xdg_config_home: Option<&str>, _home: Option<&str>) -> Result<PathBuf, NoConfigDir> {
    todo!("B2: chapter 30 §5.1")
}

// ---- profile names ----------------------------------------------------------

/// Whether a name can be a profile name (chapter 30 §5.7).
pub fn valid_profile_name(_name: &str) -> bool {
    todo!("B2: chapter 30 §5.7")
}

/// Whether `name` is taken by any of `existing`, comparing full Unicode
/// lower-casing.
pub fn name_taken(_name: &str, _existing: &[String]) -> bool {
    todo!("B2: chapter 30 §5.7")
}

/// The first free default name: `Default`, `Default 2`, … (first gap).
pub fn next_default_name(_existing: &[String]) -> String {
    todo!("B2: chapter 30 §5.7")
}

// ---- the store --------------------------------------------------------------

/// Why a profile could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    Missing,
    Unreadable(String),
}

/// Why a rename was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameError {
    Invalid,
    NotFound,
    AlreadyExists,
    Io(String),
}

/// What the start-up migration of the legacy app-route file did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Migration {
    /// A legacy file was found (and should be retired after the build).
    pub found: bool,
    /// Saved profiles other than the opened one that were rewritten.
    pub updated: Vec<String>,
}

/// Files under one configuration directory.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Store { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.dir.join("profiles")
    }

    pub fn profile_path(&self, name: &str) -> PathBuf {
        self.profiles_dir().join(format!("{name}.toml"))
    }

    /// Saved profile names, sorted by their lower-cased form.
    pub fn list_profiles(&self) -> Vec<String> {
        todo!("B2: chapter 30 §5.7 (listing)")
    }

    pub fn load_profile(&self, _name: &str) -> Result<Profile, LoadError> {
        todo!("B2: chapter 30 §5.4, §6.1, §6.3")
    }

    /// Writes the profile atomically and points the configuration file at it.
    pub fn save_profile(&self, _name: &str, _profile: &Profile) -> std::io::Result<()> {
        todo!("B2: chapter 30 §5.2, §5.4")
    }

    pub fn load_config(&self) -> Config {
        todo!("B2: chapter 30 §5.3")
    }

    pub fn save_config(&self, _config: &Config) -> std::io::Result<()> {
        todo!("B2: chapter 30 §5.3")
    }

    /// Moves `profiles/<from>.toml` to `profiles/<to>.toml` (`to` trimmed).
    pub fn rename_profile(&self, _from: &str, _to: &str) -> Result<String, RenameError> {
        todo!("B2: chapter 30 §3.3, §5.8")
    }

    pub fn delete_profile(&self, _name: &str) -> std::io::Result<()> {
        todo!("B2: chapter 30 §5.9")
    }

    /// Merges a legacy `app-routes.toml` into every saved profile except
    /// `opening` (saving those that changed) and into `memory`.
    pub fn migrate_legacy_routes(&self, _opening: &str, _memory: &mut AppRoutes) -> Migration {
        todo!("B2: chapter 30 §6.3")
    }

    /// Renames `app-routes.toml` to `app-routes.toml.migrated`.
    pub fn retire_legacy_routes(&self) -> std::io::Result<()> {
        todo!("B2: chapter 30 §6.3")
    }

    /// Writes `profile-backup.toml` for the profile just saved.
    pub fn write_backup(&self, _name: &str, _profile: &Profile) -> std::io::Result<()> {
        todo!("B2: chapter 30 §5.11")
    }
}

// ---- text forms ---------------------------------------------------------------

/// The profile as written to its file (chapter 30 §5.4).
pub fn profile_to_toml(_profile: &Profile) -> String {
    todo!("B2: chapter 30 §5.4")
}

/// A profile file's text, parsed and cleaned as on load.
pub fn profile_from_toml(_text: &str) -> Result<Profile, LoadError> {
    todo!("B2: chapter 30 §5.4, §6.1, §6.3")
}

/// Writes `bytes` to `<path>.tmp` and renames it over `path`. `before_rename`
/// runs between the two steps (tests use it to look at the temporary file).
pub fn write_atomic_with(_path: &Path, _bytes: &[u8], _before_rename: impl FnOnce(&Path)) -> std::io::Result<()> {
    todo!("B2: chapter 30 §5.2")
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic_with(path, bytes, |_| {})
}
