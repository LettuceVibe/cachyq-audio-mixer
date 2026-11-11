//! `work-areas.toml`: the work areas the window has learned by being
//! maximised (chapter 30 §7.18 item 3, owner decision 2026-11-10).
//!
//! GDK3 on Wayland reports no work area (a monitor's work area is its whole
//! geometry), so a panel's space is unknown until the window is maximised
//! there: the compositor then gives it exactly the work area. Those sizes
//! are kept, most recent first, and survive a restart.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Most sizes kept.
pub const MAX_SIZES: usize = 8;
/// Largest dimension accepted, logical px.
pub const MAX_DIMENSION: i64 = 16384;

/// A size is kept when both dimensions are positive and at most 16384.
fn valid(w: i64, h: i64) -> bool {
    (1..=MAX_DIMENSION).contains(&w) && (1..=MAX_DIMENSION).contains(&h)
}

/// Drops bad entries and duplicates (the first one wins), keeps at most 8.
pub fn clean(sizes: &[(i64, i64)]) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = Vec::new();
    for &(w, h) in sizes {
        if !valid(w, h) {
            continue;
        }
        let s = (w as i32, h as i32);
        if !out.contains(&s) {
            out.push(s);
        }
        if out.len() == MAX_SIZES {
            break;
        }
    }
    out
}

/// Puts `size` first (moving it if present, dropping the oldest past 8).
/// Answers whether the list changed.
pub fn learn(list: &mut Vec<(i32, i32)>, size: (i32, i32)) -> bool {
    if list.first() == Some(&size) || !valid(size.0 as i64, size.1 as i64) {
        return false;
    }
    list.retain(|&s| s != size);
    list.insert(0, size);
    list.truncate(MAX_SIZES);
    true
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    #[serde(default)]
    sizes: Vec<toml::Value>,
}

/// The file's text for a list.
pub fn to_toml(list: &[(i32, i32)]) -> String {
    let rows: Vec<String> = list.iter().map(|(w, h)| format!("[{w}, {h}]")).collect();
    format!(
        "# Work areas learned when the window was maximised (logical px); kept by the shell.\nsizes = [{}]\n",
        rows.join(", ")
    )
}

/// The list in a file's text; entries that are not two integers are dropped.
pub fn from_toml(text: &str) -> Result<Vec<(i32, i32)>, String> {
    let record: Record = toml::from_str(text).map_err(|e| e.to_string())?;
    let pairs: Vec<(i64, i64)> = record
        .sizes
        .iter()
        .filter_map(|v| {
            let a = v.as_array()?;
            match a.as_slice() {
                [w, h] => Some((w.as_integer()?, h.as_integer()?)),
                _ => None,
            }
        })
        .collect();
    Ok(clean(&pairs))
}

/// `work-areas.toml` in one configuration directory. Used on the toolkit's
/// main thread only.
#[derive(Debug, Clone)]
pub struct WorkAreasFile {
    dir: PathBuf,
}

