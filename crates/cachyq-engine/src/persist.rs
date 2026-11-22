//! Files on disk: the configuration file, the profiles, the backup copy and
//! the legacy app-route memory (chapter 30 §5–§6).
//!
//! The free functions at the top are the ones the carried-over tests call;
//! they work on `config_dir()`. Everything else goes through `Store`, which is
//! given its directory, so tests can point it at a scratch directory.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use cachyq_protocol::{
    BandKind, BusId, BusState, CompParams, EqBand, EqParams, GateParams, LimiterParams, RackGroup, RackOrder,
    StripKind, StripState, COLOUR_DEFAULT_BANDS, EQ_SLOTS, PANEL_DEFAULT_BANDS,
};
use toml::{Table, Value};

use crate::app_routes::{self, AppRoutes};
use crate::program;
use crate::rack::prune;

/// Name of the configuration directory under the base directory.
pub const DIR_NAME: &str = cachyq_protocol::product::APP;
/// Profile opened when the configuration file names none.
pub const DEFAULT_PROFILE: &str = "Default";

const CONFIG_FILE: &str = "config.toml";
const BACKUP_FILE: &str = "profile-backup.toml";
const LEGACY_ROUTES: &str = "app-routes.toml";
const LEGACY_ROUTES_DONE: &str = "app-routes.toml.migrated";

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

/// The held keys of a profile (`held_routes`, chapter 30 §5.4; chapter 70
/// §2.6): app-level keys of the app-route memory held while per-app routing
/// is unavailable. Only the native engine reads or writes them; the Linux
/// engine ignores the key on load and never writes it, so they stay outside
/// [`Profile`].
pub type HeldRoutes = BTreeSet<String>;

/// The configuration file's content.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub last_profile: String,
}

impl Default for Config {
    fn default() -> Self {
        Config { last_profile: DEFAULT_PROFILE.to_owned() }
    }
}

// ---- the seam the carried-over tests use ------------------------------------

/// `{{CONFIG_DIR}}`: `$XDG_CONFIG_HOME/<app>`, else `$HOME/.config/<app>`.
///
/// Panics when neither variable is set; the engine itself goes through
/// `config_dir_from` and reports that case instead.
pub fn config_dir() -> PathBuf {
    match env_config_dir() {
        Ok(d) => d,
        Err(e) => panic!("cannot find the configuration directory: {e}"),
    }
}

/// The configuration directory for this process's environment.
#[cfg(not(windows))]
pub fn env_config_dir() -> Result<PathBuf, NoConfigDir> {
    let xdg = std::env::var("XDG_CONFIG_HOME").ok();
    let home = std::env::var("HOME").ok();
    config_dir_from(xdg.as_deref(), home.as_deref())
}

/// The configuration directory on Windows (chapter 70 §4.1): the roaming
/// application-data folder from the known-folder lookup, never from the
/// environment, except for the test-only override (chapter 70 §2.9).
#[cfg(windows)]
pub fn env_config_dir() -> Result<PathBuf, NoConfigDir> {
    let var = std::env::var(CONFIG_DIR_VAR).ok();
    let driver = std::env::var(TEST_DRIVER_VAR).ok();
    match config_dir_override(var.as_deref(), driver.as_deref()) {
        ConfigOverride::Use(dir) => return Ok(dir),
        ConfigOverride::Ignored => {
            static WARNED: std::sync::Once = std::sync::Once::new();
            WARNED.call_once(|| {
                log::warn!("{CONFIG_DIR_VAR} is ignored: it needs {TEST_DRIVER_VAR}=1 and a path containing {MARKER}")
            });
        }
        ConfigOverride::Unset => {}
    }
    windows_folders::roaming_app_data().map(|base| base.join(DIR_NAME)).ok_or(NoConfigDir)
}

/// The test-only variable that points the engine at a test directory.
pub const CONFIG_DIR_VAR: &str = "CACHYQ_CONFIG_DIR";
/// The switch that marks a run on a test machine with the driver.
pub const TEST_DRIVER_VAR: &str = "CACHYQ_TEST_DRIVER";
const MARKER: &str = cachyq_protocol::product::TEST_DIR_MARKER;

/// What the test-only override says (chapter 70 §2.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigOverride {
    /// Both conditions hold: use this directory.
    Use(PathBuf),
    /// Set, but a condition fails: ignored, with one warning.
    Ignored,
    /// Not set (or empty).
    Unset,
}

/// Decides the override from the values of `CACHYQ_CONFIG_DIR` and
/// `CACHYQ_TEST_DRIVER`: the directory counts only when the switch is `1`
/// and the path contains the test-directory marker, so a stray variable on
/// a user's machine changes nothing.
pub fn config_dir_override(config_dir: Option<&str>, test_driver: Option<&str>) -> ConfigOverride {
    let Some(dir) = config_dir.filter(|d| !d.is_empty()) else { return ConfigOverride::Unset };
    if test_driver == Some("1") && dir.contains(MARKER) {
        ConfigOverride::Use(PathBuf::from(dir))
    } else {
        ConfigOverride::Ignored
    }
}

