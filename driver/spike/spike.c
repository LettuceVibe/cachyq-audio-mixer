// W2 step 1: the driver spike. Not the shipping driver.
//
// It answers, in the test VM, the questions the contract depends on:
//   - which packet count and sizes the Windows audio engine asks an ACX
//     stream for, and whether a 32-bit float pin format is accepted;
//   - whether a control interface on the root device can keep its opens
//     apart from ACX's own;
//   - in which process the handle clean-up runs when the owner is killed,
//     so a user mapping of locked pages can be torn down there;
//   - what an endpoint created twice with the same key looks like to Windows.
//
// Everything it learns goes into a small text log that the test tool drains
// through a request, because the VM has no kernel debugger attached.
//
// Written from Microsoft's WDF and ACX documentation and the WDK headers.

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

// {0992665F-A2EC-4133-AC37-CF296EC58278}: the control interface's class,
// generated once for this driver (chapter 70 UNKNOWN 6).
DEFINE_GUID(GUID_DEVINTERFACE_CACHYQVAD_CONTROL,
    0x0992665f, 0xa2ec, 0x4133, 0xac, 0x37, 0xcf, 0x29, 0x6e, 0xc5, 0x82, 0x78);

#define VAD_TAG 'dVqC'

#define VAD_SAMPLE_RATE   48000u
#define VAD_CHANNELS      2u
#define VAD_FRAME_BYTES   8u
#define VAD_PERIOD_FRAMES 480u
#define VAD_PACKET_BYTES  (VAD_PERIOD_FRAMES * VAD_FRAME_BYTES)
#define VAD_BUFFER_FRAMES 2560u               // what the Windows audio engine asks for
#define VAD_BUFFER_BYTES  (VAD_BUFFER_FRAMES * VAD_FRAME_BYTES)   // five pages
#define VAD_BLOCK_BYTES   (PAGE_SIZE + VAD_BUFFER_BYTES)          // control page + cyclic buffer

// The start of the control page, as round two of the spike shares it.
typedef struct _SPIKE_CONTROL {
    volatile LONG64 RunStartQpc;      // counter value when the stream last started
    volatile LONG64 QpcFrequency;
    volatile LONG   Running;
    volatile ULONG  BufferBytes;      // the running stream's cyclic buffer
    volatile LONG64 PositionAsks;     // how often Windows asked for the position
} SPIKE_CONTROL;
#define VAD_MAX_ENDPOINTS 32u
#define VAD_NAME_UNITS    63u

#define VAD_KIND_RENDER  1u
#define VAD_KIND_CAPTURE 2u

#define VAD_IOCTL(n) CTL_CODE(0xC51A, 0x800 + (n), METHOD_BUFFERED, FILE_ANY_ACCESS)
#define IOCTL_SPIKE_CREATE  VAD_IOCTL(1)
#define IOCTL_SPIKE_MAP     VAD_IOCTL(2)
#define IOCTL_SPIKE_REMOVE  VAD_IOCTL(3)
#define IOCTL_SPIKE_STATUS  VAD_IOCTL(5)
#define IOCTL_SPIKE_LOG     VAD_IOCTL(0x40)

#pragma pack(push, 8)
typedef struct _SPIKE_NAME {
    USHORT Len;
    WCHAR  Units[VAD_NAME_UNITS];
} SPIKE_NAME;

typedef struct _SPIKE_CREATE_IN {
    ULONG      Kind;
    SPIKE_NAME Key;
    SPIKE_NAME Name;
} SPIKE_CREATE_IN;

typedef struct _SPIKE_ENDPOINT_IO {
    ULONG Endpoint;
} SPIKE_ENDPOINT_IO;

typedef struct _SPIKE_MAP_OUT {
    ULONGLONG Address;
    ULONGLONG Length;
} SPIKE_MAP_OUT;

typedef struct _SPIKE_STATUS_OUT {
    ULONG     Running;
    ULONG     Removed;
    ULONGLONG PacketsCompleted;
    ULONGLONG StreamsOpened;
} SPIKE_STATUS_OUT;
#pragma pack(pop)

// ---------------------------------------------------------------------------
// The log
// ---------------------------------------------------------------------------

#define LOG_BYTES 16384u
static CHAR       g_Log[LOG_BYTES];
static ULONG      g_LogUsed;
static KSPIN_LOCK g_LogLock;

static VOID
SpikeLog(_In_z_ PCSTR Format, ...)
{
    CHAR    line[256];
    va_list args;
    size_t  len = 0;
    KIRQL   irql;

    va_start(args, Format);
    (VOID)RtlStringCbVPrintfA(line, sizeof(line) - 2, Format, args);
    va_end(args);
    (VOID)RtlStringCbCatA(line, sizeof(line), "\n");
    (VOID)RtlStringCbLengthA(line, sizeof(line), &len);

    KeAcquireSpinLock(&g_LogLock, &irql);
    if (g_LogUsed + len <= LOG_BYTES) {
        RtlCopyMemory(g_Log + g_LogUsed, line, len);
        g_LogUsed += (ULONG)len;
    }
    KeReleaseSpinLock(&g_LogLock, irql);
}

// ---------------------------------------------------------------------------
// Objects
// ---------------------------------------------------------------------------

typedef struct _VAD_ENDPOINT {
    LONG      Refs;
    ULONG     Number;
    ULONG     Kind;
    WCHAR     Key[VAD_NAME_UNITS + 1];
    WCHAR     Name[VAD_NAME_UNITS + 1];
    PVOID     Block;        // VAD_BLOCK_BYTES of non-paged, page-aligned memory
    PMDL      BlockMdl;     // describes all of it, for the user mapping
    WDFDEVICE Child;
    LONG      RemoveStarted;
    LONG      Removed;
    PVOID     UserAddress;
    PEPROCESS UserProcess;
    LONG      Running;
    LONG64    PacketsCompleted;
    LONG64    StreamsOpened;
} VAD_ENDPOINT, *PVAD_ENDPOINT;

typedef struct _ROOT_CONTEXT {
    WDFWAITLOCK   Lock;
    LONG          ControlOpen;
    WDFDEVICE     Control;
    PVAD_ENDPOINT Endpoints[VAD_MAX_ENDPOINTS];
} ROOT_CONTEXT, *PROOT_CONTEXT;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(ROOT_CONTEXT, RootContext)

typedef struct _FILE_CONTEXT {
    BOOLEAN IsControl;
} FILE_CONTEXT, *PFILE_CONTEXT;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(FILE_CONTEXT, FileContext)

// The control device: a device object of the driver's own, outside ACX,
// because an ACX device never passes handle clean-up to the driver.
typedef struct _CONTROL_CONTEXT {
    WDFDEVICE Root;
} CONTROL_CONTEXT, *PCONTROL_CONTEXT;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(CONTROL_CONTEXT, ControlContext)

typedef struct _CHILD_CONTEXT {
    PVAD_ENDPOINT Endpoint;
    ACXCIRCUIT    Circuit;
} CHILD_CONTEXT, *PCHILD_CONTEXT;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(CHILD_CONTEXT, ChildContext)

typedef struct _STREAM_CONTEXT {
    PVAD_ENDPOINT Endpoint;
    PVAD_ENDPOINT PacketOwner;  // held from AllocateRtPackets to FreeRtPackets
    ACXSTREAM     Stream;
    WDFTIMER      Timer;
    LONG          CurrentPacket;
    LONG64        RunStartQpc;
    BOOLEAN       UsesEndpointPackets;
    PMDL          PacketMdl;
    PVOID         OwnBuffer;
    ULONG         PacketCount;
    ULONG         PacketSize;
} STREAM_CONTEXT, *PSTREAM_CONTEXT;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(STREAM_CONTEXT, StreamContext)

static VOID
EndpointRelease(_In_ PVAD_ENDPOINT Ep, _In_z_ PCSTR Who)
{
    LONG left = InterlockedDecrement(&Ep->Refs);
    SpikeLog("ep %lu: release by %s, %ld left", Ep->Number, Who, left);
    if (left == 0) {
        if (Ep->BlockMdl != NULL) {
            IoFreeMdl(Ep->BlockMdl);
        }
        if (Ep->Block != NULL) {
            ExFreePoolWithTag(Ep->Block, VAD_TAG);
        }
        ExFreePoolWithTag(Ep, VAD_TAG);
    }
}

// ---------------------------------------------------------------------------
// Streams
// ---------------------------------------------------------------------------