impl WorkAreasFile {
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        WorkAreasFile { dir: dir.into() }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join("work-areas.toml")
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The list; empty when the file is absent, and when it does not parse
    /// (the file is then set aside as `work-areas.toml.broken`).
    pub fn load(&self) -> Vec<(i32, i32)> {
        let path = self.path();
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::NotFound => return Vec::new(),
            Err(e) => {
                log::warn!("cannot read {}: {e}", path.display());
                return Vec::new();
            }
        };
        match std::str::from_utf8(&bytes).map_err(|e| e.to_string()).and_then(from_toml) {
            Ok(list) => list,
            Err(e) => {
                log::error!("{} does not parse ({e}); set aside as work-areas.toml.broken", path.display());
                if let Err(e) = fs::rename(&path, self.dir.join("work-areas.toml.broken")) {
                    log::error!("cannot set {} aside: {e}", path.display());
                }
                Vec::new()
            }
        }
    }

    /// Writes the list atomically.
    pub fn save(&self, list: &[(i32, i32)]) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        cachyq_engine::persist::write_atomic(&self.path(), to_toml(list).as_bytes()).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_drops_bad_entries_and_duplicates_and_keeps_eight() {
        let list = clean(&[(1707, 938), (0, 5), (1707, 938), (-1, 3), (16385, 10), (1920, 1080)]);
        assert_eq!(list, [(1707, 938), (1920, 1080)]);
        let many: Vec<(i64, i64)> = (1..=12).map(|i| (100 + i, 100)).collect();
        assert_eq!(clean(&many).len(), MAX_SIZES);
    }

    #[test]
    fn learn_puts_the_size_first_once() {
        let mut list = vec![(1920, 1080)];
        assert!(learn(&mut list, (1707, 938)));
        assert_eq!(list, [(1707, 938), (1920, 1080)]);
        assert!(!learn(&mut list, (1707, 938)), "already first");
        assert!(learn(&mut list, (1920, 1080)));
        assert_eq!(list, [(1920, 1080), (1707, 938)], "moved, not duplicated");
        for i in 0..10 {
            learn(&mut list, (200 + i, 200));
        }
        assert_eq!(list.len(), MAX_SIZES);
        assert_eq!(list[0], (209, 200));
    }

    fn tmp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cachyq-work-areas-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn f29_the_work_areas_file() {
        // (a) No file: empty, and loading creates none.
        let dir = tmp_dir("a");
        let f = WorkAreasFile::at(&dir);
        assert!(f.load().is_empty());
        assert!(!f.path().exists());

        // (b) Save then load: same list, same order, no .tmp left.
        f.save(&[(1707, 938), (1920, 1080)]).unwrap();
        assert_eq!(fs::read_to_string(f.path()).unwrap().lines().last().unwrap(), "sizes = [[1707, 938], [1920, 1080]]");
        assert_eq!(f.load(), [(1707, 938), (1920, 1080)]);
        assert!(!dir.join("work-areas.toml.tmp").exists());

        // (c) Bad entries and a duplicate dropped; the unknown key gone on save.
        fs::write(
            f.path(),
            "sizes = [[1707, 938], [0, 900], [1920, -1], [1.5, 2], [20000, 10], [1920, 1080], [1707, 938], \"x\", [1, 2, 3]]\nother = 1\n",
        )
        .unwrap();
        let list = f.load();
        assert_eq!(list, [(1707, 938), (1920, 1080)]);
        f.save(&list).unwrap();
        assert!(!fs::read_to_string(f.path()).unwrap().contains("other"));

        // (d) Ten distinct pairs: the first 8 in file order.
        let ten: Vec<String> = (0..10).map(|i| format!("[{}, 500]", 1000 + i)).collect();
        fs::write(f.path(), format!("sizes = [{}]", ten.join(", "))).unwrap();
        let list = f.load();
        assert_eq!(list.len(), 8);
        assert_eq!((list[0], list[7]), ((1000, 500), (1007, 500)));

        // (e) Not TOML: empty, set aside, replacing an earlier one.
        fs::write(dir.join("work-areas.toml.broken"), "old").unwrap();
        fs::write(f.path(), "sizes = [[").unwrap();
        assert!(f.load().is_empty());
        assert_eq!(fs::read_to_string(dir.join("work-areas.toml.broken")).unwrap(), "sizes = [[");
        assert!(!f.path().exists());
        let _ = fs::remove_dir_all(&dir);

        // (f) A read-only directory: the save fails (the shell logs a warning).
        let dir = tmp_dir("f");
        fs::create_dir_all(&dir).unwrap();
        let mut perm = fs::metadata(&dir).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&dir, perm.clone()).unwrap();
        let f = WorkAreasFile::at(&dir);
        let result = f.save(&[(1707, 938)]);
        perm.set_readonly(false);
        fs::set_permissions(&dir, perm).unwrap();
        assert!(result.is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
