//! The takeover's port on Windows: every call through the undocumented
//! default-endpoint interface is made by the helper process
//! `cachyq-audio-mixer-policy.exe` (chapter 70 §2.7). The control thread
//! starts it per request, waits at most 2 s, kills it after that, and reads
//! only its exit code. A fault behind the interface then ends the helper,
//! never the engine.
//!
//! Plain `std::process`, so the runner is tested on Linux with scripts in
//! the helper's place.

use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::seams::{PolicyError, PolicyPort, Role};

/// The helper's file name beside the main executable (chapter 70 §5.2).
pub const HELPER_EXE: &str = if cfg!(windows) { "cachyq-audio-mixer-policy.exe" } else { "cachyq-audio-mixer-policy" };

/// The longest wait for one run (chapter 70 §2.7).
pub const HELPER_LIMIT: Duration = Duration::from_secs(2);

/// Where the helper is: beside the main executable (chapter 70 §5.2). A
/// test or example executable sits deeper in the target folder than the
/// binaries, so up to four folders up are tried; the place beside is the
/// answer when none has it.
pub fn helper_beside(exe: &std::path::Path) -> PathBuf {
    let beside = exe.with_file_name(HELPER_EXE);
    exe.ancestors().skip(1).take(5).map(|d| d.join(HELPER_EXE)).find(|p| p.exists()).unwrap_or(beside)
}

pub struct HelperPolicy {
    program: PathBuf,
    /// Arguments before the request's: tests run a script through
    /// `/bin/sh` this way.
    lead: Vec<PathBuf>,
    build: u32,
    limit: Duration,
}

impl HelperPolicy {
    pub fn new(program: PathBuf, build: u32) -> HelperPolicy {
        HelperPolicy { program, lead: Vec::new(), build, limit: HELPER_LIMIT }
    }

    /// A shorter wait, for tests.
    pub fn with_limit(mut self, limit: Duration) -> HelperPolicy {
        self.limit = limit;
        self
    }

    /// Runs the helper once. `Err` says how it ended.
    pub fn run(&self, args: &[&str]) -> Result<(), String> {
        let mut command = Command::new(&self.program);
        command.args(&self.lead).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: the helper is a console program; the mixer
            // has no console, and none may flash up.
            command.creation_flags(0x0800_0000);
        }
        let mut child =
            command.spawn().map_err(|e| format!("the helper {} could not be started: {e}", self.program.display()))?;
        let deadline = Instant::now() + self.limit;
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => return Err(format!("the helper ended with {}", ended(status))),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("the helper did not end within {:?} and was killed", self.limit));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("waiting for the helper failed: {e}"));
                }
            }
        }
    }
}

/// How a process ended, for the log: its exit code (a Windows exception
/// code in hex), or on Unix the signal.
fn ended(status: ExitStatus) -> String {
    if let Some(code) = status.code() {
        return if code < 0 { format!("exit code {:#010x}", code as u32) } else { format!("exit code {code}") };
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return format!("signal {signal}");
        }
    }
    "no exit code".into()
}

fn role_word(r: Role) -> &'static str {
    match r {
        Role::Console => "console",
        Role::Multimedia => "multimedia",
        Role::Communications => "communications",
    }
}

impl PolicyPort for HelperPolicy {
    fn windows_build(&self) -> u32 {
        self.build
    }

    fn detect(&mut self) -> bool {
        match self.run(&["probe"]) {
            Ok(()) => true,
            Err(why) => {
                log::warn!("policy: the probe failed: {why}");
                false
            }
        }
    }

