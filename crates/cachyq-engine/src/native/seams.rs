//! The five seams through which the native backend reaches the operating
//! system (chapter 70 §2.9): the driver, the block clock, the hardware
//! endpoints, the program sessions and the default-endpoint policy. Plus the
//! link to the audio thread, which W3 builds; until then a stand-in takes
//! its messages.
//!
//! Every seam has a real implementation for Windows and an in-process fake
//! (`super::fake`) that the tests drive. Nothing above these traits knows
//! which one it has.

use std::fmt;
use std::ptr::NonNull;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cachyq_protocol::{BusState, Levels, StripState};
use cachyq_vad_contract::{CreateIn, CreateOut, EndpointKind, HelloIn, HelloOut, SampleFormat, StatusOut};

// ---------------------------------------------------------------------------
// The driver (chapter 70 §1.5)
// ---------------------------------------------------------------------------

/// Why the control handle did not open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// No control device (Win32 2): the driver is not installed or not
    /// loaded.
    Missing,
    /// Another handle is open (a sharing violation, Win32 32): worth
    /// retrying.
    InUse,
    /// Anything else, with the system's description.
    Other(String),
}

/// A request the driver refused or that could not be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverError {
    /// Create only: the key's earlier endpoint is not completely removed
    /// yet (Win32 170). Asking again a little later succeeds.
    Busy,
    /// Anything else the driver refused, with the reason: a malformed
    /// record, an unknown number, a key live on the handle or Hello missing
    /// (invalid parameter, Win32 87), the endpoint limit (quota, Win32
    /// 1816), the driver's root device gone (not ready, Win32 21).
    Refused(String),
    /// The request did not reach the driver (the handle is gone).
    Failed(String),
}

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DriverError::Busy => write!(f, "refused: the key's earlier endpoint is still being removed"),
            DriverError::Refused(why) => write!(f, "refused: {why}"),
            DriverError::Failed(why) => write!(f, "failed: {why}"),
        }
    }
}

/// An endpoint's shared memory as mapped into this process. The pointer
/// stays valid until the endpoint's removal is requested; after that the
/// engine must not touch it (chapter 70 §1.5).
#[derive(Debug, Clone, Copy)]
pub struct Mapping {
    pub base: NonNull<u8>,
    pub len: usize,
}

// The mapping is plain shared memory; who may touch it when is the
// contract's rule, not the type system's.
unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}

/// The control handle and the six requests (contract version 1).
pub trait DriverPort: Send {
    /// Opens the control handle, exclusively and not inheritable (the
    /// driver's clean-up follows the last handle, not the process). Called
    /// again after `InUse` while the engine retries (chapter 70 §1.3).
    fn open(&mut self) -> Result<(), OpenError>;
    /// On a handle without endpoints, refused when the epoch is below zero
    /// or more than an hour ahead (a past one is taken however old); with
    /// endpoints, refused when it differs from theirs (chapter 70 §1.5).
    fn hello(&mut self, req: &HelloIn) -> Result<HelloOut, DriverError>;
    /// `req.name` is the label alone: Windows lists the endpoint as
    /// "CachyQ (label)". Keys are compared without letter case.
    fn create(&mut self, req: &CreateIn) -> Result<CreateOut, DriverError>;
    fn map(&mut self, endpoint: u32) -> Result<Mapping, DriverError>;
    /// Starts the removal; it completes later (Status says when).
    fn remove(&mut self, endpoint: u32) -> Result<(), DriverError>;
    /// Starts every removal; answers how many were started.
    fn remove_all(&mut self) -> Result<u32, DriverError>;
    /// A removed endpoint's number answers with `removed = 1` until the
    /// driver gives the number to a new endpoint or the handle closes.
    fn status(&mut self, endpoint: u32) -> Result<StatusOut, DriverError>;
    /// Closes the handle. The driver removes whatever is left.
    fn close(&mut self);
    /// Cable mode only (`super::cable`): the id of the endpoint the engine
    /// opens for endpoint number `endpoint`, the other end of its cable.
    /// `None` from the mixer's own driver, whose endpoints are mapped.
    fn cable(&mut self, _endpoint: u32) -> Option<String> {
        None
    }
}

// ---------------------------------------------------------------------------
// The block clock (chapter 70 §1.6, §2.4)
// ---------------------------------------------------------------------------

