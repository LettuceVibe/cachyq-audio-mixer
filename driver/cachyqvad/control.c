// The control device: the one handle an engine holds, and its six requests.
//
// Nothing a caller sends is trusted: every record has one size, and every
// number, index and string in it is checked before use.

#include "vad.h"

// What an endpoint number stands for right now. A slot's endpoint can end
// at any moment (its child device's clean-up takes only the table's lock), so
// the endpoint comes back referenced and the caller releases it.
typedef enum _VAD_NUMBER { VadNumberUnknown, VadNumberRemoved, VadNumberEndpoint } VAD_NUMBER;

static VAD_NUMBER
VadLookUp(_In_ ULONG Number, _Out_ PVAD_ENDPOINT *Endpoint)
{
    VAD_NUMBER what = VadNumberUnknown;
    KIRQL      irql;

    *Endpoint = NULL;
    if (Number == 0 || Number > VAD_MAX_ENDPOINTS) {
        return VadNumberUnknown;
    }
    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    if (g_Vad.Slots[Number - 1].Endpoint != NULL) {
        *Endpoint = g_Vad.Slots[Number - 1].Endpoint;
        VadEndpointReference(*Endpoint);
        what = VadNumberEndpoint;
    } else if (g_Vad.Slots[Number - 1].Removed) {
        what = VadNumberRemoved;
    }
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    return what;
}

// Every endpoint the table holds, referenced. Returns how many.
static ULONG
VadCollect(_Out_writes_(VAD_MAX_ENDPOINTS) PVAD_ENDPOINT *Endpoints)
{
    ULONG count = 0;
    ULONG i;
    KIRQL irql;

    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    for (i = 0; i < VAD_MAX_ENDPOINTS; i++) {
        if (g_Vad.Slots[i].Endpoint != NULL) {
            Endpoints[count] = g_Vad.Slots[i].Endpoint;
            VadEndpointReference(Endpoints[count]);
            count++;
        }
    }
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    return count;
}

// Exact sizes, both ways.
static NTSTATUS
VadBuffers(_In_ WDFREQUEST Request, _In_ size_t InLen, _In_ size_t OutLen, _In_ size_t InWant, _In_ size_t OutWant, _Out_ PVOID *In, _Out_ PVOID *Out)
{
    NTSTATUS status = STATUS_SUCCESS;

    *In = NULL;
    *Out = NULL;
    if (InLen != InWant || OutLen != OutWant) {
        return STATUS_INVALID_PARAMETER;
    }
    if (InWant != 0) {
        status = WdfRequestRetrieveInputBuffer(Request, InWant, In, NULL);
    }
    if (NT_SUCCESS(status) && OutWant != 0) {
        status = WdfRequestRetrieveOutputBuffer(Request, OutWant, Out, NULL);
    }
    return NT_SUCCESS(status) ? STATUS_SUCCESS : STATUS_INVALID_PARAMETER;
}

// Lock held.
static NTSTATUS
VadHello(_In_ const VAD_HELLO_IN *In, _Out_ VAD_HELLO_OUT *Out)
{
    LARGE_INTEGER frequency;
    LONGLONG      epoch = In->EpochQpc;     // read before Out is written: one buffer
    LONGLONG      now;
    PVAD_ENDPOINT held[VAD_MAX_ENDPOINTS];
    ULONG         count = VadCollect(held);
    BOOLEAN       inUse = (count != 0);

    now = KeQueryPerformanceCounter(&frequency).QuadPart;
    while (count != 0) {
        VadEndpointRelease(held[--count]);
    }
    if (inUse) {
        // Endpoints already made carry the first epoch, and it cannot be
        // moved under them: a Hello that asks for another one is refused,
        // not ignored. The same one is answered however old it has become.
        if (epoch != g_Vad.EpochQpc) {
            return STATUS_INVALID_PARAMETER;
        }
    } else if (epoch < 0 || epoch > now + 3600 * frequency.QuadPart) {
        // A new epoch may be as old as the engine that sends it: an engine
        // that has run for days greets again with its first epoch when the
        // root device has come back (chapter 70 §2.1), and by then the table
        // is empty. So the past is not limited, short of the counter's zero.
        // An epoch below zero, or more than an hour ahead, is a malformed
        // record; the timer's arithmetic counts on both limits.
        return STATUS_INVALID_PARAMETER;
    }
    if (!inUse) {
        VadTimerStop();
        g_Vad.EpochQpc = epoch;
        g_Vad.QpcFrequency = frequency.QuadPart;
        g_Vad.HelloDone = TRUE;
        VadTimerStart();
    }
    Out->ContractVersion = VAD_CONTRACT_VERSION;
    Out->MaxEndpoints = VAD_MAX_ENDPOINTS;
    Out->Format = VAD_ENDPOINT_FORMAT;
    Out->PacketFrames = VAD_PERIOD_FRAMES;
    Out->Copying = 0;
    Out->Reserved = 0;
    return STATUS_SUCCESS;
}

