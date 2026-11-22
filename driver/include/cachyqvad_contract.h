// The contract between the engine and cachyqvad.sys, version 1.
// GENERATED from crates/cachyq-vad-contract by its tests/header.rs. Do not edit:
// change the crate, then run its tests with CACHYQ_WRITE_HEADER=1.

#pragma once

#define VAD_CONTRACT_VERSION 1u

// The control device.
#define VAD_CONTROL_NT_NAME  L"\\Device\\cachyqvad"
#define VAD_CONTROL_DOS_NAME L"\\DosDevices\\cachyqvad"

// Generated once for this driver; contract version 1 does not use it.
#define VAD_INTERFACE_GUID_INIT { 0x0992665f, 0xa2ec, 0x4133, { 0xac, 0x37, 0xcf, 0x29, 0x6e, 0xc5, 0x82, 0x78 } }

// Audio format and timing.
#define VAD_SAMPLE_RATE 48000u
#define VAD_CHANNELS 2u
#define VAD_FRAME_BYTES 8u
#define VAD_PERIOD_FRAMES 480u
#define VAD_BUFFER_FRAMES 2560u
#define VAD_BUFFER_PAGES 5u
#define VAD_BLOCK_BYTES 24576u
#define VAD_BLOCK_BUFFER_OFFSET 4096u
#define VAD_CAPTURE_WRITE_AHEAD_PERIODS 1u
#define VAD_FREE_RUN_PERIODS 3u
#define VAD_MAX_ENDPOINTS 32u
#define VAD_MAX_NAME_UNITS 63u
#define VAD_FORMAT_FLOAT32 1u
#define VAD_FORMAT_INT32 2u
#define VAD_ENDPOINT_FORMAT 2u
#define VAD_KIND_RENDER 1u
#define VAD_KIND_CAPTURE 2u

// Request codes: device type 0xC51A, buffered, any access.
#define VAD_IOCTL_HELLO 0xC51A2000u
#define VAD_IOCTL_CREATE_ENDPOINT 0xC51A2004u
#define VAD_IOCTL_MAP_ENDPOINT 0xC51A2008u
#define VAD_IOCTL_REMOVE_ENDPOINT 0xC51A200Cu
#define VAD_IOCTL_REMOVE_ALL 0xC51A2010u
#define VAD_IOCTL_STATUS 0xC51A2014u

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

// The layout the engine was built against.
C_ASSERT(sizeof(VAD_NAME) == 128);
C_ASSERT(sizeof(VAD_HELLO_IN) == 16);
C_ASSERT(sizeof(VAD_HELLO_OUT) == 24);
C_ASSERT(sizeof(VAD_CREATE_IN) == 260);
C_ASSERT(sizeof(VAD_CREATE_OUT) == 4);
C_ASSERT(sizeof(VAD_ENDPOINT_IN) == 4);
C_ASSERT(sizeof(VAD_MAP_OUT) == 16);
C_ASSERT(sizeof(VAD_REMOVE_ALL_OUT) == 4);
C_ASSERT(sizeof(VAD_COUNTERS) == 24);
C_ASSERT(sizeof(VAD_STATUS_OUT) == 32);
C_ASSERT(sizeof(VAD_ENDPOINT_CONTROL) == 88);
C_ASSERT(FIELD_OFFSET(VAD_ENDPOINT_CONTROL, EngineFrames) == 16);
C_ASSERT(FIELD_OFFSET(VAD_ENDPOINT_CONTROL, DriverFrames) == 32);
C_ASSERT(FIELD_OFFSET(VAD_ENDPOINT_CONTROL, StreamRunQpc) == 40);
C_ASSERT(FIELD_OFFSET(VAD_ENDPOINT_CONTROL, Running) == 48);
C_ASSERT(FIELD_OFFSET(VAD_ENDPOINT_CONTROL, RunGeneration) == 52);
C_ASSERT(FIELD_OFFSET(VAD_ENDPOINT_CONTROL, BufferFrames) == 56);
C_ASSERT(FIELD_OFFSET(VAD_ENDPOINT_CONTROL, Copying) == 60);
C_ASSERT(FIELD_OFFSET(VAD_ENDPOINT_CONTROL, FreeRuns) == 64);
C_ASSERT(FIELD_OFFSET(VAD_ENDPOINT_CONTROL, MissedPeriods) == 72);
C_ASSERT(FIELD_OFFSET(VAD_ENDPOINT_CONTROL, StreamsOpened) == 80);
C_ASSERT(FIELD_OFFSET(VAD_CREATE_IN, Key) == 4);
C_ASSERT(FIELD_OFFSET(VAD_CREATE_IN, Name) == 132);
C_ASSERT(FIELD_OFFSET(VAD_STATUS_OUT, Counters) == 8);
C_ASSERT(VAD_BUFFER_FRAMES * VAD_FRAME_BYTES == VAD_BUFFER_PAGES * 4096u);