#[cfg(windows)]
mod windows_folders {
    use std::path::PathBuf;

    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};

    /// `<Roaming AppData>` from the known-folder lookup.
    pub fn roaming_app_data() -> Option<PathBuf> {
        // SAFETY: the folder id is a valid static GUID; the returned string
        // is read once and then freed with the allocator Windows used.
        unsafe {
            let p = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KNOWN_FOLDER_FLAG(0), None).ok()?;
            let path = p.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
            path
        }
    }
}

/// The named profile, cleaned as on load, or `None` when it is missing or
/// unreadable.
pub fn load_profile(name: &str) -> Option<Profile> {
    Store::at(config_dir()).load_profile(name).ok()
}

/// The configuration file, or its defaults.
pub fn load_config() -> Config {
    Store::at(config_dir()).load_config()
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

impl std::error::Error for NoConfigDir {}

/// The configuration directory for the given environment values. Empty
/// values count as unset.
pub fn config_dir_from(xdg_config_home: Option<&str>, home: Option<&str>) -> Result<PathBuf, NoConfigDir> {
    if let Some(x) = xdg_config_home.filter(|x| !x.is_empty()) {
        return Ok(Path::new(x).join(DIR_NAME));
    }
    if let Some(h) = home.filter(|h| !h.is_empty()) {
        return Ok(Path::new(h).join(".config").join(DIR_NAME));
    }
    Err(NoConfigDir)
}

// ---- profile names ----------------------------------------------------------

/// Longest profile name, in UTF-8 bytes.
pub const NAME_MAX_BYTES: usize = 64;

/// Whether a name can be a profile name (chapter 30 §5.7): it becomes a file
/// name, so it must be safe as one.
pub fn valid_profile_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_MAX_BYTES
        && !name.starts_with(char::is_whitespace)
        && !name.ends_with(char::is_whitespace)
        && !name.starts_with('.')
        && !name.chars().any(|c| c == '/' || c == '\\' || c.is_control())
        && (cfg!(not(windows)) || windows_name_ok(name))
}

/// The names Windows refuses as file names on top of the rules above
/// (chapter 70 §4.2): any of `< > : " | ? *`, a trailing dot, and the
/// reserved device names, ignoring case and with or without an extension.
pub fn windows_name_ok(name: &str) -> bool {
    if name.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*')) || name.ends_with('.') {
        return false;
    }
    // Windows reads the part before the first dot, trailing spaces dropped,
    // as the device name.
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p).is_some_and(|d| d.len() == 1 && matches!(d.as_bytes()[0], b'1'..=b'9'))
        });
    !reserved
}

/// Whether `name` is taken by any of `existing`, comparing full Unicode
/// lower-casing (not case folding: `STRASSE` and `Straße` differ).
pub fn name_taken(name: &str, existing: &[String]) -> bool {
    let lower = name.to_lowercase();
    existing.iter().any(|e| e.to_lowercase() == lower)
}

/// The first free default name: `Default`, `Default 2`, … (first gap).
pub fn next_default_name(existing: &[String]) -> String {
    if !name_taken(DEFAULT_PROFILE, existing) {
        return DEFAULT_PROFILE.to_owned();
    }
    (2u32..)
        .map(|k| format!("{DEFAULT_PROFILE} {k}"))
        .find(|n| !name_taken(n, existing))
        .expect("some number is free")
}

// ---- the store --------------------------------------------------------------

/// Why a profile could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    Missing,
    Unreadable(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Missing => f.write_str("no such profile"),
            LoadError::Unreadable(why) => write!(f, "unreadable: {why}"),
        }
    }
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

/// Which profile start-up opens (chapter 30 §5.10).
#[derive(Debug, Clone, PartialEq)]
pub struct StartupProfile {
    pub name: String,
    /// `None`: nothing could be opened, so the starter layout is used under
    /// `name`, a name no existing profile has.
    pub profile: Option<Profile>,
    /// The profile came back from the backup copy.
    pub restored: bool,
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

    pub fn backup_path(&self) -> PathBuf {
        self.dir.join(BACKUP_FILE)
    }

    /// Saved profile names, sorted by their lower-cased form. Names that
    /// differ only in case keep the directory's order.
    pub fn list_profiles(&self) -> Vec<String> {
        let Ok(rd) = fs::read_dir(self.profiles_dir()) else { return Vec::new() };
        let mut names: Vec<String> = rd
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter_map(|f| f.strip_suffix(".toml").map(str::to_owned))
            .filter(|n| valid_profile_name(n))
            .collect();
        names.sort_by_cached_key(|n| n.to_lowercase());
        names
    }