// Lock held. Maps the block into the process that sent the request.
static NTSTATUS
VadMap(_In_ WDFREQUEST Request, _In_ PVAD_ENDPOINT Endpoint, _Out_ VAD_MAP_OUT *Out)
{
    PEPROCESS process = IoGetRequestorProcess(WdfRequestWdmGetIrp(Request));
    HANDLE    handle;
    PVOID     base = NULL;
    SIZE_T    size = VAD_BLOCK_BYTES;
    NTSTATUS  status;

    if (process == NULL) {
        process = PsGetCurrentProcess();
    }
    status = ObOpenObjectByPointer(process, OBJ_KERNEL_HANDLE, NULL, PROCESS_ALL_ACCESS, *PsProcessType, KernelMode, &handle);
    if (!NT_SUCCESS(status)) {
        return status;
    }
    status = ZwMapViewOfSection(Endpoint->Section, handle, &base, 0, VAD_BLOCK_BYTES, NULL, &size, ViewUnmap, 0, PAGE_READWRITE);
    ZwClose(handle);
    if (!NT_SUCCESS(status)) {
        return status;
    }
    ObReferenceObject(process);
    Endpoint->UserProcess = process;
    Endpoint->UserView = base;
    Out->Address = (ULONGLONG)(ULONG_PTR)base;
    Out->Length = VAD_BLOCK_BYTES;
    return STATUS_SUCCESS;
}

