//! The control-interface checks of WIN-03: what the driver must refuse, and
//! what its answers must say. Each check prints one line; the run fails if
//! any does.

use crate::control::*;
use cachyq_vad_contract as contract;
use contract::{code, CreateIn, EndpointControl, EndpointIn, EndpointKind, EndpointLayout, HelloIn, Name, SampleFormat};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub struct Report {
    pub failed: u32,
    pub passed: u32,
}

impl Report {
    pub fn new() -> Report {
        Report { failed: 0, passed: 0 }
    }

    pub fn check(&mut self, what: &str, ok: bool, seen: impl std::fmt::Debug) {
        if ok {
            self.passed += 1;
            println!("ok    {what}");
        } else {
            self.failed += 1;
            println!("FAIL  {what}: got {seen:?}");
        }
    }

    fn refused<T: std::fmt::Debug>(&mut self, what: &str, result: Result<T, u32>, error: u32) {
        let ok = matches!(result, Err(e) if e == error);
        self.check(&format!("{what} is refused with error {error}"), ok, result);
    }
}

impl Default for Report {
    fn default() -> Self {
        Report::new()
    }
}

fn raw_name(units: &[u16], len: u16) -> Name {
    let mut n = Name::EMPTY;
    n.units[..units.len()].copy_from_slice(units);
    n.len = len;
    n
}