    pub fn load_profile(&self, name: &str) -> Result<Profile, LoadError> {
        if !valid_profile_name(name) {
            return Err(LoadError::Missing);
        }
        let text = match fs::read_to_string(self.profile_path(name)) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(LoadError::Missing),
            Err(e) => return Err(LoadError::Unreadable(e.to_string())),
        };
        profile_from_toml(&text)
    }

    /// Writes the profile atomically and points the configuration file at it.
    pub fn save_profile(&self, name: &str, profile: &Profile) -> std::io::Result<()> {
        self.write_profile_file(name, profile)?;
        self.save_config(&Config { last_profile: name.to_owned() })
    }

    /// Writes the profile file only.
    fn write_profile_file(&self, name: &str, profile: &Profile) -> std::io::Result<()> {
        self.write_profile_text(name, &profile_to_toml(profile))
    }

    fn write_profile_text(&self, name: &str, text: &str) -> std::io::Result<()> {
        if !valid_profile_name(name) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a valid profile name"));
        }
        fs::create_dir_all(self.profiles_dir())?;
        write_atomic(&self.profile_path(name), text.as_bytes())
    }

    /// As [`Store::save_profile`], with the profile's held keys (the native
    /// engine).
    pub fn save_profile_held(&self, name: &str, profile: &Profile, held: &HeldRoutes) -> std::io::Result<()> {
        self.write_profile_text(name, &profile_to_toml_held(profile, held))?;
        self.save_config(&Config { last_profile: name.to_owned() })
    }

    /// The held keys saved in profile `name`. A file that cannot be read
    /// holds nothing here (reading the profile itself reports why), and
    /// neither does a `held_routes` of the wrong type, with one warning.
    pub fn load_held(&self, name: &str) -> HeldRoutes {
        if !valid_profile_name(name) {
            return HeldRoutes::new();
        }
        let Ok(text) = fs::read_to_string(self.profile_path(name)) else { return HeldRoutes::new() };
        match held_from_toml(&text) {
            Ok(held) => held,
            // A value of the wrong type holds nothing; the profile still
            // opens (owner decision, 2026-11-22: "Nothing held").
            Err(e) => {
                log::warn!("profile {name:?}: {e}; nothing is held");
                HeldRoutes::new()
            }
        }
    }

    pub fn load_config(&self) -> Config {
        let path = self.dir.join(CONFIG_FILE);
        let Ok(text) = fs::read_to_string(&path) else { return Config::default() };
        match text.parse::<Table>() {
            Ok(t) => match t.get("last_profile").and_then(Value::as_str) {
                Some(n) => Config { last_profile: n.to_owned() },
                None => Config::default(),
            },
            Err(e) => {
                log::error!("{} does not parse, using the defaults: {e}", path.display());
                Config::default()
            }
        }
    }

    pub fn save_config(&self, config: &Config) -> std::io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let text = format!("last_profile = {}\n", toml_string(&config.last_profile));
        write_atomic(&self.dir.join(CONFIG_FILE), text.as_bytes())
    }

    /// Moves `profiles/<from>.toml` to `profiles/<to>.toml`. Both names are
    /// used as given (the rename command trims `to` before it gets here).
    /// Returns the name it now has.
    pub fn rename_profile(&self, from: &str, to: &str) -> Result<String, RenameError> {
        if !valid_profile_name(from) || !valid_profile_name(to) {
            return Err(RenameError::Invalid);
        }
        let listed = self.list_profiles();
        if !listed.iter().any(|n| n == from) || !self.profile_path(from).is_file() {
            return Err(RenameError::NotFound);
        }
        if to == from {
            return Ok(to.to_owned());
        }
        // Its own name, in another case, is allowed; anyone else's is not.
        let others: Vec<String> = listed.into_iter().filter(|n| n != from).collect();
        if name_taken(to, &others) {
            return Err(RenameError::AlreadyExists);
        }
        fs::rename(self.profile_path(from), self.profile_path(to)).map_err(|e| RenameError::Io(e.to_string()))?;
        Ok(to.to_owned())
    }

    pub fn delete_profile(&self, name: &str) -> std::io::Result<()> {
        if !valid_profile_name(name) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a valid profile name"));
        }
        fs::remove_file(self.profile_path(name))
    }

    /// Reads the legacy global memory, if its file exists. A file that does
    /// not parse, or has no `[apps]` table, is an empty memory.
    fn read_legacy_routes(&self) -> Option<AppRoutes> {
        let path = self.dir.join(LEGACY_ROUTES);
        let text = fs::read_to_string(&path).ok()?;
        let mut out = AppRoutes::new();
        match text.parse::<Table>() {
            Ok(t) => {
                if let Some(apps) = t.get("apps").and_then(Value::as_table) {
                    for (k, v) in apps {
                        if let Some(v) = v.as_str() {
                            out.insert(k.clone(), v.to_owned());
                        }
                    }
                }
            }
            Err(e) => log::warn!("{} does not parse; migrating nothing from it: {e}", path.display()),
        }
        Some(out)
    }

    /// Merges a legacy `app-routes.toml` into every saved profile except
    /// `opening` (saving those that changed) and into `memory`. A profile's
    /// own entries win.
    pub fn migrate_legacy_routes(&self, opening: &str, memory: &mut AppRoutes) -> Migration {
        let Some(legacy) = self.read_legacy_routes() else { return Migration::default() };
        let mut updated = Vec::new();
        for name in self.list_profiles().into_iter().filter(|n| n != opening) {
            let Ok(mut p) = self.load_profile(&name) else { continue };
            if app_routes::migrate(&mut p.app_routes, legacy.clone()) {
                match self.write_profile_file(&name, &p) {
                    Ok(()) => updated.push(name),
                    Err(e) => log::warn!("could not save profile {name:?} after migrating app routes: {e}"),
                }
            }
        }
        app_routes::migrate(memory, legacy);
        Migration { found: true, updated }
    }

    /// Renames `app-routes.toml` to `app-routes.toml.migrated`.
    pub fn retire_legacy_routes(&self) -> std::io::Result<()> {
        fs::rename(self.dir.join(LEGACY_ROUTES), self.dir.join(LEGACY_ROUTES_DONE))
    }

    /// Writes `profile-backup.toml` for the profile just saved.
    pub fn write_backup(&self, name: &str, profile: &Profile) -> std::io::Result<()> {
        self.write_backup_held(name, profile, &HeldRoutes::new())
    }

    /// As [`Store::write_backup`], with the profile's held keys.
    pub fn write_backup_held(&self, name: &str, profile: &Profile, held: &HeldRoutes) -> std::io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let text = format!("backup_of = {}\n{}", toml_string(name), profile_to_toml_held(profile, held));
        write_atomic(&self.backup_path(), text.as_bytes())
    }

    /// The backup copy's text, without its `backup_of` line, when it is a
    /// usable copy of the profile `name` (chapter 30 §5.11).
    fn usable_backup(&self, name: &str) -> Option<String> {
        let text = fs::read_to_string(self.backup_path()).ok()?;
        let table = text.parse::<Table>().ok()?;
        if table.get("backup_of").and_then(Value::as_str) != Some(name) {
            return None;
        }
        profile_from_toml(&text).ok()?;
        Some(strip_backup_key(&text))
    }

    /// Restores `profiles/<name>.toml` from the backup copy when it is a
    /// usable copy of that profile. An unreadable file in the way is set aside
    /// under a new name first, never overwritten.
    pub fn restore_from_backup(&self, name: &str) -> Option<Profile> {
        let content = self.usable_backup(name)?;
        let path = self.profile_path(name);
        if path.exists() {
            let aside = (1u32..)
                .map(|k| {
                    let suffix = if k == 1 { String::new() } else { format!("-{k}") };
                    self.profiles_dir().join(format!("{name}.toml.broken{suffix}"))
                })
                .find(|p| !p.exists())
                .expect("some name is free");
            if let Err(e) = fs::rename(&path, &aside) {
                log::error!("could not set {} aside: {e}", path.display());
                return None;
            }
            log::warn!("profile {name:?} was unreadable; set aside as {}", aside.display());
        }
        if let Err(e) = fs::create_dir_all(self.profiles_dir()).and_then(|()| write_atomic(&path, content.as_bytes())) {
            log::error!("could not restore profile {name:?} from the backup: {e}");
            return None;
        }
        log::info!("profile {name:?} restored from the backup copy");
        self.load_profile(name).ok()
    }

    /// Which profile to open at start-up (chapter 30 §5.10): the last one, or
    /// its backup, or a fresh mixer under a free default name.
    pub fn startup_profile(&self) -> StartupProfile {
        let last = self.load_config().last_profile;
        if valid_profile_name(&last) {
            match self.load_profile(&last) {
                Ok(p) => return StartupProfile { name: last, profile: Some(p), restored: false },
                Err(e) => log::warn!("profile {last:?} could not be opened ({e}); trying the backup"),
            }
            if let Some(p) = self.restore_from_backup(&last) {
                return StartupProfile { name: last, profile: Some(p), restored: true };
            }
        }
        let name = next_default_name(&self.list_profiles());
        StartupProfile { name, profile: None, restored: false }
    }
}

