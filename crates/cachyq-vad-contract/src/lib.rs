//! The contract between the engine and the driver `cachyqvad.sys`
//! (chapter 70 §1.5–§1.7).
//!
//! **DRAFT, contract version 1.** Written by the engine side (W1) so the
//! engine's driver seam and its fake have one definition to share. From W2's
//! step 2 the driver session owns this crate: it fixes the request codes,
//! the record layouts and the interface GUID, and emits the C header the
//! driver includes. After that, change it only through W2.
//!
//! Everything here is plain data: fixed-size `#[repr(C)]` records for the six
//! control requests, and the layout of one endpoint's memory block (its
//! control block, its two packets and, in copying mode, its ring).

#![no_std]

use core::sync::atomic::{AtomicI64, AtomicU32, AtomicU64};

/// The contract version this crate describes. Hello carries it both ways and
/// the engine refuses any other (chapter 70 §1.5).
pub const CONTRACT_VERSION: u32 = 1;

/// Set while this crate is the engine side's draft; W2 clears it when it
/// freezes the contract.
pub const DRAFT: bool = true;

/// The control interface's device interface class. **Placeholder**: W2
/// generates the real GUID once and records it here and in the spec
/// (chapter 70 §1.2, UNKNOWN 6).
pub const CONTROL_INTERFACE_GUID: Guid = Guid { data1: 0, data2: 0, data3: 0, data4: [0; 8] };

/// A GUID in Windows' own field order.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

// ---------------------------------------------------------------------------
// Audio format and timing (chapter 70 §1.6)
// ---------------------------------------------------------------------------

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u32 = 2;
/// One period: 480 frames, 10 ms.
pub const PERIOD_FRAMES: u32 = 480;
/// A running stream has two packets of one period each.
pub const PACKET_COUNT: u32 = 2;
/// Bytes per frame in either offered format: two 32-bit samples.
pub const FRAME_BYTES: u32 = 8;
/// The ring of copying mode, in periods.
pub const RING_PERIODS: u32 = 8;
/// The driver accepts at least this many endpoints per handle.
pub const MIN_ENDPOINTS: u32 = 32;
/// The longest key or friendly name, in UTF-16 code units.
pub const MAX_NAME_UNITS: usize = 63;
/// The page size the block layout is built on.
pub const PAGE: usize = 4096;

/// The one format an endpoint offers (Hello says which).
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleFormat {
    /// 32-bit IEEE float, the design.
    Float32 = 1,
    /// 32-bit integer PCM, if the Windows audio engine refuses float.
    Int32 = 2,
}

impl SampleFormat {
    pub fn from_u32(n: u32) -> Option<SampleFormat> {
        match n {
            1 => Some(SampleFormat::Float32),
            2 => Some(SampleFormat::Int32),
            _ => None,
        }
    }
}

/// Which way an endpoint's audio flows, seen from other programs.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointKind {
    /// A "speaker" programs play into: a virtual strip, or the hold endpoint.
    Render = 1,
    /// A "microphone" programs record from: a B bus.
    Capture = 2,
}

impl EndpointKind {
    pub fn from_u32(n: u32) -> Option<EndpointKind> {
        match n {
            1 => Some(EndpointKind::Render),
            2 => Some(EndpointKind::Capture),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Request codes (chapter 70 §1.5)
// ---------------------------------------------------------------------------

/// A device type in the range Windows leaves to vendors (0x8000 and up).
/// Draft value; W2 fixes it.
pub const DEVICE_TYPE: u32 = 0xC51A;
pub const METHOD_BUFFERED: u32 = 0;
pub const FILE_ANY_ACCESS: u32 = 0;

/// Windows' encoding of a device I/O control code.
pub const fn control_code(device_type: u32, function: u32, method: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2) | method
}

const fn request(function: u32) -> u32 {
    control_code(DEVICE_TYPE, function, METHOD_BUFFERED, FILE_ANY_ACCESS)
}

/// The six requests. Function numbers start at 0x800, the first one Windows
/// leaves to vendors.
pub mod code {
    use super::request;
    pub const HELLO: u32 = request(0x800);
    pub const CREATE_ENDPOINT: u32 = request(0x801);
    pub const MAP_ENDPOINT: u32 = request(0x802);
    pub const REMOVE_ENDPOINT: u32 = request(0x803);
    pub const REMOVE_ALL: u32 = request(0x804);
    pub const STATUS: u32 = request(0x805);
    pub const ALL: [u32; 6] = [HELLO, CREATE_ENDPOINT, MAP_ENDPOINT, REMOVE_ENDPOINT, REMOVE_ALL, STATUS];
}

// ---------------------------------------------------------------------------
// Strings
// ---------------------------------------------------------------------------

/// A length-counted UTF-16 string of at most 63 code units, as every request
/// carries keys and names. Units past `len` are zero.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Name {
    pub len: u16,
    pub units: [u16; MAX_NAME_UNITS],
}

/// Why a string cannot go into a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameError {
    Empty,
    TooLong,
    ControlCharacter,
}

impl Name {
    pub const EMPTY: Name = Name { len: 0, units: [0; MAX_NAME_UNITS] };