/// Polls Status until the endpoint's removal has completed. Returns how
/// long that took, or `None` after `limit`.
pub fn wait_removed(control: &Control, endpoint: u32, limit: Duration) -> Option<Duration> {
    let start = Instant::now();
    loop {
        match control.status(endpoint) {
            Ok(s) if s.removed == 1 => return Some(start.elapsed()),
            Ok(_) => {}
            Err(_) => return None,
        }
        if start.elapsed() > limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Creates an endpoint, waiting out a key that is still on its way out.
pub fn create_when_free(control: &Control, input: &CreateIn, limit: Duration) -> Result<u32, u32> {
    let start = Instant::now();
    loop {
        match control.create(input) {
            Err(ERROR_BUSY) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(10)),
            other => return other,
        }
    }
}

/// The driver-tool part of WIN-03. Needs the control device unopened.
pub fn control_interface(r: &mut Report) {
    let control = match Control::open() {
        Ok(c) => c,
        Err(e) => {
            r.check("the control device opens", false, e);
            return;
        }
    };
    r.check("the control device opens", true, ());
    r.refused("a second open", Control::open().map(|_| ()), ERROR_SHARING_VIOLATION);

    let good = create_in(EndpointKind::Render, "cachyq.test.check", "Check");
    r.refused("create before Hello", control.create(&good), ERROR_INVALID_PARAMETER);
    r.refused("map before Hello", control.map(1), ERROR_INVALID_PARAMETER);

    // Hello.
    let epoch = qpc();
    let hello_in = HelloIn { contract_version: contract::CONTRACT_VERSION, reserved: 0, epoch_qpc: epoch };
    let mut out = [0u8; 64];
    r.refused("Hello with a short input record", control.raw(code::HELLO, &bytes_of(&hello_in)[..15], &mut out[..24]), ERROR_INVALID_PARAMETER);
    r.refused("Hello with a long input record", control.raw(code::HELLO, &[0u8; 17], &mut out[..24]), ERROR_INVALID_PARAMETER);
    r.refused("Hello with a short output record", control.raw(code::HELLO, bytes_of(&hello_in), &mut out[..23]), ERROR_INVALID_PARAMETER);
    r.refused("Hello with a long output record", control.raw(code::HELLO, bytes_of(&hello_in), &mut out[..25]), ERROR_INVALID_PARAMETER);
    r.refused("an unknown request code", control.raw(contract::control_code(contract::DEVICE_TYPE, 0x8FF, 0, 0), &[], &mut []), 1);
    let hour = 3600 * qpc_frequency();
    r.refused("Hello with an epoch two hours ahead", control.hello(contract::CONTRACT_VERSION, epoch + 2 * hour).map(|_| ()), ERROR_INVALID_PARAMETER);
    // An old epoch is no mistake: an engine that has run for days greets
    // again with its first epoch when the driver's root device has come back
    // (chapter 70 §2.1). The oldest there can be is the counter's first tick.
    if epoch <= hour {
        println!("note  this machine has been up for less than an hour: the counter's first tick is not yet an old epoch");
    }
    let oldest = control.hello(contract::CONTRACT_VERSION, 1);
    r.check("Hello with the oldest epoch there can be, the counter's first tick, is answered", oldest.is_ok(), oldest);
    r.refused("Hello with an epoch before the counter's zero", control.hello(contract::CONTRACT_VERSION, -1).map(|_| ()), ERROR_INVALID_PARAMETER);
    r.refused("Hello with the largest epoch there is", control.hello(contract::CONTRACT_VERSION, i64::MAX).map(|_| ()), ERROR_INVALID_PARAMETER);
    r.refused("Hello with the smallest epoch there is", control.hello(contract::CONTRACT_VERSION, i64::MIN).map(|_| ()), ERROR_INVALID_PARAMETER);
    match control.hello(contract::CONTRACT_VERSION, epoch) {
        Ok(h) => {
            r.check("Hello answers the contract version", h.contract_version == contract::CONTRACT_VERSION, h);
            r.check("Hello allows at least 32 endpoints", h.max_endpoints >= contract::MIN_ENDPOINTS, h.max_endpoints);
            r.check("Hello names 32-bit integer PCM", SampleFormat::from_u32(h.format) == Some(SampleFormat::Int32), h.format);
            r.check("Hello gives the period as 480 frames", h.packet_frames == contract::PERIOD_FRAMES, h.packet_frames);
            r.check("Hello says no copying mode", h.copying == 0, h.copying);
        }
        Err(e) => r.check("Hello succeeds", false, e),
    }
    match control.hello(contract::CONTRACT_VERSION + 1, epoch) {
        Ok(h) => r.check("Hello from another version is answered with the driver's own", h.contract_version == contract::CONTRACT_VERSION, h),
        Err(e) => r.check("Hello from another version is still answered", false, e),
    }

    // Create: everything malformed is refused.
    let mut bad = good;
    bad.kind = 9;
    r.refused("create with an unknown kind", control.create(&bad), ERROR_INVALID_PARAMETER);
    bad = good;
    bad.key = Name::EMPTY;
    r.refused("create with an empty key", control.create(&bad), ERROR_INVALID_PARAMETER);
    bad = good;
    bad.name = Name::EMPTY;
    r.refused("create with an empty name", control.create(&bad), ERROR_INVALID_PARAMETER);
    bad = good;
    bad.name = raw_name(&[b'x' as u16; 63], 64);
    r.refused("create with a 64-unit name", control.create(&bad), ERROR_INVALID_PARAMETER);
    bad = good;
    bad.key = raw_name(&[b'k' as u16; 63], 0xFFFF);
    r.refused("create with a key length of 65535", control.create(&bad), ERROR_INVALID_PARAMETER);
    bad = good;
    bad.name = raw_name(&[b'a' as u16, 9, b'b' as u16], 3);
    r.refused("create with a control character in the name", control.create(&bad), ERROR_INVALID_PARAMETER);
    bad = good;
    bad.key = raw_name(&[b'a' as u16, 0x85, b'b' as u16], 3);
    r.refused("create with a control character in the key", control.create(&bad), ERROR_INVALID_PARAMETER);
    r.refused("create with a short record", control.raw(code::CREATE_ENDPOINT, &bytes_of(&good)[..259], &mut out[..4]), ERROR_INVALID_PARAMETER);
    r.refused("create with a short output record", control.raw(code::CREATE_ENDPOINT, bytes_of(&good), &mut out[..3]), ERROR_INVALID_PARAMETER);

    // One real endpoint.
    let t0 = qpc();
    let number = match create_when_free(&control, &good, Duration::from_secs(3)) {
        Ok(n) => n,
        Err(e) => {
            r.check("create succeeds", false, e);
            return;
        }
    };
    r.check(&format!("create succeeds (endpoint {number}, {:.1} ms)", ms_between(t0, qpc())), number != 0, number);
    r.refused("create with a key already in use", control.create(&good), ERROR_INVALID_PARAMETER);
    // The epoch cannot be moved under an endpoint that carries it.
    r.refused("Hello with another epoch while an endpoint exists", control.hello(contract::CONTRACT_VERSION, epoch + 1).map(|_| ()), ERROR_INVALID_PARAMETER);
    let same = control.hello(contract::CONTRACT_VERSION, epoch);
    r.check("Hello with the same epoch while an endpoint exists is answered", same.is_ok(), same);
    // Windows compares device instance ids without case, so these are one device.
    r.refused(
        "create with the same key in other letter case",
        control.create(&create_in(EndpointKind::Capture, "CACHYQ.Test.Check", "Other")),
        ERROR_INVALID_PARAMETER,
    );

    r.refused("status of an unknown endpoint", control.status(number + 100).map(|_| ()), ERROR_INVALID_PARAMETER);
    r.refused("status of endpoint 0", control.status(0).map(|_| ()), ERROR_INVALID_PARAMETER);
    r.refused("status with a long record", control.raw(code::STATUS, &[0u8; 5], &mut out[..32]), ERROR_INVALID_PARAMETER);
    match control.status(number) {
        Ok(s) => r.check("status of a new endpoint: not running, not removed, counters zero", s.running == 0 && s.removed == 0 && s.counters.free_runs == 0 && s.counters.missed_periods == 0, s),
        Err(e) => r.check("status succeeds", false, e),
    }

    r.refused("map of an unknown endpoint", control.map(number + 100).map(|_| ()), ERROR_INVALID_PARAMETER);
    match control.map(number) {
        Ok(m) => {
            r.check("map gives the whole block", m.length as usize == EndpointLayout::LEN && m.address != 0, m);
            if m.address != 0 {
                let block = unsafe { &*(m.address as usize as *const EndpointControl) };
                r.check("the control block holds Hello's epoch", block.epoch_qpc.load(Ordering::Relaxed) == epoch, block.epoch_qpc.load(Ordering::Relaxed));
                r.check("the control block holds the counter's frequency", block.qpc_frequency.load(Ordering::Relaxed) == qpc_frequency(), block.qpc_frequency.load(Ordering::Relaxed));
                r.check("no stream is running on a new endpoint", block.running.load(Ordering::Relaxed) == 0, ());
                // The engine's own fields are writable, and the last byte is there.
                block.engine_frames.store(480, Ordering::Relaxed);
                let last = unsafe { std::ptr::read_volatile((m.address as usize + EndpointLayout::LEN - 1) as *const u8) };
                r.check("the block's last byte reads as zero", last == 0, last);
            }
        }
        Err(e) => r.check("map succeeds", false, e),
    }
    r.refused("a second map of the same endpoint", control.map(number).map(|_| ()), ERROR_INVALID_PARAMETER);

    // Removal.
    r.refused("remove of an unknown endpoint", control.remove(number + 100), ERROR_INVALID_PARAMETER);
    r.refused("remove with a short record", control.raw(code::REMOVE_ENDPOINT, &[0u8; 3], &mut []), ERROR_INVALID_PARAMETER);
    // The 1 s limit is for an endpoint Windows has finished starting; one
    // removed while it is still starting is measured further down.
    std::thread::sleep(Duration::from_secs(2));
    let removed = control.remove(number);
    r.check("remove succeeds", removed.is_ok(), removed);
    r.refused("map of an endpoint being removed", control.map(number).map(|_| ()), ERROR_INVALID_PARAMETER);
    let took = wait_removed(&control, number, Duration::from_secs(1));
    r.check(&format!("the removal of a settled endpoint completes within 1 s ({took:?})"), took.is_some(), took);
    let again = control.remove(number);
    r.check("remove of an endpoint already removed changes nothing", again.is_ok() || again == Err(ERROR_INVALID_PARAMETER), again);

    // The same key again, then Remove all.
    let second = create_when_free(&control, &good, Duration::from_secs(3));
    r.check("the same key can be created again once it is gone", second.is_ok(), second);
    let capture = create_when_free(&control, &create_in(EndpointKind::Capture, "cachyq.test.check2", "Check two"), Duration::from_secs(3));
    r.check("a capture endpoint can be created", capture.is_ok(), capture);
    std::thread::sleep(Duration::from_secs(2));
    let started = control.remove_all();
    r.check("remove all starts two removals", started == Ok(2), started);
    let started = control.remove_all();
    r.check("remove all with nothing left starts none", started == Ok(0), started);
    for n in [second, capture].into_iter().flatten() {
        let took = wait_removed(&control, n, Duration::from_secs(1));
        r.check(&format!("endpoint {n} is gone within 1 s of remove all ({took:?})"), took.is_some(), took);
    }
    // Removed at once, while Windows is still starting the device: it must
    // still go, only later.
    if let Ok(n) = create_when_free(&control, &good, Duration::from_secs(3)) {
        let removed = control.remove(n);
        let took = wait_removed(&control, n, Duration::from_secs(10));
        r.check(&format!("an endpoint removed right after its creation is gone within 10 s ({took:?})"), removed.is_ok() && took.is_some(), took);
    }
    r.refused("an endpoint request with a wrong-sized record", control.raw(code::MAP_ENDPOINT, bytes_of(&EndpointIn { endpoint: 1 }), &mut out[..15]), ERROR_INVALID_PARAMETER);
}

/// The endpoint limit: 32 are accepted, the next one is refused.
pub fn endpoint_limit(r: &mut Report) {
    let Ok(control) = Control::open() else {
        r.check("the control device opens", false, ());
        return;
    };
    if control.hello(contract::CONTRACT_VERSION, qpc()).is_err() {
        r.check("Hello succeeds", false, ());
        return;
    }
    let mut made = 0;
    for i in 0..contract::MIN_ENDPOINTS {
        let kind = if i % 2 == 0 { EndpointKind::Render } else { EndpointKind::Capture };
        match create_when_free(&control, &create_in(kind, &format!("cachyq.test.limit{i}"), &format!("Limit {i}")), Duration::from_secs(3)) {
            Ok(_) => made += 1,
            Err(e) => {
                r.check(&format!("endpoint {} of 32 is created", i + 1), false, e);
                break;
            }
        }
    }
    r.check("32 endpoints are accepted", made == contract::MIN_ENDPOINTS, made);
    r.refused("the 33rd endpoint", control.create(&create_in(EndpointKind::Render, "cachyq.test.limit32", "Limit 32")), ERROR_NOT_ENOUGH_QUOTA);
    let started = control.remove_all();
    r.check("remove all starts 32 removals", started == Ok(made), started);
}

/// A Hello that is in flight while the handle closes must not leave the
/// driver "greeted" for the next handle: Create on a fresh handle is refused
/// until that handle has sent its own Hello.
pub fn hello_against_close(r: &mut Report) {
    let mut leaked = 0;
    for _ in 0..300 {
        let Ok(control) = Control::open() else {
            r.check("the control device opens", false, ());
            return;
        };
        let control = std::sync::Arc::new(control);
        let sender = {
            let control = control.clone();
            std::thread::spawn(move || {
                for _ in 0..50 {
                    let _ = control.hello(contract::CONTRACT_VERSION, qpc());
                }
            })
        };
        // The handle itself closes when the last clone goes, which is while
        // the other thread is still sending.
        drop(control);
        let _ = sender.join();
        let Ok(fresh) = Control::open() else {
            r.check("the control device opens again", false, ());
            return;
        };
        if !matches!(fresh.create(&create_in(EndpointKind::Render, "cachyq.test.race", "Race")), Err(ERROR_INVALID_PARAMETER)) {
            leaked += 1;
            let _ = fresh.remove_all();
        }
    }
    r.check("create without Hello is refused on every fresh handle (300 tries)", leaked == 0, leaked);
}
