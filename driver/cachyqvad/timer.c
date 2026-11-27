// The boundary timer: the driver's only work per period (chapter 70 §1.6).
//
// Audio needs nothing from it. A stream's position is the performance
// counter, and Windows and the engine both read and write the cyclic buffer
// by themselves. The timer only watches the engine: a period the engine
// missed is counted, a capture endpoint the engine is not feeding is kept
// silent, and an engine that stands still for three periods puts the
// endpoint in free-running until it moves again.

#include "vad.h"

static VOID
VadZeroFrames(_In_ PVAD_ENDPOINT Endpoint, _In_ ULONGLONG First, _In_ ULONG Count, _In_ ULONG BufferFrames)
{
    ULONG at = (ULONG)(First % BufferFrames);
    ULONG head = min(Count, BufferFrames - at);

    RtlZeroMemory(Endpoint->Buffer + (SIZE_T)at * VAD_FRAME_BYTES, (SIZE_T)head * VAD_FRAME_BYTES);
    if (Count > head) {
        RtlZeroMemory(Endpoint->Buffer, (SIZE_T)(Count - head) * VAD_FRAME_BYTES);
    }
}

// At dispatch level, from the timer alone: what it remembers about an
// endpoint (the last four fields) is written nowhere else.
static VOID
VadWatchEndpoint(_In_ PVAD_ENDPOINT Endpoint, _In_ LONGLONG Now, _In_ ULONGLONG Boundary)
{
    VAD_ENDPOINT_CONTROL *control = Endpoint->Control;
    ULONGLONG             due = Boundary * VAD_PERIOD_FRAMES;
    ULONGLONG             engine;
    ULONG                 bufferFrames;
    BOOLEAN               silent = FALSE;

    InterlockedExchange64((volatile LONG64 *)&control->DriverFrames, (LONG64)due);
    if (control->Running == 0) {
        Endpoint->StalledPeriods = 0;
        Endpoint->FreeRunning = FALSE;
        Endpoint->LastEngineFrames = control->EngineFrames;
        Endpoint->LastBoundary = Boundary;
        return;
    }
    // One judgement per period: a tick that comes a hair before its boundary
    // works out the same number as the tick before it.
    if (Boundary == Endpoint->LastBoundary) {
        return;
    }
    Endpoint->LastBoundary = Boundary;

    engine = control->EngineFrames;
    if (engine != Endpoint->LastEngineFrames) {
        Endpoint->LastEngineFrames = engine;
        Endpoint->StalledPeriods = 0;
        if (Endpoint->FreeRunning) {
            Endpoint->FreeRunning = FALSE;
            // No wide strings here: this runs at dispatch level.
            VadTrace("endpoint %lu: the engine moves again\n", Endpoint->Slot + 1);
        }
    } else if (Endpoint->StalledPeriods < MAXULONG) {
        Endpoint->StalledPeriods++;
    }

    if (Endpoint->FreeRunning) {
        silent = TRUE;
    } else if (Endpoint->StalledPeriods >= VAD_FREE_RUN_PERIODS) {
        Endpoint->FreeRunning = TRUE;
        InterlockedIncrement64(&control->FreeRuns);
        VadTrace("endpoint %lu: free-running, the engine stands at frame %llu\n", Endpoint->Slot + 1, engine);
        silent = TRUE;
    } else if (engine < due) {
        // Block (Boundary - 1) is not finished: the engine is more than a
        // period late.
        InterlockedIncrement64(&control->MissedPeriods);
        silent = TRUE;
    }

    bufferFrames = control->BufferFrames;
    if (silent && Endpoint->Kind == VAD_KIND_CAPTURE && bufferFrames == VAD_BUFFER_FRAMES) {
        // What Windows reads next is what the engine failed to write.
        ULONGLONG position = VadStreamPosition(Now - control->StreamRunQpc, g_Vad.QpcFrequency);
        VadZeroFrames(Endpoint, position, 2 * VAD_PERIOD_FRAMES, bufferFrames);
    }
}

static EVT_WDF_TIMER VadEvtTimer;
static VOID
VadEvtTimer(_In_ WDFTIMER Timer)
{
    LONGLONG  now = VadQpc();
    ULONGLONG boundary = 0;
    LONGLONG  next;
    LONGLONG  hns;
    ULONG     i;

    // No lock: the table's lock is a mutex of passive level. The timer
    // reads its own list of the endpoints, one interlocked pointer each; an
    // endpoint taken off the list stays in memory until this callback is
    // over (VadEndpointFree). A tick that comes after the timer was told to
    // stop does nothing and is not followed by another.
    if (ReadNoFence(&g_Vad.TimerRun) == 0 || g_Vad.QpcFrequency <= 0) {
        return;
    }
    if (now >= g_Vad.EpochQpc) {
        boundary = VadStreamPosition(now - g_Vad.EpochQpc, g_Vad.QpcFrequency) / VAD_PERIOD_FRAMES;
        for (i = 0; i < VAD_MAX_ENDPOINTS; i++) {
            PVAD_ENDPOINT endpoint = (PVAD_ENDPOINT)ReadPointerAcquire(&g_Vad.Watch[i]);
            if (endpoint != NULL && ReadNoFence(&endpoint->State) != VadGone) {
                VadWatchEndpoint(endpoint, now, boundary);
            }
        }
        next = VadBoundaryQpc(g_Vad.EpochQpc, g_Vad.QpcFrequency, boundary + 1);
    } else {
        next = g_Vad.EpochQpc;
    }

    // Aim at the next boundary itself, so lateness never adds up. Hello
    // keeps the epoch between the counter's zero and an hour ahead of now,
    // so nothing here can overflow: an old epoch only makes the boundary
    // number large, and the next boundary is still less than a period away.
    // A wait of more than a tenth of a second is cut to that all the same.
    if (next - now > g_Vad.QpcFrequency / 10) {
        hns = 1000000;
    } else {
        hns = (next - now) * 10000000 / g_Vad.QpcFrequency;
        if (hns < 1000) {
            hns = 1000;
        }
    }
    WdfTimerStart(Timer, -hns);
}

NTSTATUS
VadTimerCreate(_In_ WDFDEVICE Control)
{
    WDF_TIMER_CONFIG      config;
    WDF_OBJECT_ATTRIBUTES attributes;

    WDF_TIMER_CONFIG_INIT(&config, VadEvtTimer);
    config.AutomaticSerialization = FALSE;
    config.UseHighResolutionTimer = WdfTrue;
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    attributes.ParentObject = Control;
    return WdfTimerCreate(&config, &attributes, &g_Vad.Timer);
}

// Lock held.
VOID
VadTimerStart(VOID)
{
    if (g_Vad.Timer != NULL && InterlockedExchange(&g_Vad.TimerRun, 1) == 0) {
        WdfTimerStart(g_Vad.Timer, WDF_REL_TIMEOUT_IN_MS(1));
    }
}

// Lock held, passive level. Returns once the callback is not running.
VOID
VadTimerStop(VOID)
{
    InterlockedExchange(&g_Vad.TimerRun, 0);
    if (g_Vad.Timer != NULL) {
        // A callback that read the flag before it changed starts the timer
        // once more as it ends. The first stop waits that callback out; the
        // second takes back the tick it started, or waits out that tick,
        // which sees the flag and starts nothing.
        WdfTimerStop(g_Vad.Timer, TRUE);
        WdfTimerStop(g_Vad.Timer, TRUE);
    }
}
