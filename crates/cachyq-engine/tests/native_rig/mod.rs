//! A rig for the CLAP host's tests: the mixing graph wrapped in the
//! `Processing` link, on the fake driver and the fake clock, with the
//! reference chain of chapter 90 §9.2 and a counting allocator that fails a
//! rig whose audio thread allocates or frees.
#![allow(dead_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use cachyq_engine::native::clap::Processing;
use cachyq_engine::native::fake::{FakeSystem, FAKE_PERIOD};
use cachyq_engine::native::graph::Engine;
use cachyq_engine::native::rt;
use cachyq_engine::native::seams::{AudioChange, AudioLink, DriverPort};
use cachyq_protocol::{BusId, BusState, Levels, StripState};
use cachyq_vad_contract::{CreateIn, EndpointKind, HelloIn, Name, SampleFormat, CONTRACT_VERSION};

use super::fixtures::{assert_close, bus, routes, virtual_strip};

pub const STRIP1: &str = "cachyq.strip.1";
pub const B1: &str = "cachyq.bus.b1";

// ---------------------------------------------------------------------------
// The counting allocator
// ---------------------------------------------------------------------------

struct Counting;

static REALTIME_ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

fn note() {
    if rt::on_realtime_thread() {
        REALTIME_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    }
}

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note();
        System.dealloc(ptr, layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        System.alloc_zeroed(layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

pub fn realtime_allocations() -> u64 {
    REALTIME_ALLOCATIONS.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------------------
// Logs
// ---------------------------------------------------------------------------

/// Every log line of the test binary (tests run in parallel, so a test
/// looks only for lines it alone can cause).
pub fn logs() -> &'static Mutex<Vec<String>> {
    static LOGS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    LOGS.get_or_init(|| {
        struct Capture;
        impl log::Log for Capture {
            fn enabled(&self, _: &log::Metadata) -> bool {
                true
            }
            fn log(&self, r: &log::Record) {
                let line = format!("{} {}", r.level(), r.args());
                if std::env::var_os("CACHYQ_TEST_LOG").is_some() {
                    eprintln!("{line}");
                }
                logs().lock().unwrap().push(line);
            }
            fn flush(&self) {}
        }
        let _ = log::set_logger(Box::leak(Box::new(Capture)));
        log::set_max_level(log::LevelFilter::Trace);
        Mutex::new(Vec::new())
    })
}

pub fn logged_count(needle: &str) -> usize {
    logs().lock().unwrap().iter().filter(|l| l.contains(needle)).count()
}

// ---------------------------------------------------------------------------
// The rig
// ---------------------------------------------------------------------------

pub struct Rig {
    pub sys: FakeSystem,
    pub link: Processing,
    driver: Box<dyn DriverPort>,
}

impl Rig {
    pub fn new(make: impl FnOnce(Engine) -> Processing) -> Rig {
        let _ = logs();
        let sys = FakeSystem::new();
        let mut driver = sys.seams("/nonexistent").driver;
        driver.open().unwrap();
        let epoch = sys.clock_now() + FAKE_PERIOD;
        let hello = driver.hello(&HelloIn { contract_version: CONTRACT_VERSION, reserved: 0, epoch_qpc: epoch }).unwrap();
        let format = SampleFormat::from_u32(hello.format).expect("a format the contract knows");
        let mut link = make(Engine::new(sys.block_clock(), Some(sys.stream_opener())));
        link.send(AudioChange::Start { epoch_qpc: epoch, format });
        sys.await_waiters(1);
        Rig { sys, link, driver }
    }

    pub fn endpoint(&mut self, kind: EndpointKind, key: &str) {
        let req = CreateIn { kind: kind as u32, key: Name::encode(key).unwrap(), name: Name::encode(key).unwrap() };
        let number = self.driver.create(&req).unwrap().endpoint;
        let mapping = self.driver.map(number).unwrap();
        self.link.send(AudioChange::EndpointUp { key: key.to_owned(), kind, mapping });
    }

    pub fn mixer(&mut self, strips: &[StripState], buses: &[BusState]) {
        self.link.send(AudioChange::Mixer { strips: strips.to_vec(), buses: buses.to_vec() });
    }

    /// Virtual strip 1 routed to B1 only, with transparent processing
    /// (chapter 90 §4 and §9.2): gate, compressor and EQ off, volume 1,
    /// B1's limiter off.
    pub fn reference_chain(&mut self) -> (Vec<StripState>, Vec<BusState>) {
        self.endpoint(EndpointKind::Render, STRIP1);
        self.endpoint(EndpointKind::Capture, B1);
        let strips = vec![routed(virtual_strip(1, "System"), &[BusId::b(1)])];
        let mut b1 = bus(BusId::b(1), "Stream", None);
        b1.limiter.enabled = false;
        let buses = vec![b1];
        self.mixer(&strips, &buses);
        (strips, buses)
    }

    /// The meters over the next `periods`, after throwing away what was
    /// measured before.
    pub fn levels_over(&mut self, periods: u64) -> (Vec<Levels>, Vec<Levels>) {
        self.link.drain_meters();
        self.sys.run_periods(periods);
        self.link.drain_meters()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.link.send(AudioChange::Stop);
        if !std::thread::panicking() {
            assert_eq!(realtime_allocations(), 0, "a real-time thread allocated or freed memory");
        }
    }
}

pub fn routed(mut strip: StripState, to: &[BusId]) -> StripState {
    strip.routes = routes(&to.iter().map(|b| (*b, true)).collect::<Vec<_>>());
    strip
}

#[track_caller]
pub fn assert_peak(levels: Levels, peak: f64, tolerance: f64, what: &str) {
    assert_close(f64::from(levels[0]), peak, tolerance, &format!("{what}: peak left"));
    assert_close(f64::from(levels[1]), peak, tolerance, &format!("{what}: peak right"));
}

#[track_caller]
pub fn assert_rms(levels: Levels, rms: f64, tolerance: f64, what: &str) {
    assert_close(f64::from(levels[2]), rms, tolerance, &format!("{what}: RMS left"));
    assert_close(f64::from(levels[3]), rms, tolerance, &format!("{what}: RMS right"));
}