/// The performance counter, and waiting for a block's due time. The control
/// thread only reads it, for Hello's epoch; the audio thread waits on it,
/// and each device I/O thread reads it to stamp what it moved.
pub trait BlockClock: Send {
    /// The counter now.
    fn now(&self) -> i64;
    /// Counts per second.
    fn frequency(&self) -> i64;
    /// Blocks until the counter reaches `due`. It may come back early once
    /// `cancel` is set; the real clock never waits longer than its caller
    /// asked, so it need not look.
    fn wait_until(&mut self, due: i64, cancel: &AtomicBool);
    /// Another handle on the same counter, for another thread.
    fn another(&self) -> Box<dyn BlockClock>;
    /// Whether a thread that waits on this clock should ask the system for
    /// real-time priority. A clock that sleeps in its waits says yes. One
    /// whose waits spin (the tests' stepped counter) says no: a scheduler
    /// that grants the priority also throttles a thread that never sleeps.
    fn sleeps(&self) -> bool {
        true
    }
}

// ---------------------------------------------------------------------------
// Hardware endpoints and defaults (chapter 70 §2.3)
// ---------------------------------------------------------------------------

/// Which way an endpoint's audio flows, as Windows names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Flow {
    Render,
    Capture,
}

impl From<EndpointKind> for Flow {
    fn from(k: EndpointKind) -> Flow {
        match k {
            EndpointKind::Render => Flow::Render,
            EndpointKind::Capture => Flow::Capture,
        }
    }
}

/// The three default-device roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Console,
    Multimedia,
    Communications,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::Console, Role::Multimedia, Role::Communications];

    pub fn index(self) -> usize {
        match self {
            Role::Console => 0,
            Role::Multimedia => 1,
            Role::Communications => 2,
        }
    }
}

/// One endpoint Windows lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// The endpoint id string.
    pub id: String,
    /// The friendly name.
    pub name: String,
    pub flow: Flow,
    /// Active; disabled, unplugged and not-present endpoints are listed only
    /// as inactive (or not at all).
    pub active: bool,
    /// For the driver's own endpoints, the key it was created with (found
    /// from its device node, never from the name; chapter 70 §1.4).
    pub driver_key: Option<String>,
}

/// What Windows' endpoint notifications report, forwarded to the control
/// thread (chapter 70 §2.1: callbacks never act themselves).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceEvent {
    /// An endpoint appeared, went, or changed state: re-read the list.
    ListChanged,
    /// The default endpoint for a flow and role is now `id`.
    DefaultChanged { flow: Flow, role: Role, id: Option<String> },
    /// The Windows Audio service stopped (true) or started again (false).
    ServiceStopped(bool),
    /// A root-enumerated device node started (its instance id). The
    /// driver's root device among them means the driver is back (chapter 70
    /// §2.1); `HardwareAudio::is_driver_root` tells.
    DeviceStarted(String),
}

/// Where notifications go. Called on whatever thread Windows chooses.
pub type Notify = Arc<dyn Fn(DeviceEvent) + Send + Sync>;

/// The endpoint list, the defaults and their notifications. Opening hardware
/// streams for the device I/O threads is W3's and is added there.
pub trait HardwareAudio: Send {
    /// Every endpoint, the driver's own included (each marked).
    fn endpoints(&mut self) -> Vec<Endpoint>;
    /// The current default endpoint for a flow and role.
    fn default_endpoint(&mut self, flow: Flow, role: Role) -> Option<String>;
    /// Starts forwarding notifications.
    fn subscribe(&mut self, notify: Notify);
    /// Whether the device node `instance_id` is the driver's root device
    /// (hardware id `Root\\cachyqvad`). Called on the control thread.
    fn is_driver_root(&mut self, instance_id: &str) -> bool;
}

// ---------------------------------------------------------------------------
// Program sessions (chapter 70 §2.6)
// ---------------------------------------------------------------------------

/// One audio session: one process, one endpoint, one direction.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// A stable identity for the session object while it lives (the source
    /// chooses it; the engine numbers sessions itself).
    pub token: u64,
    pub pid: u32,
    /// The executable's file name as Windows reports it (`Discord.exe`).
    pub exe: String,
    /// The session's display name; often empty.
    pub display_name: String,
    /// The endpoint id the session is on.
    pub endpoint: String,
    pub flow: Flow,
    /// The system-sounds session.
    pub system_sounds: bool,
}

/// Sessions, their simple volume and their peak meters.
pub trait SessionSource: Send {
    /// Every session on every active endpoint.
    fn sessions(&mut self) -> Vec<Session>;
    /// Sets a session's own volume, 0 … 1. False when the session is gone.
    fn set_volume(&mut self, token: u64, volume: f32) -> bool;
    /// The session's peak since the last read, per channel, linear.
    fn peaks(&mut self, token: u64) -> Option<[f32; 2]>;
    /// This process's id, whose sessions are left out.
    fn own_pid(&self) -> u32;
}

