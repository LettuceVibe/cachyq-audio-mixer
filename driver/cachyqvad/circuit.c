// An endpoint's ACX circuit and the streams the Windows audio engine opens.
//
// A stream is one cyclic buffer, which is the endpoint's own block, and its
// position is the performance counter since it started. So the driver does
// nothing while a stream runs: no interrupt, no timer, no copy.

#include "vad.h"

// ---------------------------------------------------------------------------
// Streams
// ---------------------------------------------------------------------------

static ULONGLONG
VadStreamFrames(_In_ PSTREAM_CONTEXT Stream, _Out_opt_ LONGLONG *Now)
{
    LARGE_INTEGER frequency;
    LONGLONG      now = KeQueryPerformanceCounter(&frequency).QuadPart;

    if (Now != NULL) {
        *Now = now;
    }
    // A stream that is not running stands where it stopped, at 0 before its
    // first run: Windows may ask before it starts a stream.
    if (Stream->Running == 0) {
        return Stream->PausedFrames;
    }
    return VadStreamPosition(now - Stream->RunQpc, frequency.QuadPart);
}

static EVT_ACX_STREAM_ALLOCATE_RTPACKETS VadEvtAllocateRtPackets;
static NTSTATUS
VadEvtAllocateRtPackets(_In_ ACXSTREAM Stream, _In_ ULONG PacketCount, _In_ ULONG PacketSize, _Out_ PACX_RTPACKET *Packets)
{
    PSTREAM_CONTEXT stream = VadStreamContext(Stream);
    // The stream is a child of the endpoint's device, which is therefore
    // still there, and its context names the endpoint until its clean-up.
    PVAD_ENDPOINT   endpoint = VadChildContext(AcxCircuitGetWdfDevice(AcxStreamGetCircuit(Stream)))->Endpoint;
    PACX_RTPACKET   packet;
    PMDL            mdl;

    *Packets = NULL;
    // The one shape the contract knows: a single cyclic buffer that is
    // exactly the endpoint's block. That is what the Windows audio engine
    // asks every shared-mode stream for.
    if (endpoint == NULL || stream->PacketOwner != NULL || PacketCount != 1 || PacketSize != VAD_BUFFER_BYTES) {
        VadTrace("a stream asked for %lu packets of %lu bytes: refused\n", PacketCount, PacketSize);
        InterlockedIncrement(&g_Vad.RefusedStreams);
        g_Vad.LastRefusedCount = PacketCount;
        g_Vad.LastRefusedBytes = PacketSize;
        return STATUS_NOT_SUPPORTED;
    }
    packet = (PACX_RTPACKET)ExAllocatePool2(POOL_FLAG_NON_PAGED, sizeof(ACX_RTPACKET), VAD_TAG);
    if (packet == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    // The block's pages are already locked; this describes the buffer's part
    // of them, by the address the block's own descriptor was built from.
    mdl = IoAllocateMdl((PUCHAR)endpoint->View + VAD_BLOCK_BUFFER_OFFSET, VAD_BUFFER_BYTES, FALSE, FALSE, NULL);
    if (mdl == NULL) {
        ExFreePoolWithTag(packet, VAD_TAG);
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    IoBuildPartialMdl(endpoint->Mdl, mdl, (PUCHAR)endpoint->View + VAD_BLOCK_BUFFER_OFFSET, VAD_BUFFER_BYTES);
    RtlZeroMemory(endpoint->Buffer, VAD_BUFFER_BYTES);

    ACX_RTPACKET_INIT(packet);
    WDF_MEMORY_DESCRIPTOR_INIT_MDL(&packet->RtPacketBuffer, mdl, VAD_BUFFER_BYTES);
    packet->RtPacketOffset = 0;
    packet->RtPacketSize = PacketSize;

    stream->PacketMdl = mdl;
    VadEndpointReference(endpoint);
    stream->PacketOwner = endpoint;
    *Packets = packet;
    return STATUS_SUCCESS;
}

// ACX calls this after the stream object's own clean-up callback, and long
// after the endpoint may have been removed. Only what was kept for the
// packets is used here.
static EVT_ACX_STREAM_FREE_RTPACKETS VadEvtFreeRtPackets;
static VOID
VadEvtFreeRtPackets(_In_ ACXSTREAM Stream, _In_ PACX_RTPACKET Packets, _In_ ULONG PacketCount)
{
    PSTREAM_CONTEXT stream = VadStreamContext(Stream);

    UNREFERENCED_PARAMETER(PacketCount);
    if (stream->PacketMdl != NULL) {
        IoFreeMdl(stream->PacketMdl);
        stream->PacketMdl = NULL;
    }
    ExFreePoolWithTag(Packets, VAD_TAG);
    if (stream->PacketOwner != NULL) {
        VadEndpointRelease(stream->PacketOwner);
        stream->PacketOwner = NULL;
    }
}

static EVT_ACX_STREAM_GET_HW_LATENCY VadEvtGetHwLatency;
static NTSTATUS
VadEvtGetHwLatency(_In_ ACXSTREAM Stream, _Out_ ULONG *FifoSize, _Out_ ULONG *Delay)
{
    UNREFERENCED_PARAMETER(Stream);
    *FifoSize = 0;
    *Delay = 0;
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_SET_RENDER_PACKET VadEvtSetRenderPacket;
static NTSTATUS
VadEvtSetRenderPacket(_In_ ACXSTREAM Stream, _In_ ULONG Packet, _In_ ULONG Flags, _In_ ULONG EosPacketLength)
{
    UNREFERENCED_PARAMETER(Stream);
    UNREFERENCED_PARAMETER(Packet);
    UNREFERENCED_PARAMETER(Flags);
    UNREFERENCED_PARAMETER(EosPacketLength);
    return STATUS_SUCCESS;
}

// With one cyclic buffer, the "packet" is the lap through it.
static EVT_ACX_STREAM_GET_CURRENT_PACKET VadEvtGetCurrentPacket;
static NTSTATUS
VadEvtGetCurrentPacket(_In_ ACXSTREAM Stream, _Out_ PULONG CurrentPacket)
{
    *CurrentPacket = (ULONG)(VadStreamFrames(VadStreamContext(Stream), NULL) / VAD_BUFFER_FRAMES);
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_GET_CAPTURE_PACKET VadEvtGetCapturePacket;
static NTSTATUS
VadEvtGetCapturePacket(_In_ ACXSTREAM Stream, _Out_ PULONG LastCapturePacket, _Out_ PULONGLONG QPCPacketStart, _Out_ PBOOLEAN MoreData)
{
    PSTREAM_CONTEXT stream = VadStreamContext(Stream);
    LARGE_INTEGER   frequency;
    ULONGLONG       lap;

    (VOID)KeQueryPerformanceCounter(&frequency);
    lap = VadStreamFrames(stream, NULL) / VAD_BUFFER_FRAMES;
    if (lap == 0) {
        *LastCapturePacket = 0;
        *QPCPacketStart = (ULONGLONG)stream->RunQpc;
    } else {
        // The lap before the one running, and when it began.
        ULONGLONG frames = (lap - 1) * VAD_BUFFER_FRAMES;
        ULONGLONG ticks = (frames / VAD_SAMPLE_RATE) * (ULONGLONG)frequency.QuadPart
            + (frames % VAD_SAMPLE_RATE) * (ULONGLONG)frequency.QuadPart / VAD_SAMPLE_RATE;
        *LastCapturePacket = (ULONG)(lap - 1);
        *QPCPacketStart = (ULONGLONG)stream->RunQpc + ticks;
    }
    *MoreData = FALSE;
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_GET_PRESENTATION_POSITION VadEvtGetPresentationPosition;
static NTSTATUS
VadEvtGetPresentationPosition(_In_ ACXSTREAM Stream, _Out_ PULONGLONG PositionInBlocks, _Out_ PULONGLONG QPCPosition)
{
    LONGLONG now;

    *PositionInBlocks = VadStreamFrames(VadStreamContext(Stream), &now);
    *QPCPosition = (ULONGLONG)now;
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_PREPARE_HARDWARE VadEvtStreamPrepare;
static NTSTATUS
VadEvtStreamPrepare(_In_ ACXSTREAM Stream)
{
    UNREFERENCED_PARAMETER(Stream);
    return STATUS_SUCCESS;
}

// A stream that is stopped starts again from the beginning: only a pause
// keeps its position.
static EVT_ACX_STREAM_RELEASE_HARDWARE VadEvtStreamRelease;
static NTSTATUS
VadEvtStreamRelease(_In_ ACXSTREAM Stream)
{
    PSTREAM_CONTEXT stream = VadStreamContext(Stream);

    InterlockedExchange(&stream->Running, 0);
    stream->PausedFrames = 0;
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_RUN VadEvtStreamRun;
static NTSTATUS
VadEvtStreamRun(_In_ ACXSTREAM Stream)
{
    PSTREAM_CONTEXT       stream = VadStreamContext(Stream);
    PVAD_ENDPOINT         endpoint = stream->PacketOwner;
    VAD_ENDPOINT_CONTROL *control;

    if (endpoint == NULL) {
        return STATUS_INVALID_DEVICE_STATE;     // no buffer was ever allocated
    }
    control = endpoint->Control;
    {
        // Carry on from where the stream stood: the start is put as far
        // back as its position is long, rounded so that the position never
        // steps backwards.
        LARGE_INTEGER frequency;
        LONGLONG      now = KeQueryPerformanceCounter(&frequency).QuadPart;
        ULONGLONG     f = (ULONGLONG)frequency.QuadPart;
        ULONGLONG     back = (stream->PausedFrames / VAD_SAMPLE_RATE) * f
            + ((stream->PausedFrames % VAD_SAMPLE_RATE) * f + VAD_SAMPLE_RATE - 1) / VAD_SAMPLE_RATE;
        stream->RunQpc = now - (LONGLONG)back;
    }
    // A capture stream starts on silence. The engine writes only while a
    // stream runs, so whatever the buffer still holds is from before the
    // stop, and Windows could read up to a period of it before the engine's
    // next block. (A render stream's buffer is left alone: Windows fills it
    // before it starts the stream.)
    if (endpoint->Kind == VAD_KIND_CAPTURE) {
        RtlZeroMemory(endpoint->Buffer, VAD_BUFFER_BYTES);
    }
    InterlockedExchange(&stream->Running, 1);
    // The engine reads these when it sees the generation change and the
    // running flag on, so they are written first.
    InterlockedExchange64(&control->StreamRunQpc, stream->RunQpc);
    InterlockedExchange((volatile LONG *)&control->BufferFrames, VAD_BUFFER_FRAMES);
    InterlockedIncrement(&control->RunGeneration);
    InterlockedExchangePointer(&endpoint->RunStream, stream);
    InterlockedExchange(&control->Running, 1);
    return STATUS_SUCCESS;
}

static EVT_ACX_STREAM_PAUSE VadEvtStreamPause;
static NTSTATUS
VadEvtStreamPause(_In_ ACXSTREAM Stream)
{
    PSTREAM_CONTEXT stream = VadStreamContext(Stream);
    PVAD_ENDPOINT   endpoint = stream->PacketOwner;

    if (stream->Running != 0) {
        stream->PausedFrames = VadStreamFrames(stream, NULL);
        InterlockedExchange(&stream->Running, 0);
    }
    // Only the stream that set the endpoint running takes it back.
    if (endpoint != NULL && InterlockedCompareExchangePointer(&endpoint->RunStream, NULL, stream) == stream) {
        InterlockedExchange(&endpoint->Control->Running, 0);
    }
    return STATUS_SUCCESS;
}

// May run above passive level, so it only touches what is non-paged and
// frees nothing: the endpoint's reference goes with the stream's packets.
static EVT_WDF_OBJECT_CONTEXT_CLEANUP VadEvtStreamCleanup;
static VOID
VadEvtStreamCleanup(_In_ WDFOBJECT Object)
{
    PSTREAM_CONTEXT stream = VadStreamContext(Object);
    PVAD_ENDPOINT   endpoint = stream->PacketOwner;

    // A stream torn down without a pause must not leave the endpoint "running".
    if (endpoint != NULL && InterlockedCompareExchangePointer(&endpoint->RunStream, NULL, stream) == stream) {
        InterlockedExchange(&endpoint->Control->Running, 0);
    }
}

static BOOLEAN
VadIsEndpointFormat(_In_ ACXDATAFORMAT Format)
{
    GUID sub = AcxDataFormatGetSubFormat(Format);

    return AcxDataFormatGetSampleRate(Format) == VAD_SAMPLE_RATE
        && AcxDataFormatGetChannelsCount(Format) == VAD_CHANNELS
        && AcxDataFormatGetBitsPerSample(Format) == 32
        && AcxDataFormatGetBlockAlign(Format) == VAD_FRAME_BYTES
        && IsEqualGUID(&sub, &KSDATAFORMAT_SUBTYPE_PCM);
}

static EVT_ACX_CIRCUIT_CREATE_STREAM VadEvtCreateStream;
static NTSTATUS
VadEvtCreateStream(
    _In_ WDFDEVICE Device, _In_ ACXCIRCUIT Circuit, _In_ ACXPIN Pin, _In_ PACXSTREAM_INIT StreamInit,
    _In_ ACXDATAFORMAT StreamFormat, _In_ const GUID *SignalProcessingMode, _In_ ACXOBJECTBAG VarArguments)
{
    PVAD_ENDPOINT           endpoint = VadChildContext(Device)->Endpoint;
    ACX_STREAM_CALLBACKS    streamCallbacks;
    ACX_RT_STREAM_CALLBACKS rtCallbacks;
    WDF_OBJECT_ATTRIBUTES   attributes;
    ACXSTREAM               stream;
    NTSTATUS                status;

    UNREFERENCED_PARAMETER(Pin);
    UNREFERENCED_PARAMETER(SignalProcessingMode);
    UNREFERENCED_PARAMETER(VarArguments);

    if (endpoint == NULL) {
        return STATUS_DEVICE_REMOVED;
    }
    if (!VadIsEndpointFormat(StreamFormat)) {
        return STATUS_NOT_SUPPORTED;
    }

    ACX_STREAM_CALLBACKS_INIT(&streamCallbacks);
    streamCallbacks.EvtAcxStreamPrepareHardware = VadEvtStreamPrepare;
    streamCallbacks.EvtAcxStreamReleaseHardware = VadEvtStreamRelease;
    streamCallbacks.EvtAcxStreamRun = VadEvtStreamRun;
    streamCallbacks.EvtAcxStreamPause = VadEvtStreamPause;
    status = AcxStreamInitAssignAcxStreamCallbacks(StreamInit, &streamCallbacks);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    ACX_RT_STREAM_CALLBACKS_INIT(&rtCallbacks);
    rtCallbacks.EvtAcxStreamGetHwLatency = VadEvtGetHwLatency;
    rtCallbacks.EvtAcxStreamAllocateRtPackets = VadEvtAllocateRtPackets;
    rtCallbacks.EvtAcxStreamFreeRtPackets = VadEvtFreeRtPackets;
    rtCallbacks.EvtAcxStreamGetCurrentPacket = VadEvtGetCurrentPacket;
    rtCallbacks.EvtAcxStreamGetPresentationPosition = VadEvtGetPresentationPosition;
    if (endpoint->Kind == VAD_KIND_RENDER) {
        rtCallbacks.EvtAcxStreamSetRenderPacket = VadEvtSetRenderPacket;
    } else {
        rtCallbacks.EvtAcxStreamGetCapturePacket = VadEvtGetCapturePacket;
    }
    status = AcxStreamInitAssignAcxRtStreamCallbacks(StreamInit, &rtCallbacks);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attributes, STREAM_CONTEXT);
    attributes.EvtCleanupCallback = VadEvtStreamCleanup;
    status = AcxRtStreamCreate(Device, Circuit, &attributes, &StreamInit, &stream);
    if (!NT_SUCCESS(status)) {
        return status;
    }
    InterlockedIncrement64(&endpoint->Control->StreamsOpened);
    return STATUS_SUCCESS;
}

// ---------------------------------------------------------------------------
// The circuit
// ---------------------------------------------------------------------------

// Windows names an endpoint after its bridge pin. Every endpoint's pin is
// called by the product's short name, so that programs list
// "CachyQ (label)"; the label is the child device's name.
static EVT_ACX_OBJECT_PREPROCESS_REQUEST VadEvtPinNamePreprocess;
static VOID
VadEvtPinNamePreprocess(_In_ ACXOBJECT Object, _In_ ACXCONTEXT DriverContext, _In_ WDFREQUEST Request)
{
    static const WCHAR     name[] = L"CachyQ";
    ACXCIRCUIT             circuit = (ACXCIRCUIT)Object;
    ULONG                  bridgePin = (ULONG)(ULONG_PTR)DriverContext;
    ACX_REQUEST_PARAMETERS params;

    ACX_REQUEST_PARAMETERS_INIT(&params);
    AcxRequestGetParameters(Request, &params);
    if (params.Type != AcxRequestTypeProperty
        || params.Parameters.Property.Verb != AcxPropertyVerbGet
        || params.Parameters.Property.ItemId != bridgePin) {
        (VOID)AcxCircuitDispatchAcxRequest(circuit, Request);
        return;
    }
    if (params.Parameters.Property.ValueCb == 0) {
        WdfRequestCompleteWithInformation(Request, STATUS_BUFFER_OVERFLOW, sizeof(name));
    } else if (params.Parameters.Property.ValueCb < sizeof(name) || params.Parameters.Property.Value == NULL) {
        WdfRequestComplete(Request, STATUS_BUFFER_TOO_SMALL);
    } else {
        RtlCopyMemory(params.Parameters.Property.Value, name, sizeof(name));
        WdfRequestCompleteWithInformation(Request, STATUS_SUCCESS, sizeof(name));
    }
}

// The one format: 48 kHz, stereo, 32-bit integer PCM, for the raw and the
// default processing mode. (A pin that offers only float gives no endpoint.)
static NTSTATUS
VadAddFormat(_In_ WDFDEVICE Device, _In_ ACXCIRCUIT Circuit, _In_ ACXPIN Pin)
{
    KSDATAFORMAT_WAVEFORMATEXTENSIBLE format;
    ACX_DATAFORMAT_CONFIG             config;
    ACX_DATAFORMAT_LIST_CONFIG        listConfig;
    WDF_OBJECT_ATTRIBUTES             attributes;
    ACXDATAFORMAT                     dataFormat;
    ACXDATAFORMATLIST                 list;
    NTSTATUS                          status;

    RtlZeroMemory(&format, sizeof(format));
    format.DataFormat.FormatSize = sizeof(format);
    format.DataFormat.SampleSize = VAD_FRAME_BYTES;
    format.DataFormat.MajorFormat = KSDATAFORMAT_TYPE_AUDIO;
    format.DataFormat.SubFormat = KSDATAFORMAT_SUBTYPE_PCM;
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
    format.WaveFormatExt.SubFormat = KSDATAFORMAT_SUBTYPE_PCM;

    ACX_DATAFORMAT_CONFIG_INIT_KS(&config, &format);
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    attributes.ParentObject = Circuit;
    status = AcxDataFormatCreate(Device, &attributes, &config, &dataFormat);
    if (!NT_SUCCESS(status)) {
        return status;
    }
    list = AcxPinGetRawDataFormatList(Pin);
    if (list == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    status = AcxDataFormatListAddDataFormat(list, dataFormat);
    if (NT_SUCCESS(status)) status = AcxDataFormatListAssignDefaultDataFormat(list, dataFormat);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    ACX_DATAFORMAT_LIST_CONFIG_INIT(&listConfig);
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    attributes.ParentObject = Circuit;
    status = AcxDataFormatListCreate(Device, &attributes, &listConfig, &list);
    if (NT_SUCCESS(status)) status = AcxDataFormatListAddDataFormat(list, dataFormat);
    if (NT_SUCCESS(status)) status = AcxDataFormatListAssignDefaultDataFormat(list, dataFormat);
    if (NT_SUCCESS(status)) status = AcxPinAssignModeDataFormatList(Pin, &AUDIO_SIGNALPROCESSINGMODE_DEFAULT, list);
    return status;
}

// Called from the child device's prepare-hardware callback, which Windows
// also runs again when it restarts the device after installing it.
NTSTATUS
VadCircuitCreate(_In_ WDFDEVICE Child)
{
    PCHILD_CONTEXT        child = VadChildContext(Child);
    PVAD_ENDPOINT         endpoint = child->Endpoint;
    BOOLEAN               render;
    PACXCIRCUIT_INIT      init;
    WDF_OBJECT_ATTRIBUTES attributes;
    ACX_PIN_CONFIG        pinConfig;
    ACXCIRCUIT            circuit;
    ACXPIN                pins[2];
    UNICODE_STRING        name;
    NTSTATUS              status;

    if (endpoint == NULL) {
        return STATUS_DEVICE_REMOVED;
    }
    render = (endpoint->Kind == VAD_KIND_RENDER);

    init = AcxCircuitInitAllocate(Child);
    if (init == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    // The circuit's name is the reference string of its interfaces. It is
    // the same for every endpoint; the key is the device's instance id.
    // Capture circuits were called "Capture" while their pin was a
    // microphone. Windows keeps an endpoint by its interface, and a key that
    // had a microphone endpoint got no endpoint at all the first time it
    // came back as a line connector; under a new name it is a new endpoint.
    RtlInitUnicodeString(&name, render ? L"Render" : L"LineIn");
    status = AcxCircuitInitAssignName(init, &name);
    if (NT_SUCCESS(status)) {
        AcxCircuitInitSetCircuitType(init, render ? AcxCircuitTypeRender : AcxCircuitTypeCapture);
        status = AcxCircuitInitAssignAcxCreateStreamCallback(init, VadEvtCreateStream);
    }
    if (NT_SUCCESS(status)) {
        // Pin 0 is where audio enters the circuit and pin 1 where it leaves,
        // so the bridge pin is 1 on a render endpoint and 0 on a capture one.
        status = AcxCircuitInitAssignAcxRequestPreprocessCallback(init, VadEvtPinNamePreprocess,
            (ACXCONTEXT)(ULONG_PTR)(render ? 1 : 0), AcxRequestTypeProperty, &KSPROPSETID_Pin, KSPROPERTY_PIN_NAME);
    }
    if (!NT_SUCCESS(status)) {
        AcxCircuitInitFree(init);
        return status;
    }
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    status = AcxCircuitCreate(Child, &attributes, &init, &circuit);
    if (!NT_SUCCESS(status)) {
        if (init != NULL) {
            AcxCircuitInitFree(init);
        }
        return status;
    }

    // Render: programs play into pin 0, pin 1 is the "line out". Capture:
    // pin 0 is the "line in", programs record from pin 1. A speaker pin is
    // not used because Windows calls every such endpoint "Speakers". A
    // microphone pin is not used because Windows 11 attaches its own voice
    // processing (the "Voice Clarity" effect pack: noise suppression that a
    // program cannot switch off) to every microphone endpoint whose driver
    // brings no effects, in default mode, whatever modes the pin declares.
    // A line connector gets none, and a default-mode recorder then receives
    // the engine's samples as a raw-mode one does (chapter 70 §1.6, WIN-32).
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    attributes.ParentObject = circuit;
    ACX_PIN_CONFIG_INIT(&pinConfig);
    pinConfig.Type = AcxPinTypeSink;
    pinConfig.Communication = render ? AcxPinCommunicationSink : AcxPinCommunicationNone;
    pinConfig.Category = render ? &KSCATEGORY_AUDIO : &KSNODETYPE_LINE_CONNECTOR;
    if (render) {
        pinConfig.MaxStreams = 1;
    }
    status = AcxPinCreate(circuit, &attributes, &pinConfig, &pins[0]);
    if (!NT_SUCCESS(status)) {
        WdfObjectDelete(circuit);
        return status;
    }
    ACX_PIN_CONFIG_INIT(&pinConfig);
    pinConfig.Type = AcxPinTypeSource;
    pinConfig.Communication = render ? AcxPinCommunicationNone : AcxPinCommunicationSink;
    pinConfig.Category = render ? &KSNODETYPE_LINE_CONNECTOR : &KSCATEGORY_AUDIO;
    if (!render) {
        pinConfig.MaxStreams = 1;
    }
    status = AcxPinCreate(circuit, &attributes, &pinConfig, &pins[1]);
    if (!NT_SUCCESS(status)) {
        WdfObjectDelete(circuit);
        return status;
    }
    status = VadAddFormat(Child, circuit, render ? pins[0] : pins[1]);
    if (NT_SUCCESS(status)) status = AcxCircuitAddPins(circuit, pins, 2);
    if (NT_SUCCESS(status)) status = AcxDeviceAddCircuit(Child, circuit);
    if (!NT_SUCCESS(status)) {
        // Not left behind: Windows may prepare this device again, and a
        // second circuit of the same name must find none.
        VadTrace("%ws: no circuit, %08lx\n", endpoint->Key, status);
        WdfObjectDelete(circuit);
        return status;
    }
    child->Circuit = circuit;
    return STATUS_SUCCESS;
}
