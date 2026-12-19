//! The running shell: one engine at a time, its event pump, the supervisor
//! thread that replaces engines, the window rules and the exit path
//! (chapter 30 §7). The pieces with rules of their own live in the sibling
//! modules and are unit-tested there; this module only connects them to
//! Tauri and to the engine.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use cachyq_engine::engine::{self, CommandSender};
use cachyq_engine::steps::{PolicyReport, StepRecord, LAUNCH_NOTICES};
use cachyq_protocol::{AppState, EngineCommand, MeterFrame};
use serde_json::json;
use tauri::{AppHandle, Emitter as _, Manager};

use crate::prefs::PrefsFile;
use crate::notices::{self, DriverLatch, Look};
use crate::pump::{run_pump, Emitter};
use crate::restart;
use crate::state_cell::LatestState;
use crate::supervisor::{forward, Action, CommandSink, Supervisor};
use crate::window_policy::WindowAction;
use crate::{exit, MAIN_WINDOW};

/// How often the supervisor looks at the clock.
const TICK: Duration = Duration::from_millis(100);

/// The interface's event names (chapter 30 §1).
pub const EVENT_STATE: &str = "state";
pub const EVENT_METERS: &str = "meters";
pub const EVENT_START_RETRY: &str = "start-retry";
pub const EVENT_RECONNECT: &str = "reconnect";

/// What a pump tells the supervisor thread, tagged with its engine's number.
enum Note {
    Snapshot(u64),
    StreamEnd { engine: u64, at_ms: u64 },
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Everything the commands, the tray and the threads share.
pub struct Shell {
    pub latest: Arc<LatestState>,
    pub prefs: PrefsFile,
    /// The engine taking commands; `None` while one is being replaced.
    engine: Mutex<Option<CommandSender>>,
    /// Number of the newest engine; notes from older pumps are ignored.
    generation: AtomicU64,
    supervisor: Mutex<Supervisor>,
    notes: Mutex<Sender<Note>>,
    clock: Instant,
    leaving: AtomicBool,
    /// Whether the window rules last hid the window (true until start-up
    /// shows it). Kept here because the toolkit carries out a show later than
    /// it is asked for, so asking the window would answer "hidden" too early.
    hidden: AtomicBool,
    /// Fires (or disconnects) when the newest engine's event stream has ended.
    stream_done: Mutex<Option<mpsc::Receiver<()>>>,
    /// The newest engine's start-step record (chapter 30 §7.17).
    steps: Mutex<Option<Arc<StepRecord>>>,
    /// The newest engine's policy report (chapter 70 §2.8), for the notices.
    policy: Mutex<Option<Arc<PolicyReport>>>,
    /// Whether this launch has told the user about the driver yet.
    driver_notice: DriverLatch,
    /// The re-execution seam (chapter 30 §7.17).
    reexec: restart::Reexec,
}

impl Shell {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.clock.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Forwards one interface command to the engine.
    pub fn send(&self, cmd: EngineCommand) -> Result<(), String> {
        let engine = lock(&self.engine);
        forward(engine.as_ref().map(|e| e as &dyn CommandSink), cmd)
    }

    pub fn start_retry(&self) -> u8 {
        lock(&self.supervisor).start_retry()
    }

    pub fn reconnecting(&self) -> bool {
        lock(&self.supervisor).reconnecting()
    }

    fn set_meters(&self, on: bool) {
        lock(&self.supervisor).set_window_hidden(!on);
        // An engine that is gone or being replaced is told by the supervisor
        // when its successor starts.
        let _ = self.send(EngineCommand::SetMetersEnabled { on });
    }

    /// Spawns an engine and the pump that forwards its events.
    fn spawn_engine(self: &Arc<Self>, app: &AppHandle) {
        let handle = engine::spawn();
        let number = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        *lock(&self.engine) = Some(handle.cmd_tx);
        *lock(&self.steps) = Some(handle.steps.clone());
        *lock(&self.policy) = Some(handle.policy.clone());
        let notes = lock(&self.notes).clone();
        let (done_tx, done_rx) = mpsc::channel();
        *lock(&self.stream_done) = Some(done_rx);
        let shell = self.clone();
        let app = app.clone();
        let started = thread::Builder::new().name("cachyq-pump".into()).spawn(move || {
            let out = WindowEmitter { app, notes: notes.clone(), engine: number };
            run_pump(handle.evt_rx, &shell.latest, &out);
            let _ = done_tx.send(());
            let _ = notes.send(Note::StreamEnd { engine: number, at_ms: shell.now_ms() });
        });
        if let Err(e) = started {
            log::error!("cannot start the event pump: {e}");
        }
    }

