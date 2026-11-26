//! Step 3 of the Windows port on the test machine (tier V): the real engine
//! on the installed driver, driven through its commands, with Windows' own
//! endpoint list read through `cachyq-vadctl` (built beside this example).
//! It prints what it measures next to the limits of chapter 90's rows.
//!
//! Run from the repository's root with `CACHYQ_TEST_DRIVER=1` and someone
//! logged on at the desktop:
//!
//! `cargo run -p cachyq-engine --example win_step3 -- win03 win04 win06 win28 [wait-min N win28]`
//!
//! `win32` runs WIN-32 through the engine.
//! `hold DIR MIN` runs an engine on an existing test folder for MIN minutes.
//! `soak-layout` writes WIN-10's layout into a fresh test folder, through
//! the engine's own commands, for the app to open with that folder.
//!
//! Each row starts its own engine on a fresh test folder (`CACHYQ_CONFIG_DIR`
//! with the test marker); `win28` after `wait-min` reuses the engine that the
//! previous `win28` left running, so the second run is the one-hour case.

#[cfg(windows)]
fn main() {
    std::process::exit(step3::run());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

#[cfg(windows)]
mod step3 {
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::Mutex;
    use std::thread;
    use std::time::{Duration, Instant, SystemTime};

    use cachyq_engine::engine::{self, EngineHandle};
    use cachyq_engine::steps::StartStep;
    use cachyq_protocol::{AppState, BusId, EngineCommand, EngineEvent, StripKind, Target};


    static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

    struct Logger;
    impl log::Log for Logger {
        fn enabled(&self, m: &log::Metadata) -> bool {
            m.level() <= log::Level::Info
        }
        fn log(&self, r: &log::Record) {
            if self.enabled(r.metadata()) {
                let line = format!("{} {}", r.level(), r.args());
                println!("    log: {line}");
                LINES.lock().unwrap().push(line);
            }
        }
        fn flush(&self) {}
    }

    fn logged(needle: &str) -> usize {
        LINES.lock().unwrap().iter().filter(|l| l.contains(needle)).count()
    }

    static mut FAILED: u32 = 0;

    fn check(ok: bool, what: &str) {
        println!("  {} {what}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            unsafe { FAILED += 1 };
        }
    }

    // ---- the driver's endpoints, as Windows lists them --------------------

    #[derive(Clone, Debug, PartialEq)]
    struct Ep {
        render: bool,
        state: String,
        id: String,
        name: String,
    }

    fn vadctl_path() -> PathBuf {
        std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().join("cachyq-vadctl.exe")
    }

    fn vadctl(args: &[&str]) -> String {
        let out = Command::new(vadctl_path()).args(args).output().expect("cachyq-vadctl runs");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn vadctl_child(args: &[&str]) -> Child {
        Command::new(vadctl_path()).args(args).stdout(Stdio::piped()).spawn().expect("cachyq-vadctl starts")
    }

    /// Every endpoint of the driver in every state ("CachyQ (label)").
    fn driver_eps() -> Vec<Ep> {
        vadctl(&["list"])
            .lines()
            .filter_map(|l| {
                let (left, name) = l.split_once(" | ")?;
                let mut w = left.split_whitespace();
                let render = w.next()? == "render";
                let state = w.next()?.to_owned();
                let id = w.next()?.to_owned();
                name.starts_with("CachyQ (").then(|| Ep { render, state, id, name: name.to_owned() })
            })
            .collect()
    }

    fn active() -> Vec<Ep> {
        driver_eps().into_iter().filter(|e| e.state == "active").collect()
    }

    fn wait_eps(what: &str, within: Duration, f: impl Fn(&[Ep]) -> bool) -> Option<Duration> {
        let t = Instant::now();
        loop {
            if f(&active()) {
                return Some(t.elapsed());
            }
            if t.elapsed() > within {
                println!("  (gave up waiting for {what} after {within:?})");
                return None;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    // ---- the engine ----------------------------------------------------------

    fn fresh_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cachyq-audio-mixer-test.{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn spawn_in(dir: &Path) -> EngineHandle {
        std::env::set_var("CACHYQ_CONFIG_DIR", dir);
        engine::spawn()
    }

    fn next_state(h: &EngineHandle, within: Duration) -> Option<AppState> {
        let deadline = Instant::now() + within;
        loop {
            match h.evt_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(EngineEvent::State(s)) => return Some(s),
                Ok(_) => continue,
                Err(_) => return None,
            }
        }
    }

    fn state_where(h: &EngineHandle, what: &str, within: Duration, f: impl Fn(&AppState) -> bool) -> Option<AppState> {
        let deadline = Instant::now() + within;
        while let Some(s) = next_state(h, deadline.saturating_duration_since(Instant::now())) {
            if f(&s) {
                return Some(s);
            }
        }
        println!("  (no snapshot with {what} within {within:?})");
        None
    }

    fn shutdown(h: EngineHandle) -> Duration {
        let t = Instant::now();
        let _ = h.cmd_tx.send(EngineCommand::Shutdown);
        loop {
            match h.evt_rx.recv_timeout(Duration::from_secs(10)) {
                Ok(_) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return t.elapsed(),
                Err(_) => {
                    println!("  the event stream did not end within 10 s");
                    return t.elapsed();
                }
            }
        }
    }

    /// What the mixer should have at the driver: (render labels, capture labels).
    fn expected(s: &AppState) -> (Vec<String>, Vec<String>) {
        let strips = s.strips.iter().filter(|x| x.kind == StripKind::Virtual).map(|x| format!("CachyQ ({})", x.label)).collect();
        let buses = s
            .buses
            .iter()
            .filter(|b| !b.id.is_a())
            .map(|b| format!("CachyQ ({})", b.label))
            .collect();
        (strips, buses)
    }

    fn matches_mixer(eps: &[Ep], s: &AppState) -> bool {
        let (r, c) = expected(s);
        let mut rr: Vec<_> = eps.iter().filter(|e| e.render).map(|e| e.name.clone()).collect();
        let mut cc: Vec<_> = eps.iter().filter(|e| !e.render).map(|e| e.name.clone()).collect();
        let (mut r, mut c) = (r, c);
        rr.sort();
        cc.sort();
        r.sort();
        c.sort();
        rr == r && cc == c
    }

    fn files(dir: &Path) -> Vec<(PathBuf, SystemTime)> {
        let mut v = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                    v.push((p, m));
                }
            }
        }
        v.sort();
        v
    }

    // ---- the rows --------------------------------------------------------------

    fn win03() {
        println!("== WIN-03: endpoints follow the mixer (not after a machine restart: noted)");
        let before = driver_eps();
        let listed: Vec<_> = before.iter().filter(|e| e.state != "notpresent").collect();
        println!("  before the app: {} driver endpoint record(s), {} of them not present", before.len(), before.len() - listed.len());
        check(listed.is_empty(), &format!("before the app: no driver endpoint active, disabled or unplugged ({listed:?})"));
        let dir = fresh_dir("win03");
        let t0 = Instant::now();
        let h = spawn_in(&dir);
        let Some(first) = next_state(&h, Duration::from_secs(20)) else {
            check(false, "a first snapshot");
            return;
        };
        let snap = t0.elapsed();
        println!("  first snapshot {snap:?} after the spawn");
        let t1 = Instant::now();
        let took = wait_eps("the starter layout's endpoints", Duration::from_secs(10), |e| matches_mixer(e, &first));
        check(took.is_some_and(|d| d <= Duration::from_secs(1)), &format!("one endpoint per virtual strip and B bus, named CachyQ (label), within 1 s of the first snapshot: {took:?}"));
        let eps = active();
        let (r, c) = expected(&first);
        println!("  render: {r:?}; capture: {c:?}");
        check(eps.iter().filter(|e| e.render).count() == r.len() && eps.iter().filter(|e| !e.render).count() == c.len(), "render for strips, capture for B buses; none for hardware strips or A buses");
        let _ = t1;

        let n = first.strips.len();
        h.cmd_tx.send(EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false }).unwrap();
        let Some(more) = state_where(&h, "one strip more", Duration::from_secs(5), |s| s.strips.len() == n + 1) else { return };
        let t = Instant::now();
        let took = wait_eps("the new strip's endpoint", Duration::from_secs(15), |e| matches_mixer(e, &more));
        println!("  added virtual strip {:?}: endpoint active after {took:?} (limit 1 s, 10 s for a key never created before)", more.strips.last().unwrap().label);
        check(took.is_some_and(|d| d <= Duration::from_secs(10)), "the added strip's endpoint appears");
        let _ = t;

        let nb = more.buses.len();
        h.cmd_tx.send(EngineCommand::AddBusPair).unwrap();
        let Some(pair) = state_where(&h, "a bus pair more", Duration::from_secs(5), |s| s.buses.len() == nb + 2) else { return };
        let took = wait_eps("the new B bus's endpoint", Duration::from_secs(15), |e| matches_mixer(e, &pair));
        println!("  added bus pair: the B bus's capture endpoint active after {took:?}; the A bus has none");
        check(took.is_some_and(|d| d <= Duration::from_secs(10)), "the added B bus's endpoint appears, none for the A bus");

        let gone = pair.strips.last().unwrap().id;
        h.cmd_tx.send(EngineCommand::RemoveStrip { strip: gone }).unwrap();
        let Some(less) = state_where(&h, "the strip removed", Duration::from_secs(5), |s| s.strips.iter().all(|x| x.id != gone)) else { return };
        let took = wait_eps("the removed strip's endpoint to go", Duration::from_secs(5), |e| matches_mixer(e, &less));
        println!("  removed strip: its endpoint inactive after {took:?} (limit 1 s)");
        check(took.is_some_and(|d| d <= Duration::from_secs(1)), "the removed strip's endpoint goes within 1 s");
        let not_active: Vec<_> = driver_eps().into_iter().filter(|e| e.state != "active").map(|e| format!("{} {}", e.state, e.name)).collect();
        println!("  driver endpoints listed in other states now: {not_active:?}");

        let down = shutdown(h);
        let t = Instant::now();
        let took = wait_eps("no active driver endpoint", Duration::from_secs(5), |e| e.is_empty());
        println!("  shutdown: stream ended after {down:?}; no driver endpoint active {took:?} later");
        check(took.is_some_and(|d| d <= Duration::from_secs(1)), "after quit, no driver endpoint active within 1 s");
        let _ = t;
    }

    fn win04() {
        println!("== WIN-04: a rename keeps the endpoint id; restarts keep every id");
        let dir = fresh_dir("win04");
        let h = spawn_in(&dir);
        let Some(first) = next_state(&h, Duration::from_secs(20)) else {
            check(false, "a first snapshot");
            return;
        };
        wait_eps("the starter endpoints", Duration::from_secs(10), |e| matches_mixer(e, &first));
        let Some(music) = first.strips.iter().find(|s| s.label == "Music").cloned() else {
            check(false, "a strip named Music in the starter layout");
            return;
        };
        let id_before = active().into_iter().find(|e| e.name == "CachyQ (Music)").map(|e| e.id);
        let player = vadctl_child(&["play", "CachyQ (Music)", "4000"]);
        thread::sleep(Duration::from_millis(500));
        h.cmd_tx.send(EngineCommand::SetLabel { target: Target::Strip(music.id), label: "Tunes".into() }).unwrap();
        let t = Instant::now();
        let took = wait_eps("CachyQ (Tunes)", Duration::from_secs(5), |e| e.iter().any(|x| x.name == "CachyQ (Tunes)"));
        let id_after = active().into_iter().find(|e| e.name == "CachyQ (Tunes)").map(|e| e.id);
        println!("  rename: listed as CachyQ (Tunes) after {took:?} (limit 1 s); id before {id_before:?}, after {id_after:?}");
        check(took.is_some_and(|d| d <= Duration::from_secs(1)), "renamed within 1 s");
        check(id_before.is_some() && id_before == id_after, "the same endpoint id");
        let _ = t;
        let out = player.wait_with_output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        println!("  the player across the rename said: {}", out.trim().replace('\n', " / "));
        let t = Instant::now();
        let replay = vadctl(&["play", "CachyQ (Tunes)", "1000"]);
        println!("  a player opened on the renamed endpoint {:?} after the rename: {}", t.elapsed(), replay.trim().replace('\n', " / "));
        check(!replay.contains("rror") && !replay.contains("no active"), "a player plays into the renamed endpoint (opened anew; the tool does not reopen by itself)");

        let ids = |v: &[Ep]| {
            let mut x: Vec<_> = v.iter().map(|e| (e.name.clone(), e.id.clone())).collect();
            x.sort();
            x
        };
        let base = ids(&active());
        let not_present = |v: &[Ep]| v.iter().filter(|e| e.state.contains("present") || e.state == "notpresent").count();
        let np0 = not_present(&driver_eps());
        shutdown(h);
        let mut same = true;
        let mut np = Vec::new();
        for i in 0..10 {
            let h = spawn_in(&dir);
            let Some(s) = next_state(&h, Duration::from_secs(20)) else {
                check(false, &format!("restart {} snapshot", i + 1));
                return;
            };
            wait_eps("the endpoints", Duration::from_secs(10), |e| matches_mixer(e, &s));
            let now = ids(&active());
            if now != base {
                same = false;
                println!("  restart {}: ids differ: {now:?}", i + 1);
            }
            shutdown(h);
            wait_eps("none active", Duration::from_secs(5), |e| e.is_empty());
            np.push(not_present(&driver_eps()));
        }
        check(same, "after each of ten restarts every driver endpoint has the same id");
        println!("  driver endpoint records not present: {np0} before, then {np:?}");
        check(np.iter().all(|n| *n <= np0.max(np[0])), "the not-present records do not grow across ten restarts");
    }

    fn win06() {
        println!("== WIN-06: engine 2 in the same process; the handle held by another");
        let dir = fresh_dir("win06");
        let h1 = spawn_in(&dir);
        let Some(s) = next_state(&h1, Duration::from_secs(20)) else {
            check(false, "engine 1's snapshot");
            return;
        };
        wait_eps("engine 1's endpoints", Duration::from_secs(10), |e| matches_mixer(e, &s));
        let down = shutdown(h1);
        let left = active().len();
        let lag = wait_eps("Windows to list none active", Duration::from_secs(5), |e| e.is_empty());
        println!("  engine 1's stream ended after {down:?}; Windows still listed {left} active then, none {lag:?} later");
        check(lag.is_some_and(|d| d <= Duration::from_secs(1)), "after engine 1's stream ends Windows lists none of its endpoints within 1 s (the driver had completed every removal before the stream ended)");
        let t = Instant::now();
        let h2 = spawn_in(&dir);
        let s2 = next_state(&h2, Duration::from_secs(20));
        println!("  engine 2's first snapshot {:?} after its spawn", t.elapsed());
        check(s2.is_some_and(|s| wait_eps("engine 2's endpoints", Duration::from_secs(5), |e| matches_mixer(e, &s)).is_some()), "engine 2 opens the handle at once and makes its endpoints");
        shutdown(h2);

        for (hold, gives_up) in [(1000u64, false), (5000, true)] {
            let mut holder = vadctl_child(&["open", "wait", &hold.to_string(), "close"]);
            thread::sleep(Duration::from_millis(200));
            let t = Instant::now();
            let h = spawn_in(&dir);
            let s = next_state(&h, Duration::from_secs(15));
            let took = t.elapsed();
            let failure = h.steps.failure();
            println!("  handle held {hold} ms: snapshot {:?} after {took:?}; start failure {failure:?}", s.is_some());
            if gives_up {
                check(s.is_none() && failure.is_some() && took < Duration::from_millis(3500), "held 5 s: the engine gives up after about 2 s");
            } else {
                check(s.is_some() && took >= Duration::from_millis(600), "held 1 s: the engine starts after the release");
            }
            shutdown(h);
            let _ = holder.wait();
        }
    }

    const DEVCON: &str = r"C:\Program Files (x86)\Windows Kits\10\Tools\10.0.26100.0\x64\devcon.exe";

    /// Disables or enables the driver's root device, as Device Manager does
    /// (needs an elevated process).
    fn set_root(enable: bool) -> String {
        let verb = if enable { "enable" } else { "disable" };
        let out = Command::new(DEVCON).args([verb, "Root\\cachyqvad"]).output().expect("devcon runs");
        String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", " / ")
    }

    fn status_root() -> String {
        let out = Command::new(DEVCON).args(["status", "Root\\cachyqvad"]).output().expect("devcon runs");
        String::from_utf8_lossy(&out.stdout).lines().nth(2).unwrap_or("").trim().to_owned()
    }

    /// The files once they have not changed for 6 s: longer than the
    /// engine's 5-second save check, so a start-up's own saves are over.
    fn settled_files(dir: &Path) -> Vec<(PathBuf, SystemTime)> {
        let mut seen = files(dir);
        loop {
            thread::sleep(Duration::from_secs(6));
            let now = files(dir);
            if now == seen {
                return now;
            }
            seen = now;
        }
    }

    fn win28(h: &EngineHandle, dir: &Path, started: Instant, run: u32, last: &AppState) {
        println!("== WIN-28 run {run}: the root device disabled and enabled, {:?} after the engine started", started.elapsed());
        let all_on = |s: &AppState| s.strips.iter().filter(|x| x.kind == StripKind::Virtual).all(|x| x.online);
        let s = if all_on(last) {
            last.clone()
        } else {
            let Some(s) = state_where(h, "everything online", Duration::from_secs(10), all_on) else { return };
            s
        };
        let (strip1, _) = expected(&s);
        let ids_before: Vec<_> = {
            let mut v: Vec<_> = active().into_iter().map(|e| (e.name, e.id)).collect();
            v.sort();
            v
        };
        let files_before = settled_files(dir);
        let texts_before: Vec<(PathBuf, String)> =
            files_before.iter().map(|(p, _)| (p.clone(), std::fs::read_to_string(p).unwrap_or_default())).collect();
        // The row disables the root device with no stream running on it.
        println!("  disable: {}", set_root(false));
        let off = state_where(h, "every virtual strip and B bus offline", Duration::from_secs(10), |s| {
            s.strips.iter().filter(|x| x.kind == StripKind::Virtual).all(|x| !x.online)
                && s.buses.iter().filter(|b| !b.id.is_a()).all(|b| !b.online)
        });
        check(off.is_some(), "after the disable every virtual strip and B bus is offline");
        println!("  root device: {}", status_root());
        let lines_before = logged("the driver's root device started again");
        println!("  enable: {}", set_root(true));
        let t = Instant::now();
        let on = state_where(h, "every virtual strip and B bus online", Duration::from_secs(10), |s| {
            s.strips.iter().filter(|x| x.kind == StripKind::Virtual).all(|x| x.online)
                && s.buses.iter().filter(|b| !b.id.is_a()).all(|b| b.online)
        });
        let took = t.elapsed();
        println!("  online again after {took:?} (limit 3 s); root device: {}", status_root());
        check(on.is_some() && took <= Duration::from_secs(3), "within 3 s of the enable every virtual strip and B bus is online");
        check(logged("the driver's root device started again") > lines_before, "the engine logged the reopen");
        check(logged("could not be opened again") == 0, "no failed reopen");
        thread::sleep(Duration::from_millis(500));
        let ids_after: Vec<_> = {
            let mut v: Vec<_> = active().into_iter().map(|e| (e.name, e.id)).collect();
            v.sort();
            v
        };
        check(ids_before == ids_after, "the same endpoint ids as before");
        let replay = vadctl(&["play", &strip1[0], "1000"]);
        println!("  a player on {} afterwards: {}", strip1[0], replay.trim().replace('\n', " / "));
        check(!replay.contains("rror") && !replay.contains("no active"), "the player can open strip 1 again");
        let files_after = files(dir);
        let changed: Vec<_> = files_after.iter().filter(|f| !files_before.contains(f)).map(|f| f.0.display().to_string()).collect();
        check(changed.is_empty(), &format!("nothing was saved because of it (changed: {changed:?})"));
        for (p, before) in &texts_before {
            let after = std::fs::read_to_string(p).unwrap_or_default();
            if &after != before {
                let b: Vec<&str> = before.lines().collect();
                let a: Vec<&str> = after.lines().collect();
                println!("  {} changed:", p.display());
                for l in b.iter().filter(|l| !a.contains(l)) {
                    println!("    - {l}");
                }
                for l in a.iter().filter(|l| !b.contains(l)) {
                    println!("    + {l}");
                }
            }
        }
    }

    /// WIN-10's layout (chapter 90): the starter layout plus two more
    /// virtual strips and B2; the reference chain of 9.2 (strip 1 routed to
    /// B1 only, transparent, B1's limiter off); the last virtual strip routed
    /// to A1 only, for the second player. Saved in a fresh test folder.
    fn soak_layout() {
        println!("== WIN-10's layout");
        let dir = fresh_dir("soak");
        let h = spawn_in(&dir);
        let Some(first) = next_state(&h, Duration::from_secs(20)) else {
            check(false, "a first snapshot");
            return;
        };
        let virtuals = |s: &AppState| s.strips.iter().filter(|x| x.kind == StripKind::Virtual).count();
        let starter = virtuals(&first);
        for _ in 0..2 {
            h.cmd_tx.send(EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false }).unwrap();
        }
        let b2 = BusId::b(2);
        if !first.buses.iter().any(|b| b.id == b2) {
            h.cmd_tx.send(EngineCommand::AddBus { bus: b2 }).unwrap();
        }
        let Some(s) = state_where(&h, "two more virtual strips and B2", Duration::from_secs(10), |s| {
            virtuals(s) == starter + 2 && s.buses.iter().any(|b| b.id == b2)
        }) else {
            check(false, "two more virtual strips and B2");
            shutdown(h);
            return;
        };
        let mut vs = s.strips.iter().filter(|x| x.kind == StripKind::Virtual);
        let strip1 = vs.next().unwrap().clone();
        let second = s.strips.iter().filter(|x| x.kind == StripKind::Virtual).last().unwrap().clone();
        let b1 = BusId::b(1);
        let a1 = BusId::a(1);
        for (strip, only) in [(&strip1, b1), (&second, a1)] {
            for bus in s.buses.iter().map(|b| b.id) {
                h.cmd_tx.send(EngineCommand::SetRoute { strip: strip.id, bus, on: bus == only }).unwrap();
            }
            h.cmd_tx.send(EngineCommand::SetGain { target: Target::Strip(strip.id), db: 0.0 }).unwrap();
            h.cmd_tx.send(EngineCommand::SetMute { target: Target::Strip(strip.id), on: false }).unwrap();
            let mut gate = strip.gate.clone();
            gate.enabled = false;
            let mut comp = strip.comp.clone();
            comp.enabled = false;
            let mut eq = strip.eq.clone();
            eq.enabled = false;
            h.cmd_tx.send(EngineCommand::SetGate { strip: strip.id, gate }).unwrap();
            h.cmd_tx.send(EngineCommand::SetComp { strip: strip.id, comp }).unwrap();
            h.cmd_tx.send(EngineCommand::SetEq { strip: strip.id, eq }).unwrap();
        }
        // Only strip 1 reaches B1: the test VM's line input carries sound,
        // and the starter layout routes its strip to B1.
        for other in s.strips.iter().filter(|x| x.id != strip1.id) {
            h.cmd_tx.send(EngineCommand::SetRoute { strip: other.id, bus: b1, on: false }).unwrap();
        }
        let bus1 = s.buses.iter().find(|b| b.id == b1).expect("B1").clone();
        let mut limiter = bus1.limiter.clone();
        limiter.enabled = false;
        h.cmd_tx.send(EngineCommand::SetLimiter { bus: b1, limiter }).unwrap();
        h.cmd_tx.send(EngineCommand::SetGain { target: Target::Bus(b1), db: 0.0 }).unwrap();
        h.cmd_tx.send(EngineCommand::SetMute { target: Target::Bus(b1), on: false }).unwrap();
        let done = state_where(&h, "the reference chain", Duration::from_secs(10), |s| {
            let st = |id| s.strips.iter().find(|x| x.id == id).unwrap();
            let one = st(strip1.id);
            let two = st(second.id);
            let only = |x: &cachyq_protocol::StripState, bus: BusId| x.routes.iter().all(|(b, on)| *on == (*b == bus));
            let bus = s.buses.iter().find(|b| b.id == b1).unwrap();
            let alone = s.strips.iter().all(|x| x.id == strip1.id || !x.routes.get(&b1).copied().unwrap_or(false));
            alone && only(one, b1) && only(two, a1) && !one.gate.enabled && !one.comp.enabled && !one.eq.enabled && !bus.limiter.enabled
        });
        check(done.is_some(), "the reference chain (strip 1 alone on B1) and the second player's strip are set");
        // The debounced save runs 5 s after the last change.
        let files = settled_files(&dir);
        check(!files.is_empty(), "the layout is saved");
        shutdown(h);
        println!("  folder: {}", dir.display());
        println!("  strip 1 (player 1, 1 kHz, to B1): CachyQ ({})", strip1.label);
        println!("  second player's strip (440 Hz, to A1): CachyQ ({})", second.label);
        println!("  recorder: CachyQ ({})", bus1.label);
    }

    /// WIN-32 through the engine (chapter 90): strip 1 routed to B1 and B2
    /// only, transparent, both limiters off. On each B bus Windows lists no
    /// effect switched on; a 1 kHz tone at 0.5 recorded in default and raw
    /// mode peaks within 0.1 dB of 0.5 and of each other after 500 ms; and
    /// single-sample impulses from one player arrive within 0.1 dB of 0.5 in
    /// both modes, at the same place in their period within 48 frames
    /// (Windows refuses two streams at once on one of the driver's capture
    /// endpoints, so the two recorders run one after the other).
    fn win32() {
        println!("== WIN-32: no Windows processing on capture, through the engine");
        let dir = fresh_dir("win32");
        let h = spawn_in(&dir);
        let Some(s) = next_state(&h, Duration::from_secs(20)) else {
            check(false, "a first snapshot");
            return;
        };
        let strip1 = s.strips.iter().find(|x| x.kind == StripKind::Virtual).unwrap().clone();
        let bs: Vec<_> = s.buses.iter().filter(|b| !b.id.is_a()).take(2).cloned().collect();
        check(bs.len() == 2, "two B buses");
        for other in s.strips.iter() {
            for bus in s.buses.iter().map(|b| b.id) {
                let on = other.id == strip1.id && bs.iter().any(|b| b.id == bus);
                h.cmd_tx.send(EngineCommand::SetRoute { strip: other.id, bus, on }).unwrap();
            }
        }
        h.cmd_tx.send(EngineCommand::SetGain { target: Target::Strip(strip1.id), db: 0.0 }).unwrap();
        let (mut gate, mut comp, mut eq) = (strip1.gate.clone(), strip1.comp.clone(), strip1.eq.clone());
        gate.enabled = false;
        comp.enabled = false;
        eq.enabled = false;
        h.cmd_tx.send(EngineCommand::SetGate { strip: strip1.id, gate }).unwrap();
        h.cmd_tx.send(EngineCommand::SetComp { strip: strip1.id, comp }).unwrap();
        h.cmd_tx.send(EngineCommand::SetEq { strip: strip1.id, eq }).unwrap();
        for b in &bs {
            let mut limiter = b.limiter.clone();
            limiter.enabled = false;
            h.cmd_tx.send(EngineCommand::SetLimiter { bus: b.id, limiter }).unwrap();
            h.cmd_tx.send(EngineCommand::SetGain { target: Target::Bus(b.id), db: 0.0 }).unwrap();
            h.cmd_tx.send(EngineCommand::SetMute { target: Target::Bus(b.id), on: false }).unwrap();
        }
        let ids: Vec<BusId> = bs.iter().map(|b| b.id).collect();
        let set = state_where(&h, "the WIN-32 chain", Duration::from_secs(10), |s| {
            let one = s.strips.iter().find(|x| x.id == strip1.id).unwrap();
            let alone = s.strips.iter().all(|x| x.id == strip1.id || ids.iter().all(|b| !x.routes.get(b).copied().unwrap_or(false)));
            alone
                && one.routes.iter().all(|(b, on)| *on == ids.contains(b))
                && !one.gate.enabled
                && s.buses.iter().filter(|b| ids.contains(&b.id)).all(|b| !b.limiter.enabled)
        });
        check(set.is_some(), "strip 1 alone on B1 and B2, transparent, limiters off");
        let player = format!("CachyQ ({})", strip1.label);
        let peak = |out: &str| -> Option<f64> {
            let at = out.find("peak: ")? + 6;
            out[at..].split(',').next()?.trim().parse::<f64>().ok()
        };
        let db = |a: f64, b: f64| 20.0 * (a / b).log10();
        for b in &bs {
            let bus = format!("CachyQ ({})", b.label);
            println!("  -- {bus}");
            let effects = vadctl(&["effects", &bus]);
            print!("{}", effects.lines().map(|l| format!("  {l}\n")).collect::<String>());
            check(!effects.lines().any(|l| l.contains(": on")), &format!("{bus}: Windows lists no effect switched on"));

            let mut tone = vadctl_child(&["play", &player, "9000"]);
            thread::sleep(Duration::from_millis(1000));
            let default = vadctl(&["rec-after", &bus, "2500", "500"]);
            let raw_out = Command::new(vadctl_path())
                .args(["rec-after", &bus, "2500", "500"])
                .env("CACHYQ_VADCTL_RAW", "capture")
                .output()
                .expect("cachyq-vadctl runs");
            let raw = String::from_utf8_lossy(&raw_out.stdout).into_owned();
            let _ = tone.wait();
            match (peak(&default), peak(&raw)) {
                (Some(d), Some(r)) => {
                    println!("  tone: default mode peaks at {d:.5} ({:+.3} dB), raw at {r:.5} ({:+.3} dB)", db(d, 0.5), db(r, 0.5));
                    check(db(r, 0.5).abs() <= 0.1, &format!("{bus}: the raw recording's tone within 0.1 dB of 0.5"));
                    check(db(d, 0.5).abs() <= 0.1 && db(d, r).abs() <= 0.1, &format!("{bus}: the default recording's tone within 0.1 dB of 0.5 and of the raw one"));
                }
                other => check(false, &format!("{bus}: both recordings measured ({other:?}): {default} / {raw}")),
            }

            let impulses = vadctl(&["places", &player, &bus, "300", "3000"]);
            for line in impulses.lines().filter(|l| l.starts_with("places") || l.starts_with("ok") || l.starts_with("FAIL")) {
                println!("  {line}");
            }
            check(
                impulses.contains(" 0 failed") && impulses.contains("ok    default-mode impulses at the same place"),
                &format!("{bus}: single-sample impulses alike in default and raw mode"),
            );
        }
        shutdown(h);
    }

    pub fn run() -> i32 {
        let _ = log::set_logger(&Logger);
        log::set_max_level(log::LevelFilter::Info);
        if std::env::var("CACHYQ_TEST_DRIVER").as_deref() != Ok("1") {
            eprintln!("CACHYQ_TEST_DRIVER=1 is not set");
            return 2;
        }
        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut live: Option<(EngineHandle, PathBuf, Instant)> = None;
        let mut last: Option<AppState> = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "win03" => win03(),
                "win04" => win04(),
                "win06" => win06(),
                "soak-layout" => soak_layout(),
                "win32" => win32(),
                // Runs an engine on an existing test folder for MIN minutes
                // (for measurements on a prepared layout): hold DIR MIN
                "hold" => {
                    let dir = PathBuf::from(&args[i + 1]);
                    let mins: u64 = args[i + 2].parse().unwrap_or(1);
                    i += 2;
                    println!("== an engine on {} for {mins} min", dir.display());
                    let h = spawn_in(&dir);
                    check(next_state(&h, Duration::from_secs(20)).is_some(), "a first snapshot");
                    let until = Instant::now() + Duration::from_secs(mins * 60);
                    while Instant::now() < until {
                        while h.evt_rx.try_recv().is_ok() {}
                        thread::sleep(Duration::from_millis(200));
                    }
                    shutdown(h);
                }
                "win28" => {
                    if live.is_none() {
                        let dir = fresh_dir("win28");
                        let started = Instant::now();
                        let h = spawn_in(&dir);
                        last = next_state(&h, Duration::from_secs(20));
                        while h.steps.read().0 != StartStep::Running && started.elapsed() < Duration::from_secs(20) {
                            thread::sleep(Duration::from_millis(10));
                        }
                        live = Some((h, dir, started));
                    }
                    let (h, dir, started) = live.as_ref().unwrap();
                    let run = if started.elapsed() > Duration::from_secs(3600) { 2 } else { 1 };
                    let Some(now) = last.clone() else {
                        check(false, "a first snapshot");
                        i += 1;
                        continue;
                    };
                    win28(h, dir, *started, run, &now);
                    last = state_where(h, "the mixer after the run", Duration::from_secs(2), |_| true).or(Some(now));
                }
                "wait-min" => {
                    i += 1;
                    let mins: u64 = args[i].parse().unwrap();
                    println!("== waiting {mins} min with the engine running");
                    let until = Instant::now() + Duration::from_secs(mins * 60);
                    while Instant::now() < until {
                        if let Some((h, _, _)) = &live {
                            while let Ok(e) = h.evt_rx.try_recv() {
                                if let EngineEvent::State(s) = e {
                                    last = Some(s);
                                }
                            }
                        }
                        thread::sleep(Duration::from_secs(1));
                    }
                }
                other => {
                    eprintln!("unknown step {other}");
                    return 2;
                }
            }
            i += 1;
        }
        if let Some((h, _, _)) = live {
            shutdown(h);
        }
        let failed = unsafe { FAILED };
        println!("== {} check(s) failed", failed);
        i32::from(failed > 0)
    }
}
