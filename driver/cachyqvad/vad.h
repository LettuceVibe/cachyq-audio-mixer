// cachyqvad.sys: the virtual audio driver of CachyQ Virtual Audio Mixer.
//
// An ACX driver for Windows 11. Its root device shows nothing by itself. A
// program that opens the control device can create endpoints; each is a
// child device with one ACX circuit, and each shares one block of memory
// with that program. Everything a handle created goes when the handle is
// cleaned up, however the owning process ended.
//
// Written from Microsoft's WDF, ACX and kernel documentation and the WDK's
// headers. No driver sample was used.

#pragma once

#include <ntifs.h>
#include <wdf.h>
#include <initguid.h>
#include <devpropdef.h>
#include <devpkey.h>
#include <windef.h>
#define NOBITMAP
#include <mmreg.h>
#include <ks.h>
#include <ksmedia.h>
#include <ntstrsafe.h>
#include <acx.h>
#include <devguid.h>

#include "..\include\cachyqvad_contract.h"

#define VAD_TAG 'dVqC'
#define VAD_BUFFER_BYTES (VAD_BUFFER_FRAMES * VAD_FRAME_BYTES)

// Creation, removal, clean-up and free-running only; never per block.
#define VadTrace(...) DbgPrintEx(DPFLTR_IHVAUDIO_ID, DPFLTR_INFO_LEVEL, "cachyqvad: " __VA_ARGS__)

typedef enum _VAD_STATE {
    VadLive = 0,       // the child device exists or is being created
    VadDeparting = 1,  // removal asked for, not yet complete
    VadGone = 2,       // the child device is gone
} VAD_STATE;

// One endpoint. Reference-counted: its slot in the handle's table, its child
// device, an open stream and that stream's packets each hold one reference,
// and the memory goes with the last (chapter 70 §1.3).
typedef struct _VAD_ENDPOINT {
    LONG       Refs;
    LIST_ENTRY Link;                       // in g_Vad.Endpoints until Gone; TableLock
    ULONG      Slot;                       // index in the table, or VAD_NO_SLOT; TableLock
    ULONG      Kind;
    WCHAR      Key[VAD_MAX_NAME_UNITS + 1];
    WCHAR      Instance[VAD_MAX_NAME_UNITS + 1];   // the key as a device instance id
    WCHAR      Name[VAD_MAX_NAME_UNITS + 1];

    // The block: a section, so that the owner's view of it is the system's
    // to tear down, mapped and locked here for the driver and the stream.
    HANDLE                Section;         // kernel handle
    PVOID                 SectionObject;
    PVOID                 View;            // system-space view, VAD_BLOCK_BYTES; pageable address
    PMDL                  Mdl;             // locks the view's pages
    // The driver's own, non-paged mapping of the locked pages. The timer
    // works at dispatch level, where the view's address must not be touched:
    // locking pins the pages, not the address they were locked through.
    VAD_ENDPOINT_CONTROL *Control;         // start of the mapping
    PUCHAR                Buffer;          // the mapping + VAD_BLOCK_BUFFER_OFFSET

    // The owner's view. Lock (the wait lock).
    PVOID     UserView;
    PEPROCESS UserProcess;

    WDFDEVICE Child;                       // NULL once removal started or done; TableLock
    LONG      State;                       // VAD_STATE; written under TableLock
    BOOLEAN   RemoveWanted;                // removal asked for; retried until it starts. Lock
    PVOID     RunStream;                   // the stream that set Control->Running, or NULL

    // What the boundary timer remembers: the timer's alone.
    ULONGLONG LastEngineFrames;
    ULONGLONG LastBoundary;                // the boundary last judged
    ULONG     StalledPeriods;
    BOOLEAN   FreeRunning;
} VAD_ENDPOINT, *PVAD_ENDPOINT;

#define VAD_NO_SLOT 0xFFFFFFFFu

// The table's lock. Passive level (or APC level) only.
#define VadTableLock()   KeAcquireGuardedMutex(&g_Vad.TableLock)
#define VadTableUnlock() KeReleaseGuardedMutex(&g_Vad.TableLock)