    fn set_default(&mut self, endpoint_id: &str, roles: &[Role]) -> Result<(), PolicyError> {
        let mut args = vec!["set", endpoint_id];
        args.extend(roles.iter().map(|r| role_word(*r)));
        self.run(&args).map_err(PolicyError::Failed)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A script in the helper's place: it writes its arguments to `args`
    /// and then runs `body`. The wait is long (a crash may write a core
    /// dump first); the hang test shortens it. The script is read by
    /// `/bin/sh`, not executed itself: a file just written may still be open
    /// for writing in a child another test thread is forking, and executing
    /// it then fails with "text file busy".
    fn helper(name: &str, body: &str) -> (HelperPolicy, PathBuf) {
        let dir = std::env::temp_dir().join(format!("cachyq-helper-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let args = dir.join("args");
        let script = dir.join(HELPER_EXE);
        std::fs::write(&script, format!("echo \"$@\" > '{}'\n{body}\n", args.display())).unwrap();
        let mut p = HelperPolicy::new(PathBuf::from("/bin/sh"), 26100).with_limit(Duration::from_secs(10));
        p.lead = vec![script];
        (p, args)
    }

    #[test]
    fn a_set_runs_the_helper_once_for_all_roles() {
        let (mut p, args) = helper("set", "exit 0");
        assert!(p.detect());
        assert_eq!(std::fs::read_to_string(&args).unwrap().trim(), "probe");
        p.set_default("{0.0.0.00000000}.{a}", &Role::ALL).unwrap();
        assert_eq!(
            std::fs::read_to_string(&args).unwrap().trim(),
            "set {0.0.0.00000000}.{a} console multimedia communications"
        );
    }

    #[test]
    fn a_failing_helper_is_reported_with_its_exit_code() {
        let (mut p, _) = helper("fail", "exit 3");
        assert!(!p.detect());
        let Err(PolicyError::Failed(why)) = p.set_default("x", &[Role::Console]) else { panic!("it failed") };
        assert!(why.contains("exit code 3"), "{why}");
    }

    #[test]
    fn a_crashing_helper_is_a_failure_not_a_crash() {
        let (mut p, _) = helper("crash", "kill -SEGV $$");
        let Err(PolicyError::Failed(why)) = p.set_default("x", &[Role::Console]) else { panic!("it failed") };
        assert!(why.contains("signal 11"), "{why}");
    }

    #[test]
    fn a_hung_helper_is_killed_at_the_limit() {
        let (p, _) = helper("hang", "exec sleep 30");
        let mut p = p.with_limit(Duration::from_millis(300));
        let t = Instant::now();
        let Err(PolicyError::Failed(why)) = p.set_default("x", &[Role::Console]) else { panic!("it failed") };
        assert!(why.contains("killed"), "{why}");
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    }

    #[test]
    fn a_missing_helper_cannot_be_started() {
        let mut p = HelperPolicy::new(PathBuf::from("/nonexistent/cachyq-audio-mixer-policy"), 1);
        assert!(!p.detect());
        let Err(PolicyError::Failed(why)) = p.set_default("x", &[Role::Console]) else { panic!("it failed") };
        assert!(why.contains("could not be started"), "{why}");
    }

    #[test]
    fn the_helper_is_found_beside_or_above_the_executable() {
        let (p, _) = helper("found", "exit 0");
        let script = p.lead[0].clone();
        let dir = script.parent().unwrap().to_path_buf();
        let deep = dir.join("build").join("x").join("out");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(helper_beside(&deep.join("test.exe")), script);
        assert_eq!(helper_beside(&dir.join("main")), script);
        let empty = std::env::temp_dir().join("cachyq-helper-none").join("bin");
        assert_eq!(helper_beside(&empty.join("main")), empty.join(HELPER_EXE), "beside, when none is found");
    }

    #[test]
    fn exit_codes_read_as_windows_writes_them() {
        assert_eq!(HELPER_LIMIT, Duration::from_secs(2));
        // An access violation's code, as a negative i32.
        assert_eq!(format!("{:#010x}", -1073741819i32 as u32), "0xc0000005");
    }
}

/// WIN-13's real-helper part, through this runner: needs the helper built
/// in the same target folder (`cargo build -p cachyq-policy-helper`); says
/// so and passes when it is not there.
#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    fn real_helper() -> Option<PathBuf> {
        let path = helper_beside(&std::env::current_exe().ok()?);
        path.exists().then_some(path)
    }

    #[test]
    fn the_real_helpers_crash_and_hang_are_failures() {
        let Some(path) = real_helper() else {
            eprintln!("{HELPER_EXE} is not built; skipped");
            return;
        };
        // The crash gets a long limit: Windows' crash handling can take
        // more than 2 s on a busy machine (seen once in a full run), and
        // then the kill, not the crash, would end it.
        let mut slow = HelperPolicy::new(path.clone(), 0).with_limit(Duration::from_secs(10));
        std::env::set_var("CACHYQ_POLICY_FAULT", "crash");
        let crash = slow.set_default("x", &[Role::Console]);
        let mut p = HelperPolicy::new(path, 0);
        std::env::set_var("CACHYQ_POLICY_FAULT", "hang");
        let t = Instant::now();
        let hang = p.set_default("x", &[Role::Console]);
        let waited = t.elapsed();
        std::env::remove_var("CACHYQ_POLICY_FAULT");
        let Err(PolicyError::Failed(why)) = crash else { panic!("the crash is a failure") };
        assert!(why.contains("exit code 0xc0000005"), "{why}");
        let Err(PolicyError::Failed(why)) = hang else { panic!("the hang is a failure") };
        assert!(why.contains("killed"), "{why}");
        assert!(waited >= HELPER_LIMIT && waited < HELPER_LIMIT + Duration::from_secs(1), "{waited:?}");
        // An id the interface refuses is a plain failure.
        let Err(PolicyError::Failed(why)) = p.set_default("no such endpoint", &[Role::Console]) else {
            panic!("a refused id fails")
        };
        assert!(why.contains("exit code 1"), "{why}");
    }
}