    /// Encodes `s`, refusing what the driver would refuse. Callers that may
    /// hold a longer name cut it first (the engine cuts at the last whole
    /// character that fits, chapter 70 §1.4).
    pub fn encode(s: &str) -> Result<Name, NameError> {
        let mut out = Name::EMPTY;
        let mut n = 0usize;
        for unit in s.encode_utf16() {
            if n == MAX_NAME_UNITS {
                return Err(NameError::TooLong);
            }
            out.units[n] = unit;
            n += 1;
        }
        out.len = n as u16;
        out.check()?;
        Ok(out)
    }

    /// The driver's check of a received string: not empty, not longer than
    /// 63 units, and no control character.
    pub fn check(&self) -> Result<(), NameError> {
        let len = usize::from(self.len);
        if len == 0 {
            return Err(NameError::Empty);
        }
        if len > MAX_NAME_UNITS {
            return Err(NameError::TooLong);
        }
        if self.units[..len].iter().any(|&u| is_control(u)) {
            return Err(NameError::ControlCharacter);
        }
        Ok(())
    }

    /// The code units in use.
    pub fn as_units(&self) -> &[u16] {
        &self.units[..usize::from(self.len).min(MAX_NAME_UNITS)]
    }
}

/// C0 controls, DEL and C1 controls.
fn is_control(u: u16) -> bool {
    u < 0x20 || (0x7F..=0x9F).contains(&u)
}