// ---------------------------------------------------------------------------
// The default-endpoint policy (chapter 70 §2.7, §2.8)
// ---------------------------------------------------------------------------

/// A policy call that did not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyError {
    /// The call returned an error.
    Failed(String),
}

/// The undocumented interface behind the takeover. Per-app routing has no
/// cleared source (decision 9), so it has only its detection here.
pub trait PolicyPort: Send {
    /// Whether per-app routing is available. No source is cleared in the
    /// first Windows release, so the real port keeps this default; the fake
    /// can report it available, for the start where held keys are cleared
    /// (chapter 70 §2.6, WIN-23).
    fn routing_available(&mut self) -> bool {
        false
    }
    /// The running Windows build, for the detection log line.
    fn windows_build(&self) -> u32;
    /// Tries each identity the cleared crate gives, newest first; an identity
    /// counts only when a harmless call through it (reading the default
    /// render endpoint) succeeds. True when one did.
    fn detect(&mut self) -> bool;
    /// Makes `endpoint_id` the default for each of `roles`, in one request
    /// (one helper run on Windows, chapter 70 §2.7).
    fn set_default(&mut self, endpoint_id: &str, roles: &[Role]) -> Result<(), PolicyError>;
}

// ---------------------------------------------------------------------------
// The audio thread (W3) — what the control thread sends it
// ---------------------------------------------------------------------------

/// A change for the audio thread (chapter 70 §2.1). Coarse on purpose: W3
/// owns the audio thread's own message set and may refine this.
#[derive(Debug, Clone)]
pub enum AudioChange {
    /// Hello was answered: block 0 is due at `epoch_qpc`, and the driver's
    /// endpoints carry samples in `format`. Sent once, before anything else.
    Start { epoch_qpc: i64, format: SampleFormat },
    /// The whole mixer as it now is: routes, gains, mutes, solo, parameters,
    /// devices and online flags.
    Mixer { strips: Vec<StripState>, buses: Vec<BusState> },
    /// An endpoint of the driver, mapped and ready.
    EndpointUp { key: String, kind: EndpointKind, mapping: Mapping },
    /// Cable mode: the endpoint with this key is a virtual cable, whose
    /// other end is the endpoint `device`. A strip's (`Render`) is recorded
    /// from, a B bus's (`Capture`) is played into, as hardware is.
    CableUp { key: String, kind: EndpointKind, device: String },
    /// Stop touching this endpoint's memory now; its removal follows. A
    /// cable's stream is closed.
    EndpointDown { key: String },
    /// Stop: the engine is shutting down.
    Stop,
}

/// The control thread's side of the audio thread.
pub trait AudioLink: Send {
    fn send(&mut self, change: AudioChange);
    /// The meters accumulated since the last call, per strip and per bus
    /// in the order of the last `Mixer` change.
    fn drain_meters(&mut self) -> (Vec<Levels>, Vec<Levels>);
    /// Called a few times a second whether meters are on or not: the audio
    /// side frees what the audio thread retired, logs what it counted and
    /// reopens hardware streams that ended.
    fn housekeeping(&mut self) {}
    /// Whether the hardware stream of a hardware strip (`Target::Strip`) or
    /// an A bus (`Target::Bus`) is open now. `None`: this link cannot tell,
    /// and the device being listed is enough. A strip or bus whose stream
    /// has not opened is shown offline (WIN-31).
    fn stream_open(&self, _target: cachyq_protocol::Target) -> Option<bool> {
        None
    }
    /// **Test only** (chapter 90 WIN-07): at its next wake-up the audio
    /// thread stands still for `ticks` of the performance counter. A link
    /// with no audio thread ignores it.
    fn stall_once(&mut self, _ticks: i64) {}
}

// ---------------------------------------------------------------------------
// All of them
// ---------------------------------------------------------------------------

/// Everything the native engine runs on.
pub struct Seams {
    pub driver: Box<dyn DriverPort>,
    pub clock: Box<dyn BlockClock>,
    pub hardware: Box<dyn HardwareAudio>,
    pub sessions: Box<dyn SessionSource>,
    pub policy: Box<dyn PolicyPort>,
    pub audio: Box<dyn AudioLink>,
    /// `{{CONFIG_DIR}}`.
    pub config_dir: std::path::PathBuf,
    /// `{{ENV_PREFIX}}_NO_POLICY=1`: detection reports both interfaces
    /// unavailable (chapter 70 §2.8).
    pub no_policy: bool,
    /// The control thread's timings: the spec's by default.
    pub timing: super::Timing,
}