static EVT_WDF_IO_QUEUE_IO_DEVICE_CONTROL VadEvtIoDeviceControl;
static VOID
VadEvtIoDeviceControl(_In_ WDFQUEUE Queue, _In_ WDFREQUEST Request, _In_ size_t OutLen, _In_ size_t InLen, _In_ ULONG Code)
{
    WDFFILEOBJECT file = WdfRequestGetFileObject(Request);
    NTSTATUS      status = STATUS_INVALID_DEVICE_REQUEST;
    ULONG_PTR     information = 0;
    PVOID         in;
    PVOID         out;
    PVAD_ENDPOINT endpoint;
    VAD_NUMBER    what;

    UNREFERENCED_PARAMETER(Queue);
    if (file == NULL) {
        WdfRequestComplete(Request, STATUS_INVALID_DEVICE_REQUEST);
        return;
    }

    WdfWaitLockAcquire(g_Vad.Lock, NULL);
    // Judged under the lock: the handle's clean-up ends the open under it,
    // and a request that waited behind the clean-up must find it ended.
    if (!VadFileContext(file)->IsControl) {
        WdfWaitLockRelease(g_Vad.Lock);
        WdfRequestComplete(Request, STATUS_INVALID_DEVICE_REQUEST);
        return;
    }
    switch (Code) {
    case VAD_IOCTL_HELLO:
        status = VadBuffers(Request, InLen, OutLen, sizeof(VAD_HELLO_IN), sizeof(VAD_HELLO_OUT), &in, &out);
        if (NT_SUCCESS(status)) {
            status = VadHello((const VAD_HELLO_IN *)in, (VAD_HELLO_OUT *)out);
            information = NT_SUCCESS(status) ? sizeof(VAD_HELLO_OUT) : 0;
        }
        break;

    case VAD_IOCTL_CREATE_ENDPOINT:
        status = VadBuffers(Request, InLen, OutLen, sizeof(VAD_CREATE_IN), sizeof(VAD_CREATE_OUT), &in, &out);
        if (NT_SUCCESS(status) && !g_Vad.HelloDone) {
            status = STATUS_INVALID_PARAMETER;
        }
        if (NT_SUCCESS(status)) {
            // Input and output share one buffer: work from a copy.
            VAD_CREATE_IN *copy = (VAD_CREATE_IN *)ExAllocatePool2(POOL_FLAG_PAGED, sizeof(VAD_CREATE_IN), VAD_TAG);
            if (copy == NULL) {
                status = STATUS_INSUFFICIENT_RESOURCES;
            } else {
                ULONG number = 0;
                RtlCopyMemory(copy, in, sizeof(VAD_CREATE_IN));
                // A key whose removal could not be started earlier gets
                // another try before it is found "busy".
                VadEndpointsRetryRemovals();
                status = VadEndpointCreate(copy, &number);
                ExFreePoolWithTag(copy, VAD_TAG);
                if (NT_SUCCESS(status)) {
                    ((VAD_CREATE_OUT *)out)->Endpoint = number;
                    information = sizeof(VAD_CREATE_OUT);
                }
            }
        }
        break;

    case VAD_IOCTL_MAP_ENDPOINT:
        status = VadBuffers(Request, InLen, OutLen, sizeof(VAD_ENDPOINT_IN), sizeof(VAD_MAP_OUT), &in, &out);
        if (NT_SUCCESS(status)) {
            what = VadLookUp(((const VAD_ENDPOINT_IN *)in)->Endpoint, &endpoint);
            if (what != VadNumberEndpoint || endpoint->State != VadLive || endpoint->RemoveWanted || endpoint->UserView != NULL) {
                status = STATUS_INVALID_PARAMETER;
            } else {
                status = VadMap(Request, endpoint, (VAD_MAP_OUT *)out);
                information = NT_SUCCESS(status) ? sizeof(VAD_MAP_OUT) : 0;
            }
            if (endpoint != NULL) {
                VadEndpointRelease(endpoint);
            }
        }
        break;

    case VAD_IOCTL_REMOVE_ENDPOINT:
        status = VadBuffers(Request, InLen, OutLen, sizeof(VAD_ENDPOINT_IN), 0, &in, &out);
        if (NT_SUCCESS(status)) {
            what = VadLookUp(((const VAD_ENDPOINT_IN *)in)->Endpoint, &endpoint);
            if (what == VadNumberUnknown) {
                status = STATUS_INVALID_PARAMETER;
            } else if (endpoint != NULL) {
                VadEndpointStartRemoval(endpoint, "request");
                VadEndpointRelease(endpoint);
            }
        }
        break;

    case VAD_IOCTL_REMOVE_ALL:
        status = VadBuffers(Request, InLen, OutLen, 0, sizeof(VAD_REMOVE_ALL_OUT), &in, &out);
        if (NT_SUCCESS(status)) {
            PVAD_ENDPOINT held[VAD_MAX_ENDPOINTS];
            ULONG         count = VadCollect(held);
            ULONG         started = 0;
            while (count != 0) {
                endpoint = held[--count];
                if (endpoint->State == VadLive && !endpoint->RemoveWanted) {
                    VadEndpointStartRemoval(endpoint, "remove all");
                    started++;
                }
                VadEndpointRelease(endpoint);
            }
            VadEndpointsRetryRemovals();
            ((VAD_REMOVE_ALL_OUT *)out)->Started = started;
            information = sizeof(VAD_REMOVE_ALL_OUT);
        }
        break;

    case VAD_IOCTL_STATUS:
        status = VadBuffers(Request, InLen, OutLen, sizeof(VAD_ENDPOINT_IN), sizeof(VAD_STATUS_OUT), &in, &out);
        if (NT_SUCCESS(status)) {
            ULONG number = ((const VAD_ENDPOINT_IN *)in)->Endpoint;
            what = VadLookUp(number, &endpoint);
            if (what == VadNumberUnknown) {
                status = STATUS_INVALID_PARAMETER;
            } else {
                VAD_STATUS_OUT *reply = (VAD_STATUS_OUT *)out;
                if (endpoint != NULL && endpoint->State != VadGone) {
                    VAD_ENDPOINT_CONTROL *control = endpoint->Control;
                    reply->Running = (ULONG)control->Running;
                    reply->Removed = 0;
                    reply->Counters.FreeRuns = (ULONGLONG)control->FreeRuns;
                    reply->Counters.MissedPeriods = (ULONGLONG)control->MissedPeriods;
                    reply->Counters.StreamsOpened = (ULONGLONG)control->StreamsOpened;
                } else if (endpoint != NULL) {
                    // Its child device ended while this request looked it up.
                    VAD_ENDPOINT_CONTROL *control = endpoint->Control;
                    reply->Running = 0;
                    reply->Removed = 1;
                    reply->Counters.FreeRuns = (ULONGLONG)control->FreeRuns;
                    reply->Counters.MissedPeriods = (ULONGLONG)control->MissedPeriods;
                    reply->Counters.StreamsOpened = (ULONGLONG)control->StreamsOpened;
                } else {
                    KIRQL irql;
                    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
                    reply->Counters = g_Vad.Slots[number - 1].Counters;
                    KeReleaseSpinLock(&g_Vad.TableLock, irql);
                    reply->Running = 0;
                    reply->Removed = 1;
                }
                information = sizeof(VAD_STATUS_OUT);
            }
            if (endpoint != NULL) {
                VadEndpointRelease(endpoint);
            }
        }
        break;

    default:
        break;
    }
    WdfWaitLockRelease(g_Vad.Lock);
    WdfRequestCompleteWithInformation(Request, status, information);
}