    /// Carries out the supervisor's actions, in order.
    fn carry_out(self: &Arc<Self>, app: &AppHandle, actions: Vec<Action>) {
        for action in actions {
            log::debug!("supervisor: {action:?}");
            match action {
                Action::StartRetryNotice { retry, of } => {
                    log::warn!("no state from the engine yet: start retry {retry} of {of}");
                    let _ = app.emit(EVENT_START_RETRY, json!({ "retry": retry, "of": of }));
                }
                Action::ReconnectNotice => {
                    log::warn!("the engine was lost; reconnecting");
                    let _ = app.emit(EVENT_RECONNECT, json!({}));
                }
                Action::ForgetState => self.latest.clear(),
                Action::ShutdownEngine => {
                    if let Some(old) = lock(&self.engine).take() {
                        let _ = old.send(EngineCommand::Shutdown);
                    }
                }
                Action::SpawnEngine => self.spawn_engine(app),
                Action::MetersEnabled(on) => {
                    let _ = self.send(EngineCommand::SetMetersEnabled { on });
                }
                Action::Exit => {
                    log::error!("the engine never became ready; quitting");
                    let (shell, app) = (self.clone(), app.clone());
                    thread::spawn(move || shell.leave(&app));
                }
                Action::LogStep => log::warn!("{}", self.step_line("still at", "")),
                Action::Restart => {
                    log::warn!("{}", self.step_line("stuck at", "; restarting"));
                    self.restart(app);
                }
                Action::StuckExit => {
                    log::error!("{}", self.step_line("stuck at", "; already restarted once, quitting"));
                    let (shell, app) = (self.clone(), app.clone());
                    thread::spawn(move || shell.leave(&app));
                }
            }
        }
    }

    /// Shows the notifications that have become due (chapter 70 §2.1, §2.8):
    /// at most one of each kind per launch, however often this is called.
    /// Where the engine reports nothing to say (Linux), it does nothing.
    fn show_due_notices(&self, app: &AppHandle) {
        let (Some(steps), Some(policy)) = (lock(&self.steps).clone(), lock(&self.policy).clone()) else { return };
        let state = self.latest.current();
        let look = Look { failure: steps.failure(), policy: &policy, state: state.as_ref() };
        for text in notices::due(&look, &self.driver_notice, &LAUNCH_NOTICES) {
            show_notice(app, &text);
        }
    }

    /// "engine 2 still at loading modules after 15.2 s" for the newest engine.
    fn step_line(&self, verb: &str, tail: &str) -> String {
        let n = self.generation.load(Ordering::SeqCst);
        match lock(&self.steps).as_ref().map(|r| r.read()) {
            Some((step, held)) => format!("engine {n} {verb} {} after {:.1} s{tail}", step.name(), held.as_secs_f64()),
            None => format!("engine {n} {verb} an unknown step{tail}"),
        }
    }

    /// Re-executes the application in place with the restart marker
    /// (chapter 30 §7.17). Nothing is saved for the stuck engine. If the
    /// re-execution fails, the normal exit path follows.
    fn restart(self: &Arc<Self>, app: &AppHandle) {
        let hidden = lock(&self.supervisor).window_hidden();
        let mut argv = std::env::args_os();
        let argv0 = argv.next();
        let args = restart::restart_args(&argv.collect::<Vec<_>>(), hidden);
        let Some(program) = restart::program(std::env::current_exe(), argv0.as_deref()) else {
            log::error!("cannot find this program to restart it; quitting");
            let (shell, app) = (self.clone(), app.clone());
            thread::spawn(move || shell.leave(&app));
            return;
        };
        log::info!("restarting: {} {:?}", program.display(), args);
        let e = (self.reexec)(&program, &args, &restart::restart_env());
        log::error!("cannot restart ({e}); quitting");
        let (shell, app) = (self.clone(), app.clone());
        thread::spawn(move || shell.leave(&app));
    }

    /// The normal exit path (chapter 30 §7.9). Runs once, off the interface
    /// thread: tray Quit, a signal, or giving up on start-up.
    pub fn leave(&self, app: &AppHandle) {
        if self.leaving.swap(true, Ordering::SeqCst) {
            return;
        }
        log::info!("quitting");
        self.stop_engine_and_wait();
        app.exit(0);
    }

    fn stop_engine_and_wait(&self) {
        lock(&self.supervisor).on_exit();
        // The newest engine's stream: the running one, or one already told to
        // shut down while it was being replaced. No engine ever: no wait.
        let done = lock(&self.stream_done).take();
        let ended = exit::leave(
            || {
                if let Some(e) = lock(&self.engine).take() {
                    let _ = e.send(EngineCommand::Shutdown);
                }
            },
            |cap| done.as_ref().map_or(true, |rx| exit::wait_for_end(rx, cap)),
        );
        if !ended {
            log::warn!("the engine did not finish within {} s; quitting anyway", exit::EXIT_WAIT_CAP.as_secs());
        }
    }

    /// The process is ending by another route than `leave`.
    pub fn on_process_exit(&self) {
        if !self.leaving.swap(true, Ordering::SeqCst) {
            self.stop_engine_and_wait();
        }
    }

