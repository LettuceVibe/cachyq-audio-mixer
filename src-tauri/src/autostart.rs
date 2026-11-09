//! The autostart desktop entry (chapter 30 §7.7).

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use cachyq_protocol::product::{APP, APP_NAME};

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

fn nonempty(v: &Option<String>) -> Option<&str> {
    v.as_deref().filter(|s| !s.is_empty())
}

impl AutostartEnv {
    /// This process's environment.
    pub fn from_process() -> Self {
        let var = |k: &str| std::env::var(k).ok();
        AutostartEnv {
            xdg_config_home: var("XDG_CONFIG_HOME"),
            home: var("HOME"),
            flatpak_id: var("FLATPAK_ID"),
            host_xdg_config_home: var("HOST_XDG_CONFIG_HOME"),
            exe: std::env::current_exe().unwrap_or_default(),
        }
    }

    fn flatpak(&self) -> Option<&str> {
        nonempty(&self.flatpak_id)
    }
}

/// The executable path as written after `Exec=`.
pub fn quote_exec(path: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+');
    if !path.is_empty() && path.chars().all(plain) {
        return path.to_string();
    }
    // Two layers of escaping: the Exec quoting rules (a backslash before
    // `"`, `` ` ``, `$` and `\`), then the string-value rule that turns every
    // backslash into two. `%` is a field code, so it is doubled.
    let mut out = String::with_capacity(path.len() + 2);
    out.push('"');
    for c in path.chars() {
        match c {
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Where the entry lives.
pub fn entry_path(env: &AutostartEnv) -> Result<PathBuf, String> {
    let home = nonempty(&env.home).ok_or("HOME is not set")?;
    let (config, file) = match env.flatpak() {
        Some(id) => (nonempty(&env.host_xdg_config_home), format!("{id}.desktop")),
        None => (nonempty(&env.xdg_config_home), format!("{APP}.desktop")),
    };
    let config = config.map(PathBuf::from).unwrap_or_else(|| PathBuf::from(home).join(".config"));
    Ok(config.join("autostart").join(file))
}

/// The entry's text.
pub fn entry_text(env: &AutostartEnv) -> String {
    let exec = match env.flatpak() {
        Some(id) => format!("flatpak run {id} --minimized"),
        None => format!("{} --minimized", quote_exec(&env.exe.to_string_lossy())),
    };
    let mut lines = vec![
        "[Desktop Entry]".to_string(),
        "Type=Application".to_string(),
        format!("Name={APP_NAME}"),
        "Comment=Virtual audio mixer".to_string(),
        format!("Exec={exec}"),
        "Terminal=false".to_string(),
        "X-GNOME-Autostart-enabled=true".to_string(),
    ];
    if let Some(id) = env.flatpak() {
        lines.push(format!("X-Flatpak={id}"));
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// Whether the entry exists.
pub fn get(env: &AutostartEnv) -> Result<bool, String> {
    Ok(entry_path(env)?.exists())
}

/// Writes or removes the entry.
pub fn set(env: &AutostartEnv, on: bool) -> Result<(), String> {
    let path = entry_path(env)?;
    if on {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        cachyq_engine::persist::write_atomic(&path, entry_text(env).as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))
    } else {
        match fs::remove_file(&path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
            _ => Ok(()),
        }
    }
}