static EVT_WDF_DEVICE_FILE_CREATE VadEvtFileCreate;
static VOID
VadEvtFileCreate(_In_ WDFDEVICE Device, _In_ WDFREQUEST Request, _In_ WDFFILEOBJECT FileObject)
{
    PUNICODE_STRING name = WdfFileObjectGetFileName(FileObject);

    UNREFERENCED_PARAMETER(Device);
    VadFileContext(FileObject)->IsControl = FALSE;
    if (name != NULL && name->Length != 0) {
        WdfRequestComplete(Request, STATUS_OBJECT_NAME_NOT_FOUND);
        return;
    }
    // One control handle at a time, whoever asks (chapter 70 §1.3).
    if (InterlockedCompareExchange(&g_Vad.ControlOpen, 1, 0) != 0) {
        WdfRequestComplete(Request, STATUS_SHARING_VIOLATION);
        return;
    }
    WdfWaitLockAcquire(g_Vad.Lock, NULL);
    VadFileContext(FileObject)->IsControl = TRUE;
    VadEndpointsRetryRemovals();
    WdfWaitLockRelease(g_Vad.Lock);
    VadTrace("control handle opened\n");
    WdfRequestComplete(Request, STATUS_SUCCESS);
}

// The last handle to the open is gone: a close, the process ending, a kill,
// a crash. Everything the handle made goes now.
static EVT_WDF_FILE_CLEANUP VadEvtFileCleanup;
static VOID
VadEvtFileCleanup(_In_ WDFFILEOBJECT FileObject)
{
    PVAD_ENDPOINT held[VAD_MAX_ENDPOINTS];
    PVAD_ENDPOINT gone[VAD_MAX_ENDPOINTS];
    ULONG         heldCount;
    ULONG         count = 0;
    ULONG         i;
    KIRQL         irql;

    WdfWaitLockAcquire(g_Vad.Lock, NULL);
    if (!VadFileContext(FileObject)->IsControl) {
        WdfWaitLockRelease(g_Vad.Lock);
        return;
    }
    VadFileContext(FileObject)->IsControl = FALSE;
    VadTimerStop();
    heldCount = VadCollect(held);
    for (i = 0; i < heldCount; i++) {
        VadEndpointStartRemoval(held[i], "handle clean-up");
        VadEndpointRelease(held[i]);
    }
    // The numbers end with the handle; the endpoints end when Windows has
    // finished removing them.
    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    for (i = 0; i < VAD_MAX_ENDPOINTS; i++) {
        if (g_Vad.Slots[i].Endpoint != NULL) {
            g_Vad.Slots[i].Endpoint->Slot = VAD_NO_SLOT;
            gone[count++] = g_Vad.Slots[i].Endpoint;
        }
        RtlZeroMemory(&g_Vad.Slots[i], sizeof(VAD_SLOT));
    }
    g_Vad.FreeOrder = 0;
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    g_Vad.HelloDone = FALSE;
    VadEndpointsRetryRemovals();
    WdfWaitLockRelease(g_Vad.Lock);

    for (i = 0; i < count; i++) {
        VadEndpointRelease(gone[i]);
    }
    VadTrace("control handle cleaned up, %lu endpoints removed\n", count);
    InterlockedExchange(&g_Vad.ControlOpen, 0);
}