// ---- text forms ---------------------------------------------------------------

/// A TOML basic string.
pub fn toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A table key: bare when it can be, quoted otherwise.
fn toml_key(k: &str) -> String {
    if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        k.to_owned()
    } else {
        toml_string(k)
    }
}

/// A TOML float (always with a fraction or exponent, so it reads back as one).
fn toml_float(v: f64) -> String {
    if v.is_nan() {
        "nan".into()
    } else if v.is_infinite() {
        if v > 0.0 { "inf".into() } else { "-inf".into() }
    } else {
        let s = format!("{v:?}");
        if s.contains(['.', 'e', 'E']) { s } else { format!("{s}.0") }
    }
}

fn kind_text(k: StripKind) -> &'static str {
    match k {
        StripKind::Virtual => "virtual",
        StripKind::Hardware => "hardware",
    }
}

fn band_text(k: BandKind) -> &'static str {
    match k {
        BandKind::LowShelf => "low_shelf",
        BandKind::Peak => "peak",
        BandKind::HighShelf => "high_shelf",
    }
}

fn group_text(g: RackGroup) -> &'static str {
    match g {
        RackGroup::Hardware => "hardware",
        RackGroup::Virtual => "virtual",
        RackGroup::Buses => "buses",
    }
}

fn list<T>(items: &[T], f: impl Fn(&T) -> String) -> String {
    let parts: Vec<String> = items.iter().map(f).collect();
    format!("[{}]", parts.join(", "))
}