// One endpoint number of the handle. After the endpoint is gone the slot
// still answers Status with "removed" until it is needed again.
typedef struct _VAD_SLOT {
    PVAD_ENDPOINT Endpoint;
    BOOLEAN       Removed;
    VAD_COUNTERS  Counters;
    ULONGLONG     FreedAt;                 // order of becoming free, oldest reused first
} VAD_SLOT;

typedef struct _VAD_GLOBALS {
    WDFWAITLOCK Lock;                      // one request, clean-up or device change at a time
    // Slots, the list, endpoint states. A mutex, taken at passive level only:
    // the driver never raises the interrupt level from a thread, so nothing
    // it does at a creation or removal holds a processor at dispatch level
    // (and Driver Verifier's forced IRQL checking, which throws out the
    // system's pageable memory at every such raise, has nothing to act on).
    KGUARDED_MUTEX TableLock;
    // What the boundary timer watches: Slots[i].Endpoint again, read by the
    // timer at dispatch level without a lock. Written under TableLock with
    // an interlocked exchange. An endpoint's memory outlives its entry here:
    // VadEndpointFree waits for the timer's callback to be over first.
    PVOID volatile Watch[VAD_MAX_ENDPOINTS];
    WDFDEVICE   Root;                      // NULL while the root device is not started
    WDFDEVICE   Control;
    WDFTIMER    Timer;
    LONG        ControlOpen;
    BOOLEAN     HelloDone;
    volatile LONG TimerRun;                // read by the timer without a lock
    LONGLONG    EpochQpc;
    LONGLONG    QpcFrequency;
    VAD_SLOT    Slots[VAD_MAX_ENDPOINTS];
    ULONGLONG   FreeOrder;
    LIST_ENTRY  Endpoints;
    // What Windows asked a stream for that the driver refused; for tracing.
    LONG        RefusedStreams;
    ULONG       LastRefusedCount;
    ULONG       LastRefusedBytes;
} VAD_GLOBALS;

extern VAD_GLOBALS g_Vad;

typedef struct _FILE_CONTEXT {
    BOOLEAN IsControl;
} FILE_CONTEXT, *PFILE_CONTEXT;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(FILE_CONTEXT, VadFileContext)

typedef struct _CHILD_CONTEXT {
    PVAD_ENDPOINT Endpoint;
    ACXCIRCUIT    Circuit;
} CHILD_CONTEXT, *PCHILD_CONTEXT;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(CHILD_CONTEXT, VadChildContext)

typedef struct _STREAM_CONTEXT {
    // The endpoint, referenced from the allocation of the stream's packets
    // to their release. Both callbacks run at passive level, which the last
    // release needs; the stream object's own clean-up need not.
    PVAD_ENDPOINT PacketOwner;
    PMDL          PacketMdl;
    // The position is the counter since RunQpc while the stream runs, and
    // stands still at PausedFrames while it does not.
    LONG          Running;
    LONGLONG      RunQpc;
    ULONGLONG     PausedFrames;
} STREAM_CONTEXT, *PSTREAM_CONTEXT;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(STREAM_CONTEXT, VadStreamContext)

// endpoint.c
NTSTATUS VadEndpointCreate(_In_ const VAD_CREATE_IN *In, _Out_ ULONG *Number);
VOID     VadEndpointStartRemoval(_In_ PVAD_ENDPOINT Endpoint, _In_z_ PCSTR Why);
VOID     VadEndpointUnmapUser(_In_ PVAD_ENDPOINT Endpoint);
VOID     VadEndpointReference(_In_ PVAD_ENDPOINT Endpoint);
VOID     VadEndpointRelease(_In_ PVAD_ENDPOINT Endpoint);
VOID     VadEndpointsRootGone(VOID);
VOID     VadEndpointsRetryRemovals(VOID);

// circuit.c
NTSTATUS VadCircuitCreate(_In_ WDFDEVICE Child);

// control.c
NTSTATUS VadControlCreate(_In_ WDFDRIVER Driver);
VOID     VadControlRootGone(VOID);

// timer.c
NTSTATUS VadTimerCreate(_In_ WDFDEVICE Control);
VOID     VadTimerStart(VOID);
VOID     VadTimerStop(VOID);

static __inline LONGLONG
VadQpc(VOID)
{
    return KeQueryPerformanceCounter(NULL).QuadPart;
}
