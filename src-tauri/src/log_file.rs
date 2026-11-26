//! The log file of the Windows shell (chapter 70 §4.3). A program started
//! from the Start menu has no console, so each launch writes `<app>.log` in
//! the logs folder; the previous launch's file becomes `<app>.1.log`, that
//! one `<app>.2.log`, and so on. Five launches' logs are kept: the current
//! one and the four before it.
//!
//! The rotation and the writer are plain file code and are tested on any
//! platform; only the folder lookup (`logs_dir`) is Windows'.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cachyq_protocol::product::APP;

/// How many launches' logs exist after a rotation: this launch's and the
/// four before it.
pub const KEEP: usize = 5;

/// The file for generation `n` (0 is the current launch's).
pub fn file_name(app: &str, n: usize) -> String {
    if n == 0 {
        format!("{app}.log")
    } else {
        format!("{app}.{n}.log")
    }
}

/// Shifts every log one generation older, dropping what falls past `keep`,
/// so that `<app>.log` is free for the new launch. A missing generation is
/// skipped, not an error; a file that cannot be moved is reported once the
/// rest has been tried.
pub fn rotate(dir: &Path, app: &str, keep: usize) -> io::Result<()> {
    rotate_with(dir, app, keep, |from, to| fs::rename(from, to))
}

/// `rotate` with the move as a parameter, so a test can make it fail. When a
/// file cannot be moved (on Windows a virus scanner or indexer can hold it for
/// a moment) it is copied instead: the new launch truncates `<app>.log`, and
/// the old run's evidence must still exist, as the next generation, by then.
pub fn rotate_with(dir: &Path, app: &str, keep: usize, rename: impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut first_error = None;
    // The oldest kept generation is keep - 1; anything older goes.
    let oldest = keep.saturating_sub(1);
    let mut gone = Vec::new();
    for n in oldest..oldest + 8 {
        gone.push(dir.join(file_name(app, n)));
    }
    for path in gone {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => first_error = first_error.or(Some(e)),
        }
    }
    for n in (0..oldest).rev() {
        let from = dir.join(file_name(app, n));
        let to = dir.join(file_name(app, n + 1));
        match rename(&from, &to) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => match fs::copy(&from, &to) {
                // Copied: the old file stays where it is, to be truncated or
                // replaced next, and nothing was lost.
                Ok(_) => {}
                Err(_) => first_error = first_error.or(Some(e)),
            },
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Rotates, then creates this launch's file.
pub fn open_launch_log(dir: &Path, app: &str, keep: usize) -> io::Result<File> {
    let rotated = rotate(dir, app, keep);
    let file = File::create(dir.join(file_name(app, 0)))?;
    // A rotation that failed part-way still leaves a log to write to.
    if let Err(e) = rotated {
        eprintln!("{app}: could not rotate the old logs: {e}");
    }
    Ok(file)
}

/// Writes every record to the file, and to standard error as well when the
/// program was started from a console.
pub struct Tee {
    file: Mutex<File>,
    stderr: bool,
}

impl Tee {
    pub fn new(file: File, also_stderr: bool) -> Tee {
        Tee { file: Mutex::new(file), stderr: also_stderr }
    }
}

/// `Write` for the logger, sharing one `Tee`.
pub struct TeeWriter(pub Arc<Tee>);

impl Write for TeeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.0.stderr {
            let _ = io::stderr().write_all(buf);
        }
        let mut file = self.0.file.lock().unwrap_or_else(|e| e.into_inner());
        file.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut file = self.0.file.lock().unwrap_or_else(|e| e.into_inner());
        file.flush()
    }
}

/// Whether this launch writes the log file. A plain second launch (the
/// single-instance claim is held and the process is not a restart) hands its
/// arguments over and ends at once; it must not rotate the running instance's
/// live log away, which Windows allows because Rust opens files with
/// delete sharing. A restarted process still rotates: it replaces a process
/// that is about to go, and its predecessor's log is the one to keep as `.1`.
pub fn writes_file(claim_held: bool, restarted: bool) -> bool {
    !claim_held || restarted
}

/// The logs folder: `<Local AppData>\<app>\logs` (chapter 70 §4.1).
pub fn logs_dir_under(local_app_data: &Path) -> PathBuf {
    local_app_data.join(APP).join("logs")
}