/// The profile as written to its file (chapter 30 §5.4). The rack order is
/// pruned against the profile's own strips and buses first.
pub fn profile_to_toml(profile: &Profile) -> String {
    profile_to_toml_held(profile, &HeldRoutes::new())
}

/// The profile file with its held keys: `held_routes` is written with the
/// other top-level keys, sorted, and omitted when empty (chapter 30 §5.4).
pub fn profile_to_toml_held(profile: &Profile, held: &HeldRoutes) -> String {
    let mut s = String::new();
    let w = &mut s;
    let _ = writeln!(w, "take_default_output = {}", profile.take_default_output);
    let _ = writeln!(w, "mini_mode = {}", profile.mini_mode);
    if !held.is_empty() {
        let keys: Vec<&String> = held.iter().collect();
        let _ = writeln!(w, "held_routes = {}", list(&keys, |k| toml_string(k)));
    }

    for st in &profile.strips {
        let _ = writeln!(w, "\n[[strips]]");
        let _ = writeln!(w, "id = {}", st.id);
        let _ = writeln!(w, "kind = \"{}\"", kind_text(st.kind));
        let _ = writeln!(w, "label = {}", toml_string(&st.label));
        if let Some(hw) = &st.hw_key {
            let _ = writeln!(w, "hwKey = {}", toml_string(hw));
        }
        let _ = writeln!(w, "online = {}", st.online);
        let _ = writeln!(w, "gainDb = {}", toml_float(st.gain_db));
        let _ = writeln!(w, "mute = {}", st.mute);
        let _ = writeln!(w, "solo = {}", st.solo);
        let _ = writeln!(w, "mini = {}", st.mini);

        let _ = writeln!(w, "\n[strips.routes]");
        for (bus, on) in &st.routes {
            let _ = writeln!(w, "{bus} = {on}");
        }
        let g = &st.gate;
        let _ = writeln!(w, "\n[strips.gate]");
        let _ = writeln!(w, "enabled = {}", g.enabled);
        let _ = writeln!(w, "thresholdDb = {}", toml_float(g.threshold_db));
        let _ = writeln!(w, "attackMs = {}", toml_float(g.attack_ms));
        let _ = writeln!(w, "releaseMs = {}", toml_float(g.release_ms));
        let _ = writeln!(w, "holdMs = {}", toml_float(g.hold_ms));
        let c = &st.comp;
        let _ = writeln!(w, "\n[strips.comp]");
        let _ = writeln!(w, "enabled = {}", c.enabled);
        let _ = writeln!(w, "thresholdDb = {}", toml_float(c.threshold_db));
        let _ = writeln!(w, "ratio = {}", toml_float(c.ratio));
        let _ = writeln!(w, "attackMs = {}", toml_float(c.attack_ms));
        let _ = writeln!(w, "releaseMs = {}", toml_float(c.release_ms));
        let _ = writeln!(w, "makeupDb = {}", toml_float(c.makeup_db));
        let _ = writeln!(w, "\n[strips.eq]");
        let _ = writeln!(w, "enabled = {}", st.eq.enabled);
        if st.eq.bands.is_empty() {
            let _ = writeln!(w, "bands = []");
        }
        for b in &st.eq.bands {
            let _ = writeln!(w, "\n[[strips.eq.bands]]");
            let _ = writeln!(w, "kind = \"{}\"", band_text(b.kind));
            let _ = writeln!(w, "freqHz = {}", toml_float(b.freq_hz));
            let _ = writeln!(w, "gainDb = {}", toml_float(b.gain_db));
            let _ = writeln!(w, "q = {}", toml_float(b.q));
        }
        let _ = writeln!(w, "\n[strips.appGains]");
        for (app, db) in &st.app_gains {
            let _ = writeln!(w, "{} = {}", toml_key(app), toml_float(*db));
        }
    }

    for b in &profile.buses {
        let _ = writeln!(w, "\n[[buses]]");
        let _ = writeln!(w, "id = \"{}\"", b.id);
        let _ = writeln!(w, "label = {}", toml_string(&b.label));
        if let Some(t) = &b.target_hw_key {
            let _ = writeln!(w, "targetHwKey = {}", toml_string(t));
        }
        if b.waits_for_default {
            let _ = writeln!(w, "waitsForDefault = true");
        }
        let _ = writeln!(w, "online = {}", b.online);
        let _ = writeln!(w, "gainDb = {}", toml_float(b.gain_db));
        let _ = writeln!(w, "mute = {}", b.mute);
        let l = &b.limiter;
        let _ = writeln!(w, "\n[buses.limiter]");
        let _ = writeln!(w, "enabled = {}", l.enabled);
        let _ = writeln!(w, "thresholdDb = {}", toml_float(l.threshold_db));
        let _ = writeln!(w, "releaseMs = {}", toml_float(l.release_ms));
    }

    let strip_ids: Vec<u32> = profile.strips.iter().map(|s| s.id).collect();
    let bus_ids: Vec<BusId> = profile.buses.iter().map(|b| b.id).collect();
    let o = prune(&profile.order, &strip_ids, &bus_ids);
    let _ = writeln!(w, "\n[order]");
    let _ = writeln!(w, "groups = {}", list(&o.groups, |g| format!("\"{}\"", group_text(*g))));
    let _ = writeln!(w, "strips = {}", list(&o.strips, u32::to_string));
    let _ = writeln!(w, "buses = {}", list(&o.buses, |b| format!("\"{b}\"")));
    let _ = writeln!(w, "foldedStrips = {}", list(&o.folded_strips, u32::to_string));
    let _ = writeln!(w, "foldedBuses = {}", list(&o.folded_buses, |b| format!("\"{b}\"")));

    let _ = writeln!(w, "\n[app_routes]");
    for (k, v) in &profile.app_routes {
        let _ = writeln!(w, "{} = {}", toml_string(k), toml_string(v));
    }
    s
}