// ---------------------------------------------------------------------------
// Request records (chapter 70 §1.5). Every request has a fixed-size input
// and output; the driver refuses any other size with an invalid-parameter
// status.
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelloIn {
    /// The engine's contract version.
    pub contract_version: u32,
    pub reserved: u32,
    /// The performance-counter value at which the engine's block 0 is due.
    pub epoch_qpc: i64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelloOut {
    pub contract_version: u32,
    /// The most endpoints this handle may hold (at least `MIN_ENDPOINTS`).
    pub max_endpoints: u32,
    /// A `SampleFormat` value.
    pub format: u32,
    /// The default packet length in frames; a running stream's own length
    /// is in its control block.
    pub packet_frames: u32,
    /// 1 when the driver runs in copying mode.
    pub copying: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreateIn {
    /// An `EndpointKind` value.
    pub kind: u32,
    /// The endpoint's key: the Linux node name, for example `cachyq.strip.3`.
    pub key: Name,
    /// The friendly name programs list.
    pub name: Name,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreateOut {
    /// Unique on this handle while the endpoint lives.
    pub endpoint: u32,
}

/// The input of Map endpoint, Remove endpoint and Status.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndpointIn {
    pub endpoint: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapOut {
    /// The block's address in the engine's own process.
    pub address: u64,
    /// The block's length in bytes, a whole number of pages.
    pub length: u64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoveAllOut {
    /// How many removals were started.
    pub started: u32,
}

/// The driver's counters for one endpoint (chapter 70 §1.7).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counters {
    /// Times the driver started free-running.
    pub free_runs: u64,
    /// Periods the engine missed.
    pub missed_periods: u64,
    /// Streams the Windows audio engine opened on the endpoint.
    pub streams_opened: u64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusOut {
    /// 1 while a program's stream is running on the endpoint.
    pub running: u32,
    /// 1 once the endpoint's removal has completed.
    pub removed: u32,
    pub counters: Counters,
}

// ---------------------------------------------------------------------------
// Endpoint memory (chapter 70 §1.6)
// ---------------------------------------------------------------------------

/// The first page of an endpoint's block. Both sides read and write it
/// concurrently, so every field that changes is atomic; the atomics have the
/// layout of the plain integers the C header declares.
#[repr(C)]
#[derive(Debug)]
pub struct ControlBlock {
    /// Copied from Hello: the counter value at which block 0 is due.
    pub epoch_qpc: AtomicI64,
    /// The performance counter's frequency, in counts per second.
    pub qpc_frequency: AtomicI64,
    /// Frames the engine has finished, written after each block.
    pub engine_frames: AtomicU64,
    /// The counter value when the engine last wrote `engine_frames`.
    pub engine_updated_qpc: AtomicI64,
    /// Frames the driver has completed.
    pub driver_frames: AtomicU64,
    /// 1 while the Windows audio engine runs a stream on the endpoint.
    pub running: AtomicU32,
    /// The running stream's packet count and length in frames, written by
    /// the driver when the stream opens; read when `running` turns on.
    pub packet_count: AtomicU32,
    pub packet_frames: AtomicU32,
    /// 1 in copying mode.
    pub copying: AtomicU32,
    pub free_runs: AtomicU64,
    pub missed_periods: AtomicU64,
    pub streams_opened: AtomicU64,
    /// Which packet is the engine's in which period. During period `n`
    /// (from boundary `n` to boundary `n + 1`) the engine's packet is number
    /// `(n - packet0_period) mod packet_count`: on a render endpoint the one
    /// it reads, on a capture endpoint the one it writes. The driver writes
    /// this before it turns `running` on. (Draft addition by the audio
    /// thread's author, W3: the engine cannot know which of a stream's
    /// packets came first.)
    pub packet0_period: AtomicU64,
}

/// The period, in copying mode, whose ring slot the engine reads from a
/// render endpoint during period `n`: slot `(n - RENDER_RING_LAG) mod
/// RING_PERIODS`. The driver copied it in at boundary `n - 1`. A capture
/// endpoint's engine writes slot `n mod RING_PERIODS` during period `n`.
/// (Draft, W3.)
pub const RENDER_RING_LAG: u64 = 2;

/// Where the parts of an endpoint's block sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockLayout {
    pub control: usize,
    pub packets: usize,
    pub packet_bytes: usize,
    /// Present in copying mode only.
    pub ring: Option<usize>,
    pub ring_bytes: usize,
    /// The whole block, a whole number of pages.
    pub len: usize,
}

const fn round_to_page(n: usize) -> usize {
    n.div_ceil(PAGE) * PAGE
}

impl BlockLayout {
    /// The layout for a block with the default packets, in either mode.
    pub const fn new(copying: bool) -> BlockLayout {
        let packet_bytes = (PERIOD_FRAMES * FRAME_BYTES) as usize;
        let packets = PAGE;
        let after_packets = packets + round_to_page(packet_bytes * PACKET_COUNT as usize);
        let ring_bytes = (RING_PERIODS * PERIOD_FRAMES * FRAME_BYTES) as usize;
        if copying {
            BlockLayout {
                control: 0,
                packets,
                packet_bytes,
                ring: Some(after_packets),
                ring_bytes,
                len: after_packets + round_to_page(ring_bytes),
            }
        } else {
            BlockLayout { control: 0, packets, packet_bytes, ring: None, ring_bytes: 0, len: after_packets }
        }
    }

    /// The offset of packet `i` (0 or 1).
    pub const fn packet(&self, i: usize) -> usize {
        self.packets + i * self.packet_bytes
    }

    /// The offset of ring slot `i` (0 … 7), in copying mode.
    pub const fn ring_slot(&self, i: usize) -> Option<usize> {
        match self.ring {
            Some(at) => Some(at + i * self.packet_bytes),
            None => None,
        }
    }
}

// Sizes the C side must match. A change here is a contract change.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Name>() == 128);
    assert!(size_of::<HelloIn>() == 16);
    assert!(size_of::<HelloOut>() == 24);
    assert!(size_of::<CreateIn>() == 260);
    assert!(size_of::<CreateOut>() == 4);
    assert!(size_of::<EndpointIn>() == 4);
    assert!(size_of::<MapOut>() == 16);
    assert!(size_of::<RemoveAllOut>() == 4);
    assert!(size_of::<Counters>() == 24);
    assert!(size_of::<StatusOut>() == 32);
    assert!(size_of::<ControlBlock>() == 88);
    assert!(size_of::<ControlBlock>() <= PAGE);
    assert!(offset_of!(ControlBlock, running) == 40);
    assert!(offset_of!(ControlBlock, free_runs) == 56);
};

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn names_are_checked_as_the_driver_checks_them() {
        let n = Name::encode("CachyQ System").unwrap();
        assert_eq!(n.len, 13);
        assert_eq!(n.check(), Ok(()));
        assert_eq!(Name::encode(""), Err(NameError::Empty));
        assert_eq!(Name::encode(&"x".repeat(63)).map(|n| n.len), Ok(63));
        assert_eq!(Name::encode(&"x".repeat(64)), Err(NameError::TooLong));
        assert_eq!(Name::encode("a\tb"), Err(NameError::ControlCharacter));
        assert_eq!(Name::encode("a\u{85}b"), Err(NameError::ControlCharacter));
        // A character outside the basic plane is two units.
        assert_eq!(Name::encode("🎵").map(|n| n.len), Ok(2));
        let mut bad = Name::EMPTY;
        bad.len = 64;
        assert_eq!(bad.check(), Err(NameError::TooLong));
    }

    #[test]
    fn request_codes_are_distinct_buffered_and_in_the_vendor_range() {
        for (i, a) in code::ALL.iter().enumerate() {
            assert_eq!(a & 3, METHOD_BUFFERED);
            assert!(a >> 16 >= 0x8000);
            assert!((a >> 2) & 0xFFF >= 0x800);
            assert!(code::ALL[i + 1..].iter().all(|b| b != a));
        }
    }

    #[test]
    fn the_block_is_whole_pages_with_page_aligned_parts() {
        for copying in [false, true] {
            let l = BlockLayout::new(copying);
            assert_eq!(l.len % PAGE, 0);
            assert_eq!(l.packets % PAGE, 0);
            assert_eq!(l.packet(1) - l.packet(0), 3840);
            assert!(l.packet(1) + l.packet_bytes <= l.ring.unwrap_or(l.len));
            if let Some(r) = l.ring {
                assert_eq!(r % PAGE, 0);
                assert_eq!(l.ring_bytes, 3840 * 8);
                assert!(r + l.ring_bytes <= l.len);
            }
        }
        assert_eq!(BlockLayout::new(false).len, 3 * PAGE);
        assert_eq!(BlockLayout::new(true).len, 11 * PAGE);
    }
}
