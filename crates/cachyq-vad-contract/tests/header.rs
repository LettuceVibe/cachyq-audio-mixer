//! Builds the C header the driver includes from the crate's own values and
//! compares it with the file in `driver/include`. A stale file fails here.
//! Run with `CACHYQ_WRITE_HEADER=1` to write the file after a contract change.

use cachyq_vad_contract as c;
use core::mem::{offset_of, size_of};
use std::fmt::Write as _;
use std::path::PathBuf;

fn header() -> String {
    let mut h = String::new();
    let w = &mut h;
    let g = c::CONTROL_INTERFACE_GUID;
    writeln!(w, "// The contract between the engine and cachyqvad.sys, version {}.", c::CONTRACT_VERSION).unwrap();
    writeln!(w, "// GENERATED from crates/cachyq-vad-contract by its tests/header.rs. Do not edit:").unwrap();
    writeln!(w, "// change the crate, then run its tests with CACHYQ_WRITE_HEADER=1.").unwrap();
    writeln!(w, "\n#pragma once\n").unwrap();
    writeln!(w, "#define VAD_CONTRACT_VERSION {}u", c::CONTRACT_VERSION).unwrap();
    writeln!(w, "\n// The control device.").unwrap();
    writeln!(w, "#define VAD_CONTROL_NT_NAME  L\"{}\"", c::CONTROL_DEVICE_NT_NAME.replace('\\', "\\\\")).unwrap();
    writeln!(w, "#define VAD_CONTROL_DOS_NAME L\"{}\"", c::CONTROL_DEVICE_DOS_NAME.replace('\\', "\\\\")).unwrap();
    writeln!(w, "\n// Generated once for this driver; contract version {} does not use it.", c::CONTRACT_VERSION).unwrap();
    writeln!(
        w,
        "#define VAD_INTERFACE_GUID_INIT {{ 0x{:08x}, 0x{:04x}, 0x{:04x}, {{ {} }} }}",
        g.data1,
        g.data2,
        g.data3,
        g.data4.iter().map(|b| format!("0x{b:02x}")).collect::<Vec<_>>().join(", ")
    )
    .unwrap();

    writeln!(w, "\n// Audio format and timing.").unwrap();
    for (name, value) in [
        ("VAD_SAMPLE_RATE", c::SAMPLE_RATE as u64),
        ("VAD_CHANNELS", c::CHANNELS as u64),
        ("VAD_FRAME_BYTES", c::FRAME_BYTES as u64),
        ("VAD_PERIOD_FRAMES", c::PERIOD_FRAMES as u64),
        ("VAD_BUFFER_FRAMES", c::BUFFER_FRAMES as u64),
        ("VAD_BUFFER_PAGES", c::BUFFER_PAGES as u64),
        ("VAD_BLOCK_BYTES", c::EndpointLayout::LEN as u64),
        ("VAD_BLOCK_BUFFER_OFFSET", c::EndpointLayout::BUFFER as u64),
        ("VAD_CAPTURE_WRITE_AHEAD_PERIODS", c::CAPTURE_WRITE_AHEAD_PERIODS),
        ("VAD_FREE_RUN_PERIODS", c::FREE_RUN_PERIODS),
        ("VAD_MAX_ENDPOINTS", c::MIN_ENDPOINTS as u64),
        ("VAD_MAX_NAME_UNITS", c::MAX_NAME_UNITS as u64),
        ("VAD_FORMAT_FLOAT32", c::SampleFormat::Float32 as u64),
        ("VAD_FORMAT_INT32", c::SampleFormat::Int32 as u64),
        ("VAD_ENDPOINT_FORMAT", c::ENDPOINT_FORMAT as u64),
        ("VAD_KIND_RENDER", c::EndpointKind::Render as u64),
        ("VAD_KIND_CAPTURE", c::EndpointKind::Capture as u64),
    ] {
        writeln!(w, "#define {name} {value}u").unwrap();
    }

    writeln!(w, "\n// Request codes: device type 0x{:04X}, buffered, any access.", c::DEVICE_TYPE).unwrap();
    for (name, value) in [
        ("VAD_IOCTL_HELLO", c::code::HELLO),
        ("VAD_IOCTL_CREATE_ENDPOINT", c::code::CREATE_ENDPOINT),
        ("VAD_IOCTL_MAP_ENDPOINT", c::code::MAP_ENDPOINT),
        ("VAD_IOCTL_REMOVE_ENDPOINT", c::code::REMOVE_ENDPOINT),
        ("VAD_IOCTL_REMOVE_ALL", c::code::REMOVE_ALL),
        ("VAD_IOCTL_STATUS", c::code::STATUS),
    ] {
        writeln!(w, "#define {name} 0x{value:08X}u").unwrap();
    }

    w.push_str(
        r#"
// Request records. Every request has exactly these sizes.
#pragma pack(push, 8)

typedef struct _VAD_NAME {
    unsigned short Len;                       // code units in use, 1 to 63
    unsigned short Units[VAD_MAX_NAME_UNITS]; // UTF-16, zero past Len
} VAD_NAME;

typedef struct _VAD_HELLO_IN {
    unsigned long ContractVersion;
    unsigned long Reserved;
    long long     EpochQpc;        // the counter value at which block 0 is due
} VAD_HELLO_IN;

typedef struct _VAD_HELLO_OUT {
    unsigned long ContractVersion;
    unsigned long MaxEndpoints;
    unsigned long Format;          // VAD_FORMAT_*
    unsigned long PacketFrames;    // the period, VAD_PERIOD_FRAMES
    unsigned long Copying;         // always 0 in this version
    unsigned long Reserved;
} VAD_HELLO_OUT;

typedef struct _VAD_CREATE_IN {
    unsigned long Kind;            // VAD_KIND_*
    VAD_NAME      Key;
    VAD_NAME      Name;
} VAD_CREATE_IN;

typedef struct _VAD_CREATE_OUT {
    unsigned long Endpoint;
} VAD_CREATE_OUT;

// The input of Map endpoint, Remove endpoint and Status.
typedef struct _VAD_ENDPOINT_IN {
    unsigned long Endpoint;
} VAD_ENDPOINT_IN;

typedef struct _VAD_MAP_OUT {
    unsigned long long Address;
    unsigned long long Length;
} VAD_MAP_OUT;

typedef struct _VAD_REMOVE_ALL_OUT {
    unsigned long Started;
} VAD_REMOVE_ALL_OUT;

typedef struct _VAD_COUNTERS {
    unsigned long long FreeRuns;
    unsigned long long MissedPeriods;
    unsigned long long StreamsOpened;
} VAD_COUNTERS;

typedef struct _VAD_STATUS_OUT {
    unsigned long Running;
    unsigned long Removed;
    VAD_COUNTERS  Counters;
} VAD_STATUS_OUT;

// The first page of an endpoint's block. Shared with the engine: touch the
// fields only with interlocked or volatile accesses. The engine writes
// EngineFrames and EngineUpdatedQpc; the driver writes the rest.
typedef struct _VAD_ENDPOINT_CONTROL {
    volatile long long          EpochQpc;
    volatile long long          QpcFrequency;
    volatile unsigned long long EngineFrames;
    volatile long long          EngineUpdatedQpc;
    volatile unsigned long long DriverFrames;
    volatile long long          StreamRunQpc;
    volatile long               Running;
    volatile long               RunGeneration;
    volatile unsigned long      BufferFrames;
    volatile unsigned long      Copying;
    volatile long long          FreeRuns;
    volatile long long          MissedPeriods;
    volatile long long          StreamsOpened;
} VAD_ENDPOINT_CONTROL;

#pragma pack(pop)

// A stream's position in frames, ElapsedQpc ticks after it started. The
// engine computes it with the same arithmetic.
static __inline unsigned long long
VadStreamPosition(long long ElapsedQpc, long long QpcFrequency)
{
    unsigned long long e, f;
    if (ElapsedQpc <= 0 || QpcFrequency <= 0) {
        return 0;
    }
    e = (unsigned long long)ElapsedQpc;
    f = (unsigned long long)QpcFrequency;
    return (e / f) * VAD_SAMPLE_RATE + (e % f) * VAD_SAMPLE_RATE / f;
}

// The counter value at which period boundary N falls.
static __inline long long
VadBoundaryQpc(long long EpochQpc, long long QpcFrequency, unsigned long long N)
{
    unsigned long long f = (unsigned long long)QpcFrequency;
    unsigned long long frames = N * VAD_PERIOD_FRAMES;
    unsigned long long ticks = (frames / VAD_SAMPLE_RATE) * f + (frames % VAD_SAMPLE_RATE) * f / VAD_SAMPLE_RATE;
    return EpochQpc + (long long)ticks;
}

"#,
    );

    writeln!(w, "// The layout the engine was built against.").unwrap();
    for (ty, size) in [
        ("VAD_NAME", size_of::<c::Name>()),
        ("VAD_HELLO_IN", size_of::<c::HelloIn>()),
        ("VAD_HELLO_OUT", size_of::<c::HelloOut>()),
        ("VAD_CREATE_IN", size_of::<c::CreateIn>()),
        ("VAD_CREATE_OUT", size_of::<c::CreateOut>()),
        ("VAD_ENDPOINT_IN", size_of::<c::EndpointIn>()),
        ("VAD_MAP_OUT", size_of::<c::MapOut>()),
        ("VAD_REMOVE_ALL_OUT", size_of::<c::RemoveAllOut>()),
        ("VAD_COUNTERS", size_of::<c::Counters>()),
        ("VAD_STATUS_OUT", size_of::<c::StatusOut>()),
        ("VAD_ENDPOINT_CONTROL", size_of::<c::EndpointControl>()),
    ] {
        writeln!(w, "C_ASSERT(sizeof({ty}) == {size});").unwrap();
    }
    for (field, offset) in [
        ("EngineFrames", offset_of!(c::EndpointControl, engine_frames)),
        ("DriverFrames", offset_of!(c::EndpointControl, driver_frames)),
        ("StreamRunQpc", offset_of!(c::EndpointControl, stream_run_qpc)),
        ("Running", offset_of!(c::EndpointControl, running)),
        ("RunGeneration", offset_of!(c::EndpointControl, run_generation)),
        ("BufferFrames", offset_of!(c::EndpointControl, buffer_frames)),
        ("Copying", offset_of!(c::EndpointControl, copying)),
        ("FreeRuns", offset_of!(c::EndpointControl, free_runs)),
        ("MissedPeriods", offset_of!(c::EndpointControl, missed_periods)),
        ("StreamsOpened", offset_of!(c::EndpointControl, streams_opened)),
    ] {
        writeln!(w, "C_ASSERT(FIELD_OFFSET(VAD_ENDPOINT_CONTROL, {field}) == {offset});").unwrap();
    }
    writeln!(w, "C_ASSERT(FIELD_OFFSET(VAD_CREATE_IN, Key) == {});", offset_of!(c::CreateIn, key)).unwrap();
    writeln!(w, "C_ASSERT(FIELD_OFFSET(VAD_CREATE_IN, Name) == {});", offset_of!(c::CreateIn, name)).unwrap();
    writeln!(w, "C_ASSERT(FIELD_OFFSET(VAD_STATUS_OUT, Counters) == {});", offset_of!(c::StatusOut, counters)).unwrap();
    writeln!(w, "C_ASSERT(VAD_BUFFER_FRAMES * VAD_FRAME_BYTES == VAD_BUFFER_PAGES * 4096u);").unwrap();
    h
}

#[test]
fn the_checked_in_header_is_current() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../driver/include/cachyqvad_contract.h");
    let want = header();
    if std::env::var_os("CACHYQ_WRITE_HEADER").is_some() {
        std::fs::write(&path, &want).expect("write the header");
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert!(
        have == want,
        "driver/include/cachyqvad_contract.h is stale: run this test with CACHYQ_WRITE_HEADER=1 and commit the file"
    );
}