/// The backup copy: the profile file plus the name it copies.
pub fn backup_text(name: &str, profile: &Profile) -> String {
    format!("backup_of = {}\n{}", toml_string(name), profile_to_toml(profile))
}

/// Drops the `backup_of` line written at the top of a backup copy.
fn strip_backup_key(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_top = true;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('[') {
            in_top = false;
        }
        if in_top && line.trim_start().starts_with("backup_of") {
            continue;
        }
        out.push_str(line);
    }
    out
}

// ---- reading -----------------------------------------------------------------

type Res<T> = Result<T, String>;

fn get<'a>(t: &'a Table, key: &str, ctx: &str) -> Res<&'a Value> {
    t.get(key).ok_or_else(|| format!("{ctx}: missing {key}"))
}

fn req_bool(t: &Table, key: &str, ctx: &str) -> Res<bool> {
    get(t, key, ctx)?.as_bool().ok_or_else(|| format!("{ctx}: {key} is not a boolean"))
}

fn opt_bool(t: &Table, key: &str, ctx: &str) -> Res<bool> {
    match t.get(key) {
        None => Ok(false),
        Some(v) => v.as_bool().ok_or_else(|| format!("{ctx}: {key} is not a boolean")),
    }
}

/// A number; an integer is accepted where a float is written.
fn as_number(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Integer(i) => Some(*i as f64),
        _ => None,
    }
}

fn req_num(t: &Table, key: &str, ctx: &str) -> Res<f64> {
    as_number(get(t, key, ctx)?).ok_or_else(|| format!("{ctx}: {key} is not a number"))
}

fn req_str(t: &Table, key: &str, ctx: &str) -> Res<String> {
    get(t, key, ctx)?.as_str().map(str::to_owned).ok_or_else(|| format!("{ctx}: {key} is not a string"))
}

fn opt_str(t: &Table, key: &str, ctx: &str) -> Res<Option<String>> {
    match t.get(key) {
        None => Ok(None),
        Some(v) => v.as_str().map(|s| Some(s.to_owned())).ok_or_else(|| format!("{ctx}: {key} is not a string")),
    }
}

fn req_table<'a>(t: &'a Table, key: &str, ctx: &str) -> Res<&'a Table> {
    get(t, key, ctx)?.as_table().ok_or_else(|| format!("{ctx}: {key} is not a table"))
}

fn as_u32(v: &Value) -> Option<u32> {
    v.as_integer().and_then(|i| u32::try_from(i).ok())
}

fn bus_id(s: &str, ctx: &str) -> Res<BusId> {
    s.parse().map_err(|_| format!("{ctx}: {s:?} is not a bus id"))
}

fn parse_gate(t: &Table) -> Res<GateParams> {
    let c = "gate";
    Ok(GateParams {
        enabled: req_bool(t, "enabled", c)?,
        threshold_db: req_num(t, "thresholdDb", c)?,
        attack_ms: req_num(t, "attackMs", c)?,
        release_ms: req_num(t, "releaseMs", c)?,
        hold_ms: req_num(t, "holdMs", c)?,
    })
}

fn parse_comp(t: &Table) -> Res<CompParams> {
    let c = "comp";
    Ok(CompParams {
        enabled: req_bool(t, "enabled", c)?,
        threshold_db: req_num(t, "thresholdDb", c)?,
        ratio: req_num(t, "ratio", c)?,
        attack_ms: req_num(t, "attackMs", c)?,
        release_ms: req_num(t, "releaseMs", c)?,
        makeup_db: req_num(t, "makeupDb", c)?,
    })
}

fn parse_limiter(t: &Table) -> Res<LimiterParams> {
    let c = "limiter";
    Ok(LimiterParams {
        enabled: req_bool(t, "enabled", c)?,
        threshold_db: req_num(t, "thresholdDb", c)?,
        release_ms: req_num(t, "releaseMs", c)?,
    })
}