/// `<Local AppData>` from the known-folder lookup, never from the
/// environment (chapter 70 §4.1).
#[cfg(windows)]
pub fn local_app_data() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};

    // SAFETY: the returned string is read, then freed once with CoTaskMemFree.
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.as_ptr() as *const _));
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cachyq-shell-test.log-file.{}", std::process::id())).join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn launch(dir: &Path, text: &str) {
        let mut f = open_launch_log(dir, "app", KEEP).unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    fn read(dir: &Path, n: usize) -> String {
        fs::read_to_string(dir.join(file_name("app", n))).unwrap()
    }

    #[test]
    fn the_names_are_app_log_then_app_n_log() {
        assert_eq!(file_name("app", 0), "app.log");
        assert_eq!(file_name("app", 1), "app.1.log");
        assert_eq!(file_name("app", 4), "app.4.log");
    }

    #[test]
    fn a_log_that_cannot_be_moved_is_copied_so_the_new_launch_cannot_truncate_it() {
        let dir = scratch("copy");
        launch(&dir, "launch 1");
        launch(&dir, "launch 2");
        // The next launch cannot move any file (a scanner holds them): each is copied.
        let refuse = |from: &Path, _: &Path| {
            let kind = if from.exists() { io::ErrorKind::PermissionDenied } else { io::ErrorKind::NotFound };
            Err(io::Error::new(kind, "in use"))
        };
        rotate_with(&dir, "app", KEEP, refuse).expect("copying stands in for moving");
        // The new launch then truncates its file, as File::create does.
        fs::write(dir.join("app.log"), "launch 3").unwrap();
        assert_eq!(read(&dir, 1), "launch 2", "the run before is kept as .1");
        assert_eq!(read(&dir, 2), "launch 1", "and the one before that as .2");
        assert_eq!(read(&dir, 0), "launch 3");
    }

    #[test]
    fn the_first_launch_makes_one_file() {
        let dir = scratch("first");
        launch(&dir, "one");
        assert_eq!(names(&dir), ["app.log"]);
        assert_eq!(read(&dir, 0), "one");
    }

    #[test]
    fn each_launch_pushes_the_older_logs_back() {
        let dir = scratch("push");
        launch(&dir, "one");
        launch(&dir, "two");
        launch(&dir, "three");
        assert_eq!(names(&dir), ["app.1.log", "app.2.log", "app.log"]);
        assert_eq!((read(&dir, 0).as_str(), read(&dir, 1).as_str(), read(&dir, 2).as_str()), ("three", "two", "one"));
    }

    #[test]
    fn only_five_launches_are_kept() {
        let dir = scratch("five");
        for i in 1..=8 {
            launch(&dir, &format!("launch {i}"));
        }
        assert_eq!(names(&dir), ["app.1.log", "app.2.log", "app.3.log", "app.4.log", "app.log"]);
        assert_eq!(read(&dir, 0), "launch 8");
        assert_eq!(read(&dir, 4), "launch 4");
    }

    #[test]
    fn an_older_file_beyond_the_limit_is_removed_and_a_gap_is_tolerated() {
        let dir = scratch("gap");
        fs::write(dir.join("app.log"), "now").unwrap();
        fs::write(dir.join("app.2.log"), "two").unwrap();
        fs::write(dir.join("app.4.log"), "four").unwrap();
        fs::write(dir.join("app.6.log"), "six").unwrap();
        launch(&dir, "new");
        assert_eq!(names(&dir), ["app.1.log", "app.3.log", "app.log"]);
        assert_eq!((read(&dir, 1).as_str(), read(&dir, 3).as_str()), ("now", "two"));
    }

    #[test]
    fn the_folder_is_made_when_missing() {
        let dir = scratch("made").join("a").join("logs");
        launch(&dir, "x");
        assert_eq!(read(&dir, 0), "x");
    }

    #[test]
    fn a_plain_second_launch_leaves_the_running_log_alone() {
        assert!(writes_file(false, false), "the first launch");
        assert!(!writes_file(true, false), "a second launch");
        assert!(writes_file(true, true), "a restart replacing the old process");
        assert!(writes_file(false, true));
    }

    #[test]
    fn the_logs_folder_is_under_local_app_data() {
        let base = Path::new("base");
        assert_eq!(logs_dir_under(base), base.join("cachyq-audio-mixer").join("logs"));
    }

    #[test]
    fn the_tee_writes_to_the_file() {
        let dir = scratch("tee");
        let file = File::create(dir.join("t.log")).unwrap();
        let mut w = TeeWriter(Arc::new(Tee::new(file, false)));
        w.write_all(b"hello\n").unwrap();
        w.flush().unwrap();
        assert_eq!(fs::read_to_string(dir.join("t.log")).unwrap(), "hello\n");
    }
}