    /// The notification's own icon goes with the process (Windows).
    #[cfg(windows)]
    pub fn remove_notice_icon(&self, app: &AppHandle) {
        crate::win::remove_toast_icon(app);
    }

    /// Whether the window rules last hid the window.
    pub fn window_hidden(&self) -> bool {
        self.hidden.load(Ordering::SeqCst)
    }

    /// Applies the window rules' steps (chapter 30 §7.4–§7.6). Window calls
    /// are queued to the interface thread, never waited for.
    pub fn apply(&self, app: &AppHandle, actions: Vec<WindowAction>) {
        let mut window_steps = Vec::new();
        for a in actions {
            match a {
                WindowAction::MetersEnabled(on) => self.set_meters(on),
                WindowAction::Hide => {
                    self.hidden.store(true, Ordering::SeqCst);
                    window_steps.push(a);
                }
                WindowAction::Show => {
                    self.hidden.store(false, Ordering::SeqCst);
                    window_steps.push(a);
                }
                // The close request is cancelled by the caller, which holds it.
                WindowAction::PreventClose => {}
                step => window_steps.push(step),
            }
        }
        if window_steps.is_empty() {
            return;
        }
        let handle = app.clone();
        let queued = app.run_on_main_thread(move || {
            let Some(w) = handle.get_webview_window(MAIN_WINDOW) else { return };
            for step in window_steps {
                let r = match step {
                    WindowAction::Hide => w.hide(),
                    WindowAction::Show => w.show(),
                    WindowAction::Unminimize => w.unminimize(),
                    WindowAction::Minimize => w.minimize(),
                    WindowAction::Focus => w.set_focus(),
                    WindowAction::MetersEnabled(_) | WindowAction::PreventClose => Ok(()),
                };
                if let Err(e) = r {
                    log::warn!("window {step:?}: {e}");
                }
            }
        });
        if let Err(e) = queued {
            log::warn!("cannot reach the window: {e}");
        }
    }
}

/// Shows one notification: a Windows toast, and a log line everywhere.
fn show_notice(app: &AppHandle, text: &str) {
    log::warn!("notice: {text}");
    #[cfg(windows)]
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        crate::win::toast(&window, text);
    }
    #[cfg(not(windows))]
    let _ = app;
}

/// Sends a pump's events to the window and tells the supervisor about
/// snapshots.
struct WindowEmitter {
    app: AppHandle,
    notes: Sender<Note>,
    engine: u64,
}

impl Emitter for WindowEmitter {
    fn state(&self, state: &AppState) {
        let _ = self.notes.send(Note::Snapshot(self.engine));
        if let Err(e) = self.app.emit(EVENT_STATE, state) {
            log::warn!("cannot forward a snapshot: {e}");
        }
    }

    fn meters(&self, frame: &MeterFrame) {
        let _ = self.app.emit(EVENT_METERS, frame);
    }
}

/// Spawns the first engine and starts the supervisor thread. Returns the
/// shared shell for the commands, the tray and the signal handler.
pub fn start(app: &AppHandle, prefs: PrefsFile, hidden: bool, marked: bool) -> Arc<Shell> {
    let (tx, rx) = mpsc::channel();
    let shell = Arc::new(Shell {
        latest: Arc::new(LatestState::new()),
        prefs,
        engine: Mutex::new(None),
        generation: AtomicU64::new(0),
        supervisor: Mutex::new(Supervisor::new(0, hidden).with_marker(marked)),
        notes: Mutex::new(tx),
        clock: Instant::now(),
        leaving: AtomicBool::new(false),
        hidden: AtomicBool::new(true),
        stream_done: Mutex::new(None),
        steps: Mutex::new(None),
        policy: Mutex::new(None),
        driver_notice: DriverLatch::new(),
        reexec: restart::reexec,
    });
    shell.spawn_engine(app);
    if hidden {
        // Before the window is ever shown (chapter 30 §7.1).
        let _ = shell.send(EngineCommand::SetMetersEnabled { on: false });
    }

    let (me, app) = (shell.clone(), app.clone());
    let started = thread::Builder::new().name("cachyq-supervisor".into()).spawn(move || loop {
        let note = match rx.recv_timeout(TICK) {
            Ok(n) => Some(n),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let now = me.now_ms();
        let current = me.generation.load(Ordering::SeqCst);
        let actions = {
            let mut sup = lock(&me.supervisor);
            let mut actions = match note {
                Some(Note::Snapshot(n)) if n == current => sup.on_snapshot(now),
                Some(Note::StreamEnd { engine, at_ms }) if engine == current => {
                    log::info!("engine {engine}'s event stream ended");
                    sup.on_stream_end(at_ms)
                }
                _ => Vec::new(),
            };
            actions.extend(sup.tick(now));
            actions
        };
        me.carry_out(&app, actions);
        // Cheap: a few atomic reads, and each notice comes once per launch.
        me.show_due_notices(&app);
    });
    if let Err(e) = started {
        log::error!("cannot start the supervisor: {e}");
    }
    shell
}