fn parse_band(v: &Value) -> Res<EqBand> {
    let t = v.as_table().ok_or("eq band is not a table")?;
    let c = "eq band";
    let kind = match req_str(t, "kind", c)?.as_str() {
        "low_shelf" => BandKind::LowShelf,
        "peak" => BandKind::Peak,
        "high_shelf" => BandKind::HighShelf,
        other => return Err(format!("{c}: unknown kind {other:?}")),
    };
    Ok(EqBand { kind, freq_hz: req_num(t, "freqHz", c)?, gain_db: req_num(t, "gainDb", c)?, q: req_num(t, "q", c)? })
}

fn parse_eq(t: &Table) -> Res<EqParams> {
    let bands = get(t, "bands", "eq")?.as_array().ok_or("eq: bands is not a list")?;
    Ok(EqParams { enabled: req_bool(t, "enabled", "eq")?, bands: bands.iter().map(parse_band).collect::<Res<_>>()? })
}

/// Brings a band list from any older shape to 8…16 bands (chapter 30 §6.3):
/// missing panel bands from their defaults, missing colour bands from theirs,
/// anything past sixteen cut.
pub fn repair_bands(bands: &mut Vec<EqBand>) {
    while bands.len() < 4 {
        bands.push(PANEL_DEFAULT_BANDS[bands.len()]);
    }
    while bands.len() < 8 {
        bands.push(COLOUR_DEFAULT_BANDS[bands.len() - 4]);
    }
    bands.truncate(EQ_SLOTS);
}

fn parse_strip(v: &Value) -> Res<StripState> {
    let t = v.as_table().ok_or("a strip is not a table")?;
    let c = "strip";
    let id = as_u32(get(t, "id", c)?).ok_or("strip: id is not a whole number")?;
    let kind = match req_str(t, "kind", c)?.as_str() {
        "virtual" => StripKind::Virtual,
        "hardware" => StripKind::Hardware,
        other => return Err(format!("strip {id}: unknown kind {other:?}")),
    };
    let mut routes = BTreeMap::new();
    for (k, v) in req_table(t, "routes", c)? {
        let on = v.as_bool().ok_or_else(|| format!("strip {id}: route {k} is not a boolean"))?;
        routes.insert(bus_id(k, "routes")?, on);
    }
    let eq = match t.get("eq") {
        None => EqParams::default(),
        Some(v) => parse_eq(v.as_table().ok_or("strip: eq is not a table")?)?,
    };
    let mut app_gains = BTreeMap::new();
    if let Some(v) = t.get("appGains") {
        for (k, g) in v.as_table().ok_or("strip: appGains is not a table")? {
            app_gains.insert(k.clone(), as_number(g).ok_or_else(|| format!("strip {id}: app gain {k} is not a number"))?);
        }
    }
    program::clean_app_gains(&mut app_gains);
    Ok(StripState {
        id,
        kind,
        label: req_str(t, "label", c)?,
        hw_key: opt_str(t, "hwKey", c)?,
        online: req_bool(t, "online", c)?,
        gain_db: req_num(t, "gainDb", c)?,
        mute: req_bool(t, "mute", c)?,
        solo: req_bool(t, "solo", c)?,
        routes,
        gate: parse_gate(req_table(t, "gate", c)?)?,
        comp: parse_comp(req_table(t, "comp", c)?)?,
        eq,
        mini: opt_bool(t, "mini", c)?,
        app_gains,
    })
}

fn parse_bus(v: &Value) -> Res<BusState> {
    let t = v.as_table().ok_or("a bus is not a table")?;
    let c = "bus";
    Ok(BusState {
        id: bus_id(&req_str(t, "id", c)?, c)?,
        label: req_str(t, "label", c)?,
        target_hw_key: opt_str(t, "targetHwKey", c)?,
        waits_for_default: opt_bool(t, "waitsForDefault", c)?,
        online: req_bool(t, "online", c)?,
        gain_db: req_num(t, "gainDb", c)?,
        mute: req_bool(t, "mute", c)?,
        limiter: parse_limiter(req_table(t, "limiter", c)?)?,
    })
}

fn opt_list<'a>(t: &'a Table, key: &str) -> Res<&'a [Value]> {
    match t.get(key) {
        None => Ok(&[]),
        Some(v) => v.as_array().map(Vec::as_slice).ok_or_else(|| format!("order: {key} is not a list")),
    }
}