static EVT_WDF_TIMER SpikeEvtStreamTimer;
static VOID
SpikeEvtStreamTimer(_In_ WDFTIMER Timer)
{
    PSTREAM_CONTEXT ctx = StreamContext(WdfTimerGetParentObject(Timer));
    LARGE_INTEGER   now = KeQueryPerformanceCounter(NULL);
    ULONG           done = (ULONG)InterlockedIncrement(&ctx->CurrentPacket) - 1;

    InterlockedIncrement64(&ctx->Endpoint->PacketsCompleted);
    (VOID)AcxRtStreamNotifyPacketComplete(ctx->Stream, done, (ULONGLONG)now.QuadPart);
}

static EVT_ACX_STREAM_ALLOCATE_RTPACKETS SpikeEvtAllocateRtPackets;
static NTSTATUS
SpikeEvtAllocateRtPackets(_In_ ACXSTREAM Stream, _In_ ULONG PacketCount, _In_ ULONG PacketSize, _Out_ PACX_RTPACKET *Packets)
{
    PSTREAM_CONTEXT ctx = StreamContext(Stream);
    PVAD_ENDPOINT   ep = ctx->Endpoint;
    PACX_RTPACKET   packets;
    ULONG           i;

    *Packets = NULL;
    SpikeLog("ep %lu: AllocateRtPackets count=%lu size=%lu bytes (%lu frames)",
        ep->Number, PacketCount, PacketSize, PacketSize / VAD_FRAME_BYTES);

    if (PacketCount == 0 || PacketCount > 2) {
        return STATUS_INVALID_PARAMETER;
    }
    packets = (PACX_RTPACKET)ExAllocatePool2(POOL_FLAG_NON_PAGED, sizeof(ACX_RTPACKET) * PacketCount, VAD_TAG);
    if (packets == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    for (i = 0; i < PacketCount; i++) {
        ACX_RTPACKET_INIT(&packets[i]);
    }

    if (PacketCount == 1 && PacketSize == VAD_BUFFER_BYTES) {
        // Round two: the one cyclic buffer is the endpoint's own block,
        // after its control page.
        PVOID base = (PUCHAR)ep->Block + PAGE_SIZE;
        PMDL  mdl = IoAllocateMdl(base, VAD_BUFFER_BYTES, FALSE, FALSE, NULL);
        if (mdl == NULL) {
            ExFreePoolWithTag(packets, VAD_TAG);
            return STATUS_INSUFFICIENT_RESOURCES;
        }
        MmBuildMdlForNonPagedPool(mdl);
        RtlZeroMemory(base, VAD_BUFFER_BYTES);
        WDF_MEMORY_DESCRIPTOR_INIT_MDL(&packets[0].RtPacketBuffer, mdl, VAD_BUFFER_BYTES);
        packets[0].RtPacketOffset = 0;
        packets[0].RtPacketSize = PacketSize;
        ctx->PacketMdl = mdl;
        ctx->UsesEndpointPackets = TRUE;
        ((SPIKE_CONTROL *)ep->Block)->BufferBytes = PacketSize;
        SpikeLog("ep %lu: handed out the endpoint's own cyclic buffer", ep->Number);
    } else {
        // Anything else is only observed: give the stream memory of its own
        // so the spike can still watch it run.
        ULONG each = (PacketSize + PAGE_SIZE - 1) & ~(PAGE_SIZE - 1);
        ULONG total = each * PacketCount;
        PVOID buffer = ExAllocatePool2(POOL_FLAG_NON_PAGED, total, VAD_TAG);
        PMDL  mdl;
        if (buffer == NULL) {
            ExFreePoolWithTag(packets, VAD_TAG);
            return STATUS_INSUFFICIENT_RESOURCES;
        }
        mdl = IoAllocateMdl(buffer, total, FALSE, FALSE, NULL);
        if (mdl == NULL) {
            ExFreePoolWithTag(buffer, VAD_TAG);
            ExFreePoolWithTag(packets, VAD_TAG);
            return STATUS_INSUFFICIENT_RESOURCES;
        }
        MmBuildMdlForNonPagedPool(mdl);
        WDF_MEMORY_DESCRIPTOR_INIT_MDL(&packets[0].RtPacketBuffer, mdl, total);
        packets[0].RtPacketOffset = 0;
        packets[0].RtPacketSize = PacketSize;
        if (PacketCount == 2) {
            packets[1].RtPacketBuffer.Type = WdfMemoryDescriptorTypeInvalid;
            packets[1].RtPacketOffset = each;
            packets[1].RtPacketSize = PacketSize;
        }
        ctx->PacketMdl = mdl;
        ctx->OwnBuffer = buffer;
        SpikeLog("ep %lu: unexpected request, gave the stream its own %lu bytes", ep->Number, total);
    }
    ctx->PacketCount = PacketCount;
    ctx->PacketSize = PacketSize;
    InterlockedIncrement(&ep->Refs);
    ctx->PacketOwner = ep;
    *Packets = packets;
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_FREE_RTPACKETS SpikeEvtFreeRtPackets;
static VOID
SpikeEvtFreeRtPackets(_In_ ACXSTREAM Stream, _In_ PACX_RTPACKET Packets, _In_ ULONG PacketCount)
{
    PSTREAM_CONTEXT ctx = StreamContext(Stream);
    UNREFERENCED_PARAMETER(PacketCount);

    // ACX calls this after the stream object's own clean-up callback, so
    // only what was kept for the packets may be used here.
    SpikeLog("FreeRtPackets: stream context endpoint %p, packet owner %p", ctx->Endpoint, ctx->PacketOwner);
    if (ctx->PacketMdl != NULL) {
        IoFreeMdl(ctx->PacketMdl);
        ctx->PacketMdl = NULL;
    }
    if (ctx->OwnBuffer != NULL) {
        ExFreePoolWithTag(ctx->OwnBuffer, VAD_TAG);
        ctx->OwnBuffer = NULL;
    }
    ExFreePoolWithTag(Packets, VAD_TAG);
    if (ctx->PacketOwner != NULL) {
        EndpointRelease(ctx->PacketOwner, "stream packets");
        ctx->PacketOwner = NULL;
    }
}

static EVT_ACX_STREAM_GET_HW_LATENCY SpikeEvtGetHwLatency;
static NTSTATUS
SpikeEvtGetHwLatency(_In_ ACXSTREAM Stream, _Out_ ULONG *FifoSize, _Out_ ULONG *Delay)
{
    UNREFERENCED_PARAMETER(Stream);
    *FifoSize = 0;
    *Delay = 0;
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_SET_RENDER_PACKET SpikeEvtSetRenderPacket;
static NTSTATUS
SpikeEvtSetRenderPacket(_In_ ACXSTREAM Stream, _In_ ULONG Packet, _In_ ULONG Flags, _In_ ULONG EosPacketLength)
{
    PSTREAM_CONTEXT ctx = StreamContext(Stream);
    UNREFERENCED_PARAMETER(EosPacketLength);
    if (Packet < 4) {
        SpikeLog("ep %lu: SetRenderPacket %lu flags %lx (current %ld)", ctx->Endpoint->Number, Packet, Flags, ctx->CurrentPacket);
    }
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_GET_CURRENT_PACKET SpikeEvtGetCurrentPacket;
static NTSTATUS
SpikeEvtGetCurrentPacket(_In_ ACXSTREAM Stream, _Out_ PULONG CurrentPacket)
{
    PSTREAM_CONTEXT ctx = StreamContext(Stream);
    LARGE_INTEGER   frequency;
    LARGE_INTEGER   now = KeQueryPerformanceCounter(&frequency);
    ULONGLONG       frames = (ULONGLONG)(now.QuadPart - ctx->RunStartQpc) * VAD_SAMPLE_RATE / (ULONGLONG)frequency.QuadPart;

    // With one cyclic buffer the "packet" is the lap through it.
    *CurrentPacket = (ULONG)(frames / VAD_BUFFER_FRAMES);
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_GET_CAPTURE_PACKET SpikeEvtGetCapturePacket;
static NTSTATUS
SpikeEvtGetCapturePacket(_In_ ACXSTREAM Stream, _Out_ PULONG LastCapturePacket, _Out_ PULONGLONG QPCPacketStart, _Out_ PBOOLEAN MoreData)
{
    PSTREAM_CONTEXT ctx = StreamContext(Stream);
    LONG            current = ctx->CurrentPacket;
    LARGE_INTEGER   frequency;

    (VOID)KeQueryPerformanceCounter(&frequency);
    *LastCapturePacket = (ULONG)(current - 1);
    *QPCPacketStart = (ULONGLONG)(ctx->RunStartQpc + (LONG64)(current - 1) * frequency.QuadPart / 100);
    *MoreData = FALSE;
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_GET_PRESENTATION_POSITION SpikeEvtGetPresentationPosition;
static NTSTATUS
SpikeEvtGetPresentationPosition(_In_ ACXSTREAM Stream, _Out_ PULONGLONG PositionInBlocks, _Out_ PULONGLONG QPCPosition)
{
    PSTREAM_CONTEXT ctx = StreamContext(Stream);
    LARGE_INTEGER   frequency;
    LARGE_INTEGER   now = KeQueryPerformanceCounter(&frequency);

    // The position is nothing but the clock: frames since the stream started.
    *PositionInBlocks = (ULONGLONG)(now.QuadPart - ctx->RunStartQpc) * VAD_SAMPLE_RATE / (ULONGLONG)frequency.QuadPart;
    *QPCPosition = (ULONGLONG)now.QuadPart;
    if (ctx->Endpoint != NULL) {
        InterlockedIncrement64(&((SPIKE_CONTROL *)ctx->Endpoint->Block)->PositionAsks);
    }
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_PREPARE_HARDWARE SpikeEvtStreamPrepare;
static NTSTATUS
SpikeEvtStreamPrepare(_In_ ACXSTREAM Stream)
{
    SpikeLog("ep %lu: stream prepare", StreamContext(Stream)->Endpoint->Number);
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_RELEASE_HARDWARE SpikeEvtStreamRelease;
static NTSTATUS
SpikeEvtStreamRelease(_In_ ACXSTREAM Stream)
{
    SpikeLog("ep %lu: stream release", StreamContext(Stream)->Endpoint->Number);
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_RUN SpikeEvtStreamRun;
static NTSTATUS
SpikeEvtStreamRun(_In_ ACXSTREAM Stream)
{
    PSTREAM_CONTEXT ctx = StreamContext(Stream);
    {
        SPIKE_CONTROL *control = (SPIKE_CONTROL *)ctx->Endpoint->Block;
        LARGE_INTEGER  frequency;
        ctx->RunStartQpc = KeQueryPerformanceCounter(&frequency).QuadPart;
        control->QpcFrequency = frequency.QuadPart;
        control->RunStartQpc = ctx->RunStartQpc;
        InterlockedExchange(&control->Running, 1);
    }
    InterlockedExchange(&ctx->Endpoint->Running, 1);
    SpikeLog("ep %lu: stream run", ctx->Endpoint->Number);
    // Round two: no timer and no packet-complete call at all.
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_PAUSE SpikeEvtStreamPause;
static NTSTATUS
SpikeEvtStreamPause(_In_ ACXSTREAM Stream)
{
    PSTREAM_CONTEXT ctx = StreamContext(Stream);
    WdfTimerStop(ctx->Timer, TRUE);
    InterlockedExchange(&((SPIKE_CONTROL *)ctx->Endpoint->Block)->Running, 0);
    InterlockedExchange(&ctx->Endpoint->Running, 0);
    SpikeLog("ep %lu: stream pause after %ld packets", ctx->Endpoint->Number, ctx->CurrentPacket);
    return STATUS_SUCCESS;
}

static EVT_WDF_OBJECT_CONTEXT_CLEANUP SpikeEvtStreamCleanup;
static VOID
SpikeEvtStreamCleanup(_In_ WDFOBJECT Object)
{
    PSTREAM_CONTEXT ctx = StreamContext(Object);
    if (ctx->Endpoint != NULL) {
        SpikeLog("ep %lu: stream object clean-up", ctx->Endpoint->Number);
        EndpointRelease(ctx->Endpoint, "stream");
        ctx->Endpoint = NULL;
    }
}

static EVT_ACX_CIRCUIT_CREATE_STREAM SpikeEvtCreateStream;
static NTSTATUS
SpikeEvtCreateStream(
    _In_ WDFDEVICE Device, _In_ ACXCIRCUIT Circuit, _In_ ACXPIN Pin, _In_ PACXSTREAM_INIT StreamInit,
    _In_ ACXDATAFORMAT StreamFormat, _In_ const GUID *SignalProcessingMode, _In_ ACXOBJECTBAG VarArguments)
{
    PVAD_ENDPOINT           ep = ChildContext(Device)->Endpoint;
    ACX_STREAM_CALLBACKS    streamCallbacks;
    ACX_RT_STREAM_CALLBACKS rtCallbacks;
    WDF_OBJECT_ATTRIBUTES   attributes;
    WDF_TIMER_CONFIG        timerConfig;
    ACXSTREAM               stream;
    PSTREAM_CONTEXT         ctx;
    GUID                    sub = AcxDataFormatGetSubFormat(StreamFormat);
    NTSTATUS                status;

    UNREFERENCED_PARAMETER(Pin);
    UNREFERENCED_PARAMETER(VarArguments);

    SpikeLog("ep %lu: CreateStream rate=%lu ch=%u bits=%lu valid=%lu align=%lu sub=%08lx mode=%08lx",
        ep->Number, AcxDataFormatGetSampleRate(StreamFormat), AcxDataFormatGetChannelsCount(StreamFormat),
        AcxDataFormatGetBitsPerSample(StreamFormat), AcxDataFormatGetValidBitsPerSample(StreamFormat),
        AcxDataFormatGetBlockAlign(StreamFormat), sub.Data1, SignalProcessingMode->Data1);

    ACX_STREAM_CALLBACKS_INIT(&streamCallbacks);
    streamCallbacks.EvtAcxStreamPrepareHardware = SpikeEvtStreamPrepare;
    streamCallbacks.EvtAcxStreamReleaseHardware = SpikeEvtStreamRelease;
    streamCallbacks.EvtAcxStreamRun = SpikeEvtStreamRun;
    streamCallbacks.EvtAcxStreamPause = SpikeEvtStreamPause;
    status = AcxStreamInitAssignAcxStreamCallbacks(StreamInit, &streamCallbacks);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    ACX_RT_STREAM_CALLBACKS_INIT(&rtCallbacks);
    rtCallbacks.EvtAcxStreamGetHwLatency = SpikeEvtGetHwLatency;
    rtCallbacks.EvtAcxStreamAllocateRtPackets = SpikeEvtAllocateRtPackets;
    rtCallbacks.EvtAcxStreamFreeRtPackets = SpikeEvtFreeRtPackets;
    rtCallbacks.EvtAcxStreamGetCurrentPacket = SpikeEvtGetCurrentPacket;
    rtCallbacks.EvtAcxStreamGetPresentationPosition = SpikeEvtGetPresentationPosition;
    if (ep->Kind == VAD_KIND_RENDER) {
        rtCallbacks.EvtAcxStreamSetRenderPacket = SpikeEvtSetRenderPacket;
    } else {
        rtCallbacks.EvtAcxStreamGetCapturePacket = SpikeEvtGetCapturePacket;
    }
    status = AcxStreamInitAssignAcxRtStreamCallbacks(StreamInit, &rtCallbacks);
    if (!NT_SUCCESS(status)) {
        return status;
    }
    AcxStreamInitSetAcxRtStreamSupportsNotifications(StreamInit);

    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attributes, STREAM_CONTEXT);
    attributes.EvtCleanupCallback = SpikeEvtStreamCleanup;
    status = AcxRtStreamCreate(Device, Circuit, &attributes, &StreamInit, &stream);
    if (!NT_SUCCESS(status)) {
        SpikeLog("ep %lu: AcxRtStreamCreate failed %08lx", ep->Number, status);
        return status;
    }
    ctx = StreamContext(stream);
    ctx->Stream = stream;
    InterlockedIncrement(&ep->Refs);
    ctx->Endpoint = ep;
    InterlockedIncrement64(&ep->StreamsOpened);

    WDF_TIMER_CONFIG_INIT_PERIODIC(&timerConfig, SpikeEvtStreamTimer, 10);
    timerConfig.AutomaticSerialization = FALSE;
    timerConfig.UseHighResolutionTimer = WdfTrue;
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    attributes.ParentObject = stream;
    status = WdfTimerCreate(&timerConfig, &attributes, &ctx->Timer);
    if (!NT_SUCCESS(status)) {
        SpikeLog("ep %lu: WdfTimerCreate failed %08lx", ep->Number, status);
        return status;
    }
    return STATUS_SUCCESS;
}

// ---------------------------------------------------------------------------
// Circuits and child devices
// ---------------------------------------------------------------------------

// Set to 1 to offer 32-bit float instead of 32-bit integer PCM.
#define SPIKE_FLOAT_FORMAT 0
#if SPIKE_FLOAT_FORMAT
#define SPIKE_SUBFORMAT KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
#else
#define SPIKE_SUBFORMAT KSDATAFORMAT_SUBTYPE_PCM
#endif

static NTSTATUS
SpikeAddFormat(_In_ WDFDEVICE Device, _In_ ACXCIRCUIT Circuit, _In_ ACXPIN Pin)
{
    KSDATAFORMAT_WAVEFORMATEXTENSIBLE format;
    ACX_DATAFORMAT_CONFIG             config;
    WDF_OBJECT_ATTRIBUTES             attributes;
    ACXDATAFORMAT                     dataFormat;
    ACXDATAFORMATLIST                 list;
    NTSTATUS                          status;

    RtlZeroMemory(&format, sizeof(format));
    format.DataFormat.FormatSize = sizeof(format);
    format.DataFormat.SampleSize = VAD_FRAME_BYTES;
    format.DataFormat.MajorFormat = KSDATAFORMAT_TYPE_AUDIO;
    format.DataFormat.SubFormat = SPIKE_SUBFORMAT;
    format.DataFormat.Specifier = KSDATAFORMAT_SPECIFIER_WAVEFORMATEX;
    format.WaveFormatExt.Format.wFormatTag = WAVE_FORMAT_EXTENSIBLE;
    format.WaveFormatExt.Format.nChannels = VAD_CHANNELS;
    format.WaveFormatExt.Format.nSamplesPerSec = VAD_SAMPLE_RATE;
    format.WaveFormatExt.Format.nAvgBytesPerSec = VAD_SAMPLE_RATE * VAD_FRAME_BYTES;
    format.WaveFormatExt.Format.nBlockAlign = VAD_FRAME_BYTES;
    format.WaveFormatExt.Format.wBitsPerSample = 32;
    format.WaveFormatExt.Format.cbSize = sizeof(WAVEFORMATEXTENSIBLE) - sizeof(WAVEFORMATEX);
    format.WaveFormatExt.Samples.wValidBitsPerSample = 32;
    format.WaveFormatExt.dwChannelMask = KSAUDIO_SPEAKER_STEREO;
    format.WaveFormatExt.SubFormat = SPIKE_SUBFORMAT;

    ACX_DATAFORMAT_CONFIG_INIT_KS(&config, &format);
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    attributes.ParentObject = Circuit;
    status = AcxDataFormatCreate(Device, &attributes, &config, &dataFormat);
    if (!NT_SUCCESS(status)) {
        SpikeLog("AcxDataFormatCreate failed %08lx", status);
        return status;
    }
    list = AcxPinGetRawDataFormatList(Pin);
    if (list == NULL) {
        SpikeLog("the pin has no raw format list");
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    status = AcxDataFormatListAddDataFormat(list, dataFormat);
    if (!NT_SUCCESS(status)) {
        SpikeLog("AcxDataFormatListAddDataFormat failed %08lx", status);
        return status;
    }
    status = AcxDataFormatListAssignDefaultDataFormat(list, dataFormat);
    if (!NT_SUCCESS(status)) {
        SpikeLog("AcxDataFormatListAssignDefaultDataFormat failed %08lx", status);
        return status;
    }

    // The same single format for the default signal-processing mode.
    {
        ACX_DATAFORMAT_LIST_CONFIG listConfig;
        ACXDATAFORMATLIST          defaultList;

        ACX_DATAFORMAT_LIST_CONFIG_INIT(&listConfig);
        WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
        attributes.ParentObject = Circuit;
        status = AcxDataFormatListCreate(Device, &attributes, &listConfig, &defaultList);
        if (NT_SUCCESS(status)) status = AcxDataFormatListAddDataFormat(defaultList, dataFormat);
        if (NT_SUCCESS(status)) status = AcxDataFormatListAssignDefaultDataFormat(defaultList, dataFormat);
        if (NT_SUCCESS(status)) status = AcxPinAssignModeDataFormatList(Pin, &AUDIO_SIGNALPROCESSINGMODE_DEFAULT, defaultList);
        SpikeLog("default-mode format list %08lx", status);
    }
    return status;
}

// Tells the Windows audio engine which packet sizes the endpoint takes, as a
// property of the circuit's audio device interface: 10 ms and nothing else.
static VOID
SpikeSetPacketConstraints(_In_ ACXCIRCUIT Circuit, _In_ ULONG Number, _In_z_ PCWSTR FriendlyName)
{
    struct {
        KSAUDIO_PACKETSIZE_CONSTRAINTS2              Transport;   // holds the first mode
        KSAUDIO_PACKETSIZE_PROCESSINGMODE_CONSTRAINT Default;
    } constraints;
    UNICODE_STRING acxLink = { 0 };
    UNICODE_STRING audioLink = { 0 };
    WDFSTRING      link = AcxCircuitGetSymbolicLinkName(Circuit);
    NTSTATUS       status;

    if (link == NULL) {
        SpikeLog("ep %lu: the circuit has no symbolic link yet", Number);
        return;
    }
    WdfStringGetUnicodeString(link, &acxLink);
    SpikeLog("ep %lu: circuit link %wZ", Number, &acxLink);
    status = IoGetDeviceInterfaceAlias(&acxLink, &KSCATEGORY_AUDIO, &audioLink);
    if (!NT_SUCCESS(status)) {
        SpikeLog("ep %lu: IoGetDeviceInterfaceAlias %08lx", Number, status);
        return;
    }
    RtlZeroMemory(&constraints, sizeof(constraints));
    constraints.Transport.MinPacketPeriodInHns = 100000;              // 10 ms
    constraints.Transport.PacketSizeFileAlignment = FILE_BYTE_ALIGNMENT;
    constraints.Transport.MaxPacketSizeInBytes = VAD_PACKET_BYTES;
    constraints.Transport.NumProcessingModeConstraints = 2;
    constraints.Transport.ProcessingModeConstraints[0].ProcessingMode = AUDIO_SIGNALPROCESSINGMODE_RAW;
    constraints.Transport.ProcessingModeConstraints[0].SamplesPerProcessingPacket = 0;
    constraints.Transport.ProcessingModeConstraints[0].ProcessingPacketDurationInHns = 100000;
    constraints.Default.ProcessingMode = AUDIO_SIGNALPROCESSINGMODE_DEFAULT;
    constraints.Default.SamplesPerProcessingPacket = 0;
    constraints.Default.ProcessingPacketDurationInHns = 100000;
    status = IoSetDeviceInterfacePropertyData(&audioLink, &DEVPKEY_KsAudio_PacketSize_Constraints2, LOCALE_NEUTRAL,
        PLUGPLAY_PROPERTY_PERSISTENT, DEVPROP_TYPE_BINARY, sizeof(constraints), &constraints);
    SpikeLog("ep %lu: packet-size constraints set %08lx on %wZ", Number, status, &audioLink);
    {
        size_t bytes = 0;
        (VOID)RtlStringCbLengthW(FriendlyName, (VAD_NAME_UNITS + 1) * sizeof(WCHAR), &bytes);
        status = IoSetDeviceInterfacePropertyData(&audioLink, &DEVPKEY_DeviceInterface_FriendlyName, LOCALE_NEUTRAL,
            PLUGPLAY_PROPERTY_PERSISTENT, DEVPROP_TYPE_STRING, (ULONG)(bytes + sizeof(WCHAR)), (PVOID)FriendlyName);
        SpikeLog("ep %lu: interface friendly name set %08lx", Number, status);
    }
    RtlFreeUnicodeString(&audioLink);
}

// Answers the bridge pin's name with the endpoint's own name, which is what
// Windows shows as the endpoint's name. Every other request goes on to ACX.
static EVT_ACX_OBJECT_PREPROCESS_REQUEST SpikeEvtPinNamePreprocess;
static VOID
SpikeEvtPinNamePreprocess(_In_ ACXOBJECT Object, _In_ ACXCONTEXT DriverContext, _In_ WDFREQUEST Request)
{
    ACXCIRCUIT             circuit = (ACXCIRCUIT)Object;
    PVAD_ENDPOINT          ep = ChildContext(AcxCircuitGetWdfDevice(circuit))->Endpoint;
    ULONG                  bridgePin = (ep->Kind == VAD_KIND_RENDER) ? 1u : 0u;
    ACX_REQUEST_PARAMETERS params;
    size_t                 bytes = 0;
    ULONG                  need;

    UNREFERENCED_PARAMETER(DriverContext);
    ACX_REQUEST_PARAMETERS_INIT(&params);
    AcxRequestGetParameters(Request, &params);
    if (params.Parameters.Property.Verb != AcxPropertyVerbGet || params.Parameters.Property.ItemId != bridgePin) {
        (VOID)AcxCircuitDispatchAcxRequest(circuit, Request);
        return;
    }
    static const WCHAR product[] = L"CachyQ";
    bytes = sizeof(product) - sizeof(WCHAR);
    need = (ULONG)sizeof(product);
    if (params.Parameters.Property.ValueCb == 0) {
        WdfRequestCompleteWithInformation(Request, STATUS_BUFFER_OVERFLOW, need);
    } else if (params.Parameters.Property.ValueCb < need) {
        WdfRequestComplete(Request, STATUS_BUFFER_TOO_SMALL);
    } else {
        RtlCopyMemory(params.Parameters.Property.Value, product, need);
        WdfRequestCompleteWithInformation(Request, STATUS_SUCCESS, need);
    }
}

static NTSTATUS
SpikeCreateCircuit(_In_ WDFDEVICE Child)
{
    PCHILD_CONTEXT        child = ChildContext(Child);
    PVAD_ENDPOINT         ep = child->Endpoint;
    BOOLEAN               render = (ep->Kind == VAD_KIND_RENDER);
    PACXCIRCUIT_INIT      init;
    WDF_OBJECT_ATTRIBUTES attributes;
    ACX_PIN_CONFIG        pinConfig;
    ACXCIRCUIT            circuit;
    ACXPIN                pins[2];
    ACXPIN                hostPin;
    UNICODE_STRING        name;
    NTSTATUS              status;

    init = AcxCircuitInitAllocate(Child);
    if (init == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    RtlInitUnicodeString(&name, render ? L"Render" : L"Capture");
    status = AcxCircuitInitAssignName(init, &name);
    if (NT_SUCCESS(status)) {
        AcxCircuitInitSetCircuitType(init, render ? AcxCircuitTypeRender : AcxCircuitTypeCapture);
        status = AcxCircuitInitAssignAcxCreateStreamCallback(init, SpikeEvtCreateStream);
    }
    if (NT_SUCCESS(status)) {
        status = AcxCircuitInitAssignAcxRequestPreprocessCallback(init, SpikeEvtPinNamePreprocess, NULL,
            AcxRequestTypeProperty, &KSPROPSETID_Pin, KSPROPERTY_PIN_NAME);
    }
    if (!NT_SUCCESS(status)) {
        AcxCircuitInitFree(init);
        SpikeLog("ep %lu: circuit init failed %08lx", ep->Number, status);
        return status;
    }
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    status = AcxCircuitCreate(Child, &attributes, &init, &circuit);
    if (!NT_SUCCESS(status)) {
        if (init != NULL) {
            AcxCircuitInitFree(init);
        }
        SpikeLog("ep %lu: AcxCircuitCreate failed %08lx", ep->Number, status);
        return status;
    }

    // Pin 0 is where audio enters the circuit, pin 1 where it leaves. On a
    // render endpoint the programs' side is pin 0 and the "speaker" is pin 1;
    // on a capture endpoint the "microphone" is pin 0 and the programs read
    // from pin 1.
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    attributes.ParentObject = circuit;
    ACX_PIN_CONFIG_INIT(&pinConfig);
    pinConfig.Type = AcxPinTypeSink;
    pinConfig.Communication = render ? AcxPinCommunicationSink : AcxPinCommunicationNone;
    pinConfig.Category = render ? &KSCATEGORY_AUDIO : &KSNODETYPE_MICROPHONE;
    status = AcxPinCreate(circuit, &attributes, &pinConfig, &pins[0]);
    if (!NT_SUCCESS(status)) {
        SpikeLog("ep %lu: AcxPinCreate 0 failed %08lx", ep->Number, status);
        return status;
    }
    ACX_PIN_CONFIG_INIT(&pinConfig);
    pinConfig.Type = AcxPinTypeSource;
    pinConfig.Communication = render ? AcxPinCommunicationNone : AcxPinCommunicationSink;
    pinConfig.Category = render ? &KSNODETYPE_LINE_CONNECTOR : &KSCATEGORY_AUDIO;
    if (render) {
        // Naming experiment: the key's last character picks the bridge pin's category.
        size_t n = 0;
        (VOID)RtlStringCchLengthW(ep->Key, VAD_NAME_UNITS + 1, &n);
        switch (n ? ep->Key[n - 1] : 0) {
        case L'h': pinConfig.Category = &KSNODETYPE_HEADPHONES; break;
        case L'l': pinConfig.Category = &KSNODETYPE_LINE_CONNECTOR; break;
        case L'd': pinConfig.Category = &KSNODETYPE_DESKTOP_SPEAKER; break;
        case L'o': pinConfig.Category = &KSNODETYPE_OUTPUT_UNDEFINED; break;
        case L's': pinConfig.Category = &KSNODETYPE_SPDIF_INTERFACE; break;
        default: break;
        }
    }
    status = AcxPinCreate(circuit, &attributes, &pinConfig, &pins[1]);
    if (!NT_SUCCESS(status)) {
        SpikeLog("ep %lu: AcxPinCreate 1 failed %08lx", ep->Number, status);
        return status;
    }
    hostPin = render ? pins[0] : pins[1];
    status = SpikeAddFormat(Child, circuit, hostPin);
    if (!NT_SUCCESS(status)) {
        return status;
    }
    status = AcxCircuitAddPins(circuit, pins, 2);
    if (!NT_SUCCESS(status)) {
        SpikeLog("ep %lu: AcxCircuitAddPins failed %08lx", ep->Number, status);
        return status;
    }
    status = AcxDeviceAddCircuit(Child, circuit);
    if (!NT_SUCCESS(status)) {
        SpikeLog("ep %lu: AcxDeviceAddCircuit failed %08lx", ep->Number, status);
        return status;
    }
    child->Circuit = circuit;
    SpikeLog("ep %lu: circuit added", ep->Number);
    SpikeSetPacketConstraints(circuit, ep->Number, ep->Name);
    return STATUS_SUCCESS;
}

static EVT_WDF_DEVICE_PREPARE_HARDWARE SpikeEvtChildPrepareHardware;
static NTSTATUS
SpikeEvtChildPrepareHardware(_In_ WDFDEVICE Device, _In_ WDFCMRESLIST Raw, _In_ WDFCMRESLIST Translated)
{
    UNREFERENCED_PARAMETER(Raw);
    UNREFERENCED_PARAMETER(Translated);
    SpikeLog("ep %lu: child prepare hardware", ChildContext(Device)->Endpoint->Number);
    {
        static const WCHAR      product[] = L"CachyQ Virtual Audio Mixer";
        WDF_DEVICE_PROPERTY_DATA data;
        NTSTATUS                 s;
        WDF_DEVICE_PROPERTY_DATA_INIT(&data, &DEVPKEY_Device_FriendlyName);
        {
            // Naming experiment: a bracket text that differs per endpoint.
            WCHAR  unique[96];
            size_t bytes = 0;
            (VOID)RtlStringCbPrintfW(unique, sizeof(unique), L"%ws", ChildContext(Device)->Endpoint->Name);
            (VOID)RtlStringCbLengthW(unique, sizeof(unique), &bytes);
            s = WdfDeviceAssignProperty(Device, &data, DEVPROP_TYPE_STRING, (ULONG)(bytes + sizeof(WCHAR)), unique);
            UNREFERENCED_PARAMETER(product);
        }
        SpikeLog("child friendly name %08lx", s);
    }
    return SpikeCreateCircuit(Device);
}

static EVT_WDF_DEVICE_RELEASE_HARDWARE SpikeEvtChildReleaseHardware;
static NTSTATUS
SpikeEvtChildReleaseHardware(_In_ WDFDEVICE Device, _In_ WDFCMRESLIST Translated)
{
    PCHILD_CONTEXT child = ChildContext(Device);
    UNREFERENCED_PARAMETER(Translated);
    SpikeLog("ep %lu: child release hardware", child->Endpoint->Number);
    if (child->Circuit != NULL) {
        NTSTATUS status = AcxDeviceRemoveCircuit(Device, child->Circuit);
        SpikeLog("ep %lu: AcxDeviceRemoveCircuit %08lx", child->Endpoint->Number, status);
        child->Circuit = NULL;
    }
    return STATUS_SUCCESS;
}

static EVT_WDF_OBJECT_CONTEXT_CLEANUP SpikeEvtChildCleanup;
static VOID
SpikeEvtChildCleanup(_In_ WDFOBJECT Object)
{
    PCHILD_CONTEXT child = ChildContext(Object);
    if (child->Endpoint != NULL) {
        InterlockedExchange(&child->Endpoint->Removed, 1);
        SpikeLog("ep %lu: child device clean-up, removal complete", child->Endpoint->Number);
        EndpointRelease(child->Endpoint, "child device");
        child->Endpoint = NULL;
    }
}

static NTSTATUS
SpikeCreateChild(_In_ WDFDEVICE Root, _In_ PVAD_ENDPOINT Ep)
{
    DECLARE_CONST_UNICODE_STRING(hardwareId, L"cachyqvad\\Endpoint");
    DECLARE_CONST_UNICODE_STRING(location, L"CachyQ Virtual Audio Mixer");
    PWDFDEVICE_INIT              init;
    ACX_DEVICEINIT_CONFIG        acxInit;
    ACX_DEVICE_CONFIG            acxConfig;
    WDF_PNPPOWER_EVENT_CALLBACKS pnp;
    WDF_OBJECT_ATTRIBUTES        attributes;
    WDF_DEVICE_PNP_CAPABILITIES  caps;
    WDFDEVICE                    child;
    UNICODE_STRING               instance;
    UNICODE_STRING               description;
    WCHAR                        instanceBuffer[VAD_NAME_UNITS + 1];
    ULONG                        i;
    NTSTATUS                     status;

    init = WdfPdoInitAllocate(Root);
    if (init == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    // The instance id is the key, with what an instance id may not hold
    // replaced.
    for (i = 0; Ep->Key[i] != 0; i++) {
        WCHAR c = Ep->Key[i];
        instanceBuffer[i] = (c <= 0x20 || c > 0x7F || c == L',' || c == L'\\') ? L'_' : c;
    }
    instanceBuffer[i] = 0;
    RtlInitUnicodeString(&instance, instanceBuffer);
    RtlInitUnicodeString(&description, Ep->Name);

    status = WdfPdoInitAssignRawDevice(init, &GUID_DEVCLASS_MEDIA);
    if (NT_SUCCESS(status)) status = WdfPdoInitAssignDeviceID(init, &hardwareId);
    if (NT_SUCCESS(status)) status = WdfPdoInitAddHardwareID(init, &hardwareId);
    if (NT_SUCCESS(status)) status = WdfPdoInitAssignInstanceID(init, &instance);
    if (NT_SUCCESS(status)) status = WdfPdoInitAddDeviceText(init, &description, &location, 0x409);
    if (NT_SUCCESS(status)) {
        WdfPdoInitSetDefaultLocale(init, 0x409);
        ACX_DEVICEINIT_CONFIG_INIT(&acxInit);
        acxInit.Flags |= AcxDeviceInitConfigRawDevice;
        status = AcxDeviceInitInitialize(init, &acxInit);
    }
    if (!NT_SUCCESS(status)) {
        WdfDeviceInitFree(init);
        SpikeLog("ep %lu: child init failed %08lx", Ep->Number, status);
        return status;
    }

    WDF_PNPPOWER_EVENT_CALLBACKS_INIT(&pnp);
    pnp.EvtDevicePrepareHardware = SpikeEvtChildPrepareHardware;
    pnp.EvtDeviceReleaseHardware = SpikeEvtChildReleaseHardware;
    WdfDeviceInitSetPnpPowerEventCallbacks(init, &pnp);

    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attributes, CHILD_CONTEXT);
    attributes.EvtCleanupCallback = SpikeEvtChildCleanup;
    status = WdfDeviceCreate(&init, &attributes, &child);
    if (!NT_SUCCESS(status)) {
        WdfDeviceInitFree(init);
        SpikeLog("ep %lu: child WdfDeviceCreate failed %08lx", Ep->Number, status);
        return status;
    }
    InterlockedIncrement(&Ep->Refs);
    ChildContext(child)->Endpoint = Ep;

    WDF_DEVICE_PNP_CAPABILITIES_INIT(&caps);
    caps.Removable = WdfTrue;
    caps.SurpriseRemovalOK = WdfTrue;
    caps.UniqueID = WdfFalse;
    WdfDeviceSetPnpCapabilities(child, &caps);

    ACX_DEVICE_CONFIG_INIT(&acxConfig);
    status = AcxDeviceInitialize(child, &acxConfig);
    if (!NT_SUCCESS(status)) {
        SpikeLog("ep %lu: child AcxDeviceInitialize failed %08lx", Ep->Number, status);
        WdfObjectDelete(child);
        return status;
    }
    status = AcxDeviceAddCircuitDevice(Root, child);
    if (!NT_SUCCESS(status)) {
        SpikeLog("ep %lu: AcxDeviceAddCircuitDevice failed %08lx", Ep->Number, status);
        WdfObjectDelete(child);
        return status;
    }
    Ep->Child = child;
    SpikeLog("ep %lu: child device added (kind %lu)", Ep->Number, Ep->Kind);
    return STATUS_SUCCESS;
}

// ---------------------------------------------------------------------------
// The control interface
// ---------------------------------------------------------------------------

static VOID
SpikeUnmap(_In_ PVAD_ENDPOINT Ep, _In_z_ PCSTR Why)
{
    if (Ep->UserAddress == NULL) {
        return;
    }
    if (PsGetCurrentProcess() == Ep->UserProcess) {
        MmUnmapLockedPages(Ep->UserAddress, Ep->BlockMdl);
        SpikeLog("ep %lu: unmapped in the owner's context (%s)", Ep->Number, Why);
    } else {
        KAPC_STATE apc;
        KeStackAttachProcess((PRKPROCESS)Ep->UserProcess, &apc);
        MmUnmapLockedPages(Ep->UserAddress, Ep->BlockMdl);
        KeUnstackDetachProcess(&apc);
        SpikeLog("ep %lu: unmapped by attaching to the owner (%s)", Ep->Number, Why);
    }
    ObDereferenceObject(Ep->UserProcess);
    Ep->UserAddress = NULL;
    Ep->UserProcess = NULL;
}

static VOID
SpikeStartRemoval(_In_ WDFDEVICE Root, _In_ PVAD_ENDPOINT Ep, _In_z_ PCSTR Why)
{
    SpikeUnmap(Ep, Why);
    if (InterlockedExchange(&Ep->RemoveStarted, 1) == 0 && Ep->Child != NULL) {
        NTSTATUS status = AcxDeviceRemoveCircuitDevice(Root, Ep->Child);
        SpikeLog("ep %lu: AcxDeviceRemoveCircuitDevice %08lx (%s)", Ep->Number, status, Why);
        Ep->Child = NULL;
    }
}

static NTSTATUS
SpikeCopyName(_Out_writes_(VAD_NAME_UNITS + 1) PWCHAR To, _In_ const SPIKE_NAME *From)
{
    ULONG i;
    if (From->Len == 0 || From->Len > VAD_NAME_UNITS) {
        return STATUS_INVALID_PARAMETER;
    }
    for (i = 0; i < From->Len; i++) {
        WCHAR c = From->Units[i];
        if (c < 0x20 || (c >= 0x7F && c <= 0x9F)) {
            return STATUS_INVALID_PARAMETER;
        }
        To[i] = c;
    }
    To[i] = 0;
    return STATUS_SUCCESS;
}

static NTSTATUS
SpikeCreateEndpoint(_In_ WDFDEVICE Root, _In_ const SPIKE_CREATE_IN *In, _Out_ ULONG *Number)
{
    PROOT_CONTEXT root = RootContext(Root);
    PVAD_ENDPOINT ep;
    ULONG         slot;
    NTSTATUS      status;

    if (In->Kind != VAD_KIND_RENDER && In->Kind != VAD_KIND_CAPTURE) {
        return STATUS_INVALID_PARAMETER;
    }
    for (slot = 0; slot < VAD_MAX_ENDPOINTS; slot++) {
        if (root->Endpoints[slot] == NULL) {
            break;
        }
    }
    if (slot == VAD_MAX_ENDPOINTS) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    ep = (PVAD_ENDPOINT)ExAllocatePool2(POOL_FLAG_NON_PAGED, sizeof(*ep), VAD_TAG);
    if (ep == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    ep->Refs = 1;
    ep->Number = slot + 1;
    ep->Kind = In->Kind;
    status = SpikeCopyName(ep->Key, &In->Key);
    if (NT_SUCCESS(status)) {
        status = SpikeCopyName(ep->Name, &In->Name);
    }
    if (NT_SUCCESS(status)) {
        ep->Block = ExAllocatePool2(POOL_FLAG_NON_PAGED, VAD_BLOCK_BYTES, VAD_TAG);
        if (ep->Block == NULL) {
            status = STATUS_INSUFFICIENT_RESOURCES;
        } else if (((ULONG_PTR)ep->Block & (PAGE_SIZE - 1)) != 0) {
            SpikeLog("the pool gave a block that is not page-aligned");
            status = STATUS_INSUFFICIENT_RESOURCES;
        }
    }
    if (NT_SUCCESS(status)) {
        ep->BlockMdl = IoAllocateMdl(ep->Block, VAD_BLOCK_BYTES, FALSE, FALSE, NULL);
        if (ep->BlockMdl == NULL) {
            status = STATUS_INSUFFICIENT_RESOURCES;
        } else {
            MmBuildMdlForNonPagedPool(ep->BlockMdl);
        }
    }
    if (NT_SUCCESS(status)) {
        status = SpikeCreateChild(Root, ep);
    }
    if (!NT_SUCCESS(status)) {
        EndpointRelease(ep, "failed create");
        return status;
    }
    root->Endpoints[slot] = ep;
    *Number = ep->Number;
    return STATUS_SUCCESS;
}

static PVAD_ENDPOINT
SpikeFind(_In_ PROOT_CONTEXT Root, _In_ ULONG Number)
{
    if (Number == 0 || Number > VAD_MAX_ENDPOINTS) {
        return NULL;
    }
    return Root->Endpoints[Number - 1];
}

static EVT_WDF_IO_QUEUE_IO_DEVICE_CONTROL SpikeEvtIoDeviceControl;
static VOID
SpikeEvtIoDeviceControl(_In_ WDFQUEUE Queue, _In_ WDFREQUEST Request, _In_ size_t OutLen, _In_ size_t InLen, _In_ ULONG Code)
{
    WDFDEVICE     device = ControlContext(WdfIoQueueGetDevice(Queue))->Root;
    PROOT_CONTEXT root = RootContext(device);
    PFILE_CONTEXT file = FileContext(WdfRequestGetFileObject(Request));
    NTSTATUS      status = STATUS_INVALID_DEVICE_REQUEST;
    ULONG_PTR     information = 0;
    PVOID         in = NULL;
    PVOID         out = NULL;
    PVAD_ENDPOINT ep;

    UNREFERENCED_PARAMETER(InLen);
    UNREFERENCED_PARAMETER(OutLen);

    if (file == NULL || (!file->IsControl && Code != IOCTL_SPIKE_LOG)) {
        WdfRequestComplete(Request, STATUS_INVALID_DEVICE_REQUEST);
        return;
    }

    WdfWaitLockAcquire(root->Lock, NULL);
    switch (Code) {
    case IOCTL_SPIKE_CREATE:
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(SPIKE_CREATE_IN), &in, NULL);
        if (NT_SUCCESS(status)) {
            SPIKE_CREATE_IN copy = *(SPIKE_CREATE_IN *)in;
            status = WdfRequestRetrieveOutputBuffer(Request, sizeof(SPIKE_ENDPOINT_IO), &out, NULL);
            if (NT_SUCCESS(status)) {
                status = SpikeCreateEndpoint(device, &copy, &((SPIKE_ENDPOINT_IO *)out)->Endpoint);
                information = NT_SUCCESS(status) ? sizeof(SPIKE_ENDPOINT_IO) : 0;
            }
        }
        break;

    case IOCTL_SPIKE_MAP:
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(SPIKE_ENDPOINT_IO), &in, NULL);
        if (NT_SUCCESS(status)) {
            ep = SpikeFind(root, ((SPIKE_ENDPOINT_IO *)in)->Endpoint);
            status = WdfRequestRetrieveOutputBuffer(Request, sizeof(SPIKE_MAP_OUT), &out, NULL);
            if (NT_SUCCESS(status) && (ep == NULL || ep->UserAddress != NULL || ep->RemoveStarted)) {
                status = STATUS_INVALID_PARAMETER;
            }
            if (NT_SUCCESS(status)) {
                PVOID address = NULL;
                __try {
                    address = MmMapLockedPagesSpecifyCache(ep->BlockMdl, UserMode, MmCached, NULL, FALSE,
                        NormalPagePriority | MdlMappingNoExecute);
                } __except (EXCEPTION_EXECUTE_HANDLER) {
                    address = NULL;
                }
                if (address == NULL) {
                    status = STATUS_INSUFFICIENT_RESOURCES;
                } else {
                    ep->UserAddress = address;
                    ep->UserProcess = PsGetCurrentProcess();
                    ObReferenceObject(ep->UserProcess);
                    ((SPIKE_MAP_OUT *)out)->Address = (ULONGLONG)(ULONG_PTR)address;
                    ((SPIKE_MAP_OUT *)out)->Length = VAD_BLOCK_BYTES;
                    information = sizeof(SPIKE_MAP_OUT);
                    SpikeLog("ep %lu: mapped at %p in process %p", ep->Number, address, ep->UserProcess);
                }
            }
        }
        break;

    case IOCTL_SPIKE_REMOVE:
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(SPIKE_ENDPOINT_IO), &in, NULL);
        if (NT_SUCCESS(status)) {
            ULONG number = ((SPIKE_ENDPOINT_IO *)in)->Endpoint;
            ep = SpikeFind(root, number);
            if (ep == NULL) {
                status = STATUS_INVALID_PARAMETER;
            } else {
                SpikeStartRemoval(device, ep, "request");
                root->Endpoints[number - 1] = NULL;
                EndpointRelease(ep, "table");
            }
        }
        break;

    case IOCTL_SPIKE_STATUS:
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(SPIKE_ENDPOINT_IO), &in, NULL);
        if (NT_SUCCESS(status)) {
            ep = SpikeFind(root, ((SPIKE_ENDPOINT_IO *)in)->Endpoint);
            status = WdfRequestRetrieveOutputBuffer(Request, sizeof(SPIKE_STATUS_OUT), &out, NULL);
            if (NT_SUCCESS(status) && ep == NULL) {
                status = STATUS_INVALID_PARAMETER;
            }
            if (NT_SUCCESS(status)) {
                SPIKE_STATUS_OUT *s = (SPIKE_STATUS_OUT *)out;
                s->Running = (ULONG)ep->Running;
                s->Removed = (ULONG)ep->Removed;
                s->PacketsCompleted = (ULONGLONG)ep->PacketsCompleted;
                s->StreamsOpened = (ULONGLONG)ep->StreamsOpened;
                information = sizeof(*s);
            }
        }
        break;

    case IOCTL_SPIKE_LOG: {
        size_t room = 0;
        status = WdfRequestRetrieveOutputBuffer(Request, 1, &out, &room);
        if (NT_SUCCESS(status)) {
            KIRQL irql;
            ULONG take;
            KeAcquireSpinLock(&g_LogLock, &irql);
            take = (g_LogUsed < room) ? g_LogUsed : (ULONG)room;
            RtlCopyMemory(out, g_Log, take);
            RtlMoveMemory(g_Log, g_Log + take, g_LogUsed - take);
            g_LogUsed -= take;
            KeReleaseSpinLock(&g_LogLock, irql);
            information = take;
        }
        break;
    }

    default:
        break;
    }
    WdfWaitLockRelease(root->Lock);
    WdfRequestCompleteWithInformation(Request, status, information);
}

static EVT_WDF_DEVICE_FILE_CREATE SpikeEvtFileCreate;
static VOID
SpikeEvtFileCreate(_In_ WDFDEVICE Device, _In_ WDFREQUEST Request, _In_ WDFFILEOBJECT FileObject)
{
    PROOT_CONTEXT   root = RootContext(ControlContext(Device)->Root);
    PFILE_CONTEXT   file = FileContext(FileObject);
    PUNICODE_STRING name = WdfFileObjectGetFileName(FileObject);

    DECLARE_CONST_UNICODE_STRING(logName, L"\\log");

    SpikeLog("root create: name='%wZ' process %p", name, PsGetCurrentProcess());
    if (name != NULL && RtlEqualUnicodeString(name, &logName, TRUE)) {
        // A side door for reading the log while the control handle is held.
        file->IsControl = FALSE;
        WdfRequestComplete(Request, STATUS_SUCCESS);
        return;
    }
    if (InterlockedCompareExchange(&root->ControlOpen, 1, 0) != 0) {
        SpikeLog("root create: refused, the control interface is already open");
        WdfRequestComplete(Request, STATUS_SHARING_VIOLATION);
        return;
    }
    file->IsControl = TRUE;
    WdfRequestComplete(Request, STATUS_SUCCESS);
}

static EVT_WDF_FILE_CLEANUP SpikeEvtFileCleanup;
static VOID
SpikeEvtFileCleanup(_In_ WDFFILEOBJECT FileObject)
{
    WDFDEVICE     device = ControlContext(WdfFileObjectGetDevice(FileObject))->Root;
    PROOT_CONTEXT root = RootContext(device);
    PFILE_CONTEXT file = FileContext(FileObject);
    ULONG         i;

    SpikeLog("root clean-up callback: control=%u", (ULONG)file->IsControl);
    if (!file->IsControl) {
        return;
    }
    SpikeLog("root clean-up: process %p, irql %u", PsGetCurrentProcess(), (ULONG)KeGetCurrentIrql());
    WdfWaitLockAcquire(root->Lock, NULL);
    for (i = 0; i < VAD_MAX_ENDPOINTS; i++) {
        PVAD_ENDPOINT ep = root->Endpoints[i];
        if (ep != NULL) {
            SpikeStartRemoval(device, ep, "handle clean-up");
            root->Endpoints[i] = NULL;
            EndpointRelease(ep, "table");
        }
    }
    WdfWaitLockRelease(root->Lock);
    file->IsControl = FALSE;
    InterlockedExchange(&root->ControlOpen, 0);
}

// ---------------------------------------------------------------------------
// The root device and the driver
// ---------------------------------------------------------------------------

static EVT_WDF_FILE_CLOSE SpikeEvtFileClose;
static VOID
SpikeEvtFileClose(_In_ WDFFILEOBJECT FileObject)
{
    SpikeLog("root close callback: control=%u", (ULONG)FileContext(FileObject)->IsControl);
}

static NTSTATUS
SpikeCreateControlDevice(_In_ WDFDRIVER Driver, _In_ WDFDEVICE Root, _Out_ WDFDEVICE *Control)
{
    DECLARE_CONST_UNICODE_STRING(deviceName, L"\\Device\\cachyqvad");
    DECLARE_CONST_UNICODE_STRING(linkName, L"\\DosDevices\\cachyqvad");
    // System and administrators: everything. Everyone else: read and write,
    // which is what opening the handle and sending requests needs.
    DECLARE_CONST_UNICODE_STRING(sddl, L"D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;WD)");
    PWDFDEVICE_INIT       init;
    WDF_FILEOBJECT_CONFIG fileConfig;
    WDF_OBJECT_ATTRIBUTES attributes;
    WDF_IO_QUEUE_CONFIG   queueConfig;
    WDFDEVICE             control;
    WDFQUEUE              queue;
    NTSTATUS              status;

    *Control = NULL;
    init = WdfControlDeviceInitAllocate(Driver, &sddl);
    if (init == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    status = WdfDeviceInitAssignName(init, &deviceName);
    if (!NT_SUCCESS(status)) {
        WdfDeviceInitFree(init);
        return status;
    }
    WDF_FILEOBJECT_CONFIG_INIT(&fileConfig, SpikeEvtFileCreate, SpikeEvtFileClose, SpikeEvtFileCleanup);
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attributes, FILE_CONTEXT);
    WdfDeviceInitSetFileObjectConfig(init, &fileConfig, &attributes);

    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attributes, CONTROL_CONTEXT);
    status = WdfDeviceCreate(&init, &attributes, &control);
    if (!NT_SUCCESS(status)) {
        WdfDeviceInitFree(init);
        return status;
    }
    ControlContext(control)->Root = Root;
    status = WdfDeviceCreateSymbolicLink(control, &linkName);
    if (NT_SUCCESS(status)) {
        WDF_IO_QUEUE_CONFIG_INIT_DEFAULT_QUEUE(&queueConfig, WdfIoQueueDispatchSequential);
        queueConfig.EvtIoDeviceControl = SpikeEvtIoDeviceControl;
        queueConfig.PowerManaged = WdfFalse;
        status = WdfIoQueueCreate(control, &queueConfig, WDF_NO_OBJECT_ATTRIBUTES, &queue);
    }
    if (!NT_SUCCESS(status)) {
        WdfObjectDelete(control);
        return status;
    }
    WdfControlFinishInitializing(control);
    *Control = control;
    return STATUS_SUCCESS;
}

static EVT_WDF_OBJECT_CONTEXT_CLEANUP SpikeEvtRootCleanup;
static VOID
SpikeEvtRootCleanup(_In_ WDFOBJECT Object)
{
    PROOT_CONTEXT root = RootContext(Object);
    SpikeLog("root: device clean-up");
    if (root->Control != NULL) {
        WdfObjectDelete(root->Control);
        root->Control = NULL;
    }
}

static EVT_WDF_DRIVER_DEVICE_ADD SpikeEvtDeviceAdd;
static NTSTATUS
SpikeEvtDeviceAdd(_In_ WDFDRIVER Driver, _Inout_ PWDFDEVICE_INIT DeviceInit)
{
    ACX_DEVICEINIT_CONFIG acxInit;
    ACX_DEVICE_CONFIG     acxConfig;
    WDF_OBJECT_ATTRIBUTES attributes;
    WDFDEVICE             device;
    PROOT_CONTEXT         root;
    NTSTATUS              status;

    ACX_DEVICEINIT_CONFIG_INIT(&acxInit);
    status = AcxDeviceInitInitialize(DeviceInit, &acxInit);
    SpikeLog("root: AcxDeviceInitInitialize %08lx", status);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attributes, ROOT_CONTEXT);
    attributes.EvtCleanupCallback = SpikeEvtRootCleanup;
    status = WdfDeviceCreate(&DeviceInit, &attributes, &device);
    SpikeLog("root: WdfDeviceCreate %08lx", status);
    if (!NT_SUCCESS(status)) {
        return status;
    }
    root = RootContext(device);
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    attributes.ParentObject = device;
    status = WdfWaitLockCreate(&attributes, &root->Lock);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    ACX_DEVICE_CONFIG_INIT(&acxConfig);
    status = AcxDeviceInitialize(device, &acxConfig);
    SpikeLog("root: AcxDeviceInitialize %08lx", status);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    status = SpikeCreateControlDevice(Driver, device, &root->Control);
    SpikeLog("root: control device %08lx", status);
    return status;
}

DRIVER_INITIALIZE DriverEntry;
NTSTATUS
DriverEntry(_In_ PDRIVER_OBJECT DriverObject, _In_ PUNICODE_STRING RegistryPath)
{
    WDF_DRIVER_CONFIG config;
    ACX_DRIVER_CONFIG acxConfig;
    WDFDRIVER         driver;
    NTSTATUS          status;

    KeInitializeSpinLock(&g_LogLock);
    WDF_DRIVER_CONFIG_INIT(&config, SpikeEvtDeviceAdd);
    status = WdfDriverCreate(DriverObject, RegistryPath, WDF_NO_OBJECT_ATTRIBUTES, &config, &driver);
    if (!NT_SUCCESS(status)) {
        return status;
    }
    ACX_DRIVER_CONFIG_INIT(&acxConfig);
    status = AcxDriverInitialize(driver, &acxConfig);
    SpikeLog("driver: AcxDriverInitialize %08lx", status);
    return status;
}