NTSTATUS
VadControlCreate(_In_ WDFDRIVER Driver)
{
    DECLARE_CONST_UNICODE_STRING(deviceName, VAD_CONTROL_NT_NAME);
    DECLARE_CONST_UNICODE_STRING(linkName, VAD_CONTROL_DOS_NAME);
    // System and administrators: everything. Interactive users: read and
    // write, which is all that opening the handle and sending requests needs.
    DECLARE_CONST_UNICODE_STRING(sddl, L"D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)");
    PWDFDEVICE_INIT       init;
    WDF_FILEOBJECT_CONFIG fileConfig;
    WDF_OBJECT_ATTRIBUTES attributes;
    WDF_IO_QUEUE_CONFIG   queueConfig;
    WDFDEVICE             control;
    WDFQUEUE              queue;
    NTSTATUS              status;

    init = WdfControlDeviceInitAllocate(Driver, &sddl);
    if (init == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    WdfDeviceInitSetCharacteristics(init, FILE_DEVICE_SECURE_OPEN, TRUE);
    status = WdfDeviceInitAssignName(init, &deviceName);
    if (!NT_SUCCESS(status)) {
        WdfDeviceInitFree(init);
        return status;
    }
    WDF_FILEOBJECT_CONFIG_INIT(&fileConfig, VadEvtFileCreate, WDF_NO_EVENT_CALLBACK, VadEvtFileCleanup);
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attributes, FILE_CONTEXT);
    WdfDeviceInitSetFileObjectConfig(init, &fileConfig, &attributes);

    // Requests take a wait lock and call routines that need passive level,
    // so the framework is told to deliver every callback there.
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    attributes.ExecutionLevel = WdfExecutionLevelPassive;
    status = WdfDeviceCreate(&init, &attributes, &control);
    if (!NT_SUCCESS(status)) {
        WdfDeviceInitFree(init);
        return status;
    }
    status = WdfDeviceCreateSymbolicLink(control, &linkName);
    if (NT_SUCCESS(status)) {
        // One request at a time; none of them waits for anything.
        WDF_IO_QUEUE_CONFIG_INIT_DEFAULT_QUEUE(&queueConfig, WdfIoQueueDispatchSequential);
        queueConfig.EvtIoDeviceControl = VadEvtIoDeviceControl;
        queueConfig.PowerManaged = WdfFalse;
        status = WdfIoQueueCreate(control, &queueConfig, WDF_NO_OBJECT_ATTRIBUTES, &queue);
    }
    if (NT_SUCCESS(status)) {
        status = VadTimerCreate(control);
    }
    if (!NT_SUCCESS(status)) {
        g_Vad.Timer = NULL;
        WdfObjectDelete(control);
        return status;
    }
    g_Vad.Control = control;
    WdfControlFinishInitializing(control);
    return STATUS_SUCCESS;
}

// The root device object is being deleted, so the control device must go
// too or the driver could never unload.
VOID
VadControlRootGone(VOID)
{
    WDFDEVICE control;

    WdfWaitLockAcquire(g_Vad.Lock, NULL);
    VadTimerStop();
    control = g_Vad.Control;
    g_Vad.Control = NULL;
    g_Vad.Timer = NULL;
    WdfWaitLockRelease(g_Vad.Lock);
    if (control != NULL) {
        WdfObjectDelete(control);
    }
}