fn parse_order(t: &Table) -> Res<RackOrder> {
    let strips = |key: &str| -> Res<Vec<u32>> {
        opt_list(t, key)?.iter().map(|v| as_u32(v).ok_or_else(|| format!("order: {key} holds a non-id"))).collect()
    };
    let buses = |key: &str| -> Res<Vec<BusId>> {
        opt_list(t, key)?
            .iter()
            .map(|v| v.as_str().ok_or_else(|| format!("order: {key} holds a non-string")).and_then(|s| bus_id(s, "order")))
            .collect()
    };
    let groups = opt_list(t, "groups")?
        .iter()
        .map(|v| match v.as_str() {
            Some("hardware") => Ok(RackGroup::Hardware),
            Some("virtual") => Ok(RackGroup::Virtual),
            Some("buses") => Ok(RackGroup::Buses),
            _ => Err(format!("order: unknown group {v}")),
        })
        .collect::<Res<_>>()?;
    Ok(RackOrder {
        groups,
        strips: strips("strips")?,
        buses: buses("buses")?,
        folded_strips: strips("foldedStrips")?,
        folded_buses: buses("foldedBuses")?,
    })
}

/// The `held_routes` of a profile file; absent means nothing held. A value
/// that is not a list of strings is an error, as any wrong type is.
pub fn held_from_toml(text: &str) -> Result<HeldRoutes, String> {
    let t: Table = text.parse().map_err(|e: toml::de::Error| e.message().to_owned())?;
    let Some(v) = t.get("held_routes") else { return Ok(HeldRoutes::new()) };
    v.as_array()
        .ok_or("held_routes is not a list")?
        .iter()
        .map(|k| k.as_str().map(str::to_owned).ok_or_else(|| format!("held_routes holds a non-string: {k}")))
        .collect()
}

fn parse_profile(text: &str) -> Res<Profile> {
    let t: Table = text.parse().map_err(|e: toml::de::Error| e.message().to_owned())?;
    let strips = get(&t, "strips", "profile")?.as_array().ok_or("strips is not a list")?;
    let buses = get(&t, "buses", "profile")?.as_array().ok_or("buses is not a list")?;
    let order = match t.get("order") {
        None => RackOrder::default(),
        Some(v) => parse_order(v.as_table().ok_or("order is not a table")?)?,
    };
    let mut app_routes = AppRoutes::new();
    if let Some(v) = t.get("app_routes") {
        for (k, d) in v.as_table().ok_or("app_routes is not a table")? {
            app_routes.insert(k.clone(), d.as_str().ok_or_else(|| format!("app route {k:?} is not a string"))?.to_owned());
        }
    }
    // Program ids saved before the binary was cleaned (chapter 20 §12.1).
    program::clean_app_routes(&mut app_routes);
    Ok(Profile {
        take_default_output: opt_bool(&t, "take_default_output", "profile")?,
        mini_mode: opt_bool(&t, "mini_mode", "profile")?,
        strips: strips.iter().map(parse_strip).collect::<Res<_>>()?,
        buses: buses.iter().map(parse_bus).collect::<Res<_>>()?,
        order,
        app_routes,
    })
}

/// The cleaning every loaded profile gets (chapter 30 §6.1).
pub fn clean_loaded(p: &mut Profile) {
    for s in &mut p.strips {
        s.solo = false;
        s.online = s.kind == StripKind::Virtual;
        repair_bands(&mut s.eq.bands);
    }
    for b in &mut p.buses {
        b.online = true;
    }
    let strip_ids: Vec<u32> = p.strips.iter().map(|s| s.id).collect();
    let bus_ids: Vec<BusId> = p.buses.iter().map(|b| b.id).collect();
    p.order = prune(&p.order, &strip_ids, &bus_ids);
}

/// A profile file's text, parsed and cleaned as on load.
pub fn profile_from_toml(text: &str) -> Result<Profile, LoadError> {
    let mut p = parse_profile(text).map_err(LoadError::Unreadable)?;
    clean_loaded(&mut p);
    Ok(p)
}

/// Writes `bytes` to `<path>.tmp` and renames it over `path`. `before_rename`
/// runs between the two steps (tests use it to look at the temporary file).
pub fn write_atomic_with(path: &Path, bytes: &[u8], before_rename: impl FnOnce(&Path)) -> std::io::Result<()> {
    let mut tmp_name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    before_rename(&tmp);
    if cfg!(windows) {
        rename_retrying(RENAME_TRIES, RENAME_GAP, || fs::rename(&tmp, path))
    } else {
        fs::rename(&tmp, path)
    }
}

/// How often a refused rename is tried on Windows, and how far apart
/// (chapter 70 §4.2).
pub const RENAME_TRIES: u32 = 10;
pub const RENAME_GAP: std::time::Duration = std::time::Duration::from_millis(50);

/// Runs `rename` up to `tries` times, `gap` apart, while it fails because
/// another program holds the target open (an indexer, a scanner, a backup
/// tool). Any other error, or the last refusal, is reported. The temporary
/// file stays for the next write to replace.
pub fn rename_retrying(tries: u32, gap: std::time::Duration, mut rename: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let mut left = tries.max(1);
    loop {
        match rename() {
            Ok(()) => return Ok(()),
            Err(e) if held_open(&e) && left > 1 => {
                left -= 1;
                std::thread::sleep(gap);
            }
            Err(e) => return Err(e),
        }
    }
}

/// Access denied (5), a sharing violation (32) or a lock violation (33).
fn held_open(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::PermissionDenied || (cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33)))
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic_with(path, bytes, |_| {})
}
