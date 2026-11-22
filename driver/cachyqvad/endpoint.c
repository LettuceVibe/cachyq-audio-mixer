// Endpoints: their memory, their child device, and how they go.

#include "vad.h"

VOID
VadEndpointReference(_In_ PVAD_ENDPOINT Endpoint)
{
    InterlockedIncrement(&Endpoint->Refs);
}

// Passive level only: the last release unmaps and closes. Every caller is a
// request, the handle's clean-up, a device's clean-up or a stream's
// packet-release callback, all of which run at passive level.
VOID
VadEndpointRelease(_In_ PVAD_ENDPOINT Endpoint)
{
    if (InterlockedDecrement(&Endpoint->Refs) != 0) {
        return;
    }
    NT_ASSERT(KeGetCurrentIrql() == PASSIVE_LEVEL);
    if (Endpoint->UserProcess != NULL) {
        // The endpoint ended without a Remove (the root device went away):
        // the owner still has its view and may be using it, so it is left to
        // the owner's process. Only the hold on that process is dropped.
        ObDereferenceObject(Endpoint->UserProcess);
        Endpoint->UserProcess = NULL;
        Endpoint->UserView = NULL;
    }
    if (Endpoint->Mdl != NULL) {
        // Also takes away the driver's own mapping of the pages.
        MmUnlockPages(Endpoint->Mdl);
        IoFreeMdl(Endpoint->Mdl);
    }
    if (Endpoint->View != NULL) {
        MmUnmapViewInSystemSpace(Endpoint->View);
    }
    if (Endpoint->SectionObject != NULL) {
        ObDereferenceObject(Endpoint->SectionObject);
    }
    if (Endpoint->Section != NULL) {
        ZwClose(Endpoint->Section);
    }
    ExFreePoolWithTag(Endpoint, VAD_TAG);
}

// The block is a section of committed memory. The driver maps it into
// system space and locks its pages, so the timer and the Windows audio
// engine can use them at any time; the owner gets a view of the same pages.
// A view belongs to its process: the system removes it when the process
// ends, however it ends, and the pages stay until the last user lets go.
static NTSTATUS
VadEndpointAllocateBlock(_Inout_ PVAD_ENDPOINT Endpoint)
{
    OBJECT_ATTRIBUTES attributes;
    LARGE_INTEGER     size;
    SIZE_T            viewSize = VAD_BLOCK_BYTES;
    NTSTATUS          status;

    size.QuadPart = VAD_BLOCK_BYTES;
    InitializeObjectAttributes(&attributes, NULL, OBJ_KERNEL_HANDLE, NULL, NULL);
    status = ZwCreateSection(&Endpoint->Section, SECTION_ALL_ACCESS, &attributes, &size, PAGE_READWRITE, SEC_COMMIT, NULL);
    if (!NT_SUCCESS(status)) {
        Endpoint->Section = NULL;
        return status;
    }
    status = ObReferenceObjectByHandle(Endpoint->Section, SECTION_ALL_ACCESS, NULL, KernelMode, &Endpoint->SectionObject, NULL);
    if (!NT_SUCCESS(status)) {
        Endpoint->SectionObject = NULL;
        return status;
    }
    status = MmMapViewInSystemSpace(Endpoint->SectionObject, &Endpoint->View, &viewSize);
    if (!NT_SUCCESS(status)) {
        Endpoint->View = NULL;
        return status;
    }
    if (viewSize < VAD_BLOCK_BYTES) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    Endpoint->Mdl = IoAllocateMdl(Endpoint->View, VAD_BLOCK_BYTES, FALSE, FALSE, NULL);
    if (Endpoint->Mdl == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    __try {
        MmProbeAndLockPages(Endpoint->Mdl, KernelMode, IoModifyAccess);
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        IoFreeMdl(Endpoint->Mdl);
        Endpoint->Mdl = NULL;
        return GetExceptionCode();
    }
    // The view's address is pageable even while its pages are locked, so
    // everything the driver does with the block goes through a mapping of the
    // locked pages themselves, which is not.
    Endpoint->Control = (VAD_ENDPOINT_CONTROL *)MmGetSystemAddressForMdlSafe(Endpoint->Mdl, NormalPagePriority | MdlMappingNoExecute);
    if (Endpoint->Control == NULL) {
        MmUnlockPages(Endpoint->Mdl);
        IoFreeMdl(Endpoint->Mdl);
        Endpoint->Mdl = NULL;
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    Endpoint->Buffer = (PUCHAR)Endpoint->Control + VAD_BLOCK_BUFFER_OFFSET;
    RtlZeroMemory(Endpoint->Control, VAD_BLOCK_BYTES);
    Endpoint->Control->EpochQpc = g_Vad.EpochQpc;
    Endpoint->Control->QpcFrequency = g_Vad.QpcFrequency;
    return STATUS_SUCCESS;
}

// Removes the owner's view. Lock held. Works from any process: the view is
// named by its process, and a process that is already ending has none left.
VOID
VadEndpointUnmapUser(_In_ PVAD_ENDPOINT Endpoint)
{
    HANDLE   process;
    NTSTATUS status;

    if (Endpoint->UserView == NULL) {
        return;
    }
    status = ObOpenObjectByPointer(Endpoint->UserProcess, OBJ_KERNEL_HANDLE, NULL, PROCESS_ALL_ACCESS, *PsProcessType, KernelMode, &process);
    if (NT_SUCCESS(status)) {
        status = ZwUnmapViewOfSection(process, Endpoint->UserView);
        ZwClose(process);
    }
    if (!NT_SUCCESS(status)) {
        VadTrace("%ws: the owner's view was not unmapped (%08lx); it goes with the process\n", Endpoint->Key, status);
    }
    ObDereferenceObject(Endpoint->UserProcess);
    Endpoint->UserView = NULL;
    Endpoint->UserProcess = NULL;
}

// ---------------------------------------------------------------------------
// The child device
// ---------------------------------------------------------------------------

static EVT_WDF_DEVICE_PREPARE_HARDWARE VadEvtChildPrepareHardware;
static NTSTATUS
VadEvtChildPrepareHardware(_In_ WDFDEVICE Device, _In_ WDFCMRESLIST Raw, _In_ WDFCMRESLIST Translated)
{
    PVAD_ENDPOINT            endpoint = VadChildContext(Device)->Endpoint;
    WDF_DEVICE_PROPERTY_DATA property;
    size_t                   bytes = 0;

    UNREFERENCED_PARAMETER(Raw);
    UNREFERENCED_PARAMETER(Translated);

    // Windows shows an endpoint as "PIN NAME (DEVICE NAME)" and reads the
    // device's name at every start, so the label goes here.
    (VOID)RtlStringCbLengthW(endpoint->Name, sizeof(endpoint->Name), &bytes);
    WDF_DEVICE_PROPERTY_DATA_INIT(&property, &DEVPKEY_Device_FriendlyName);
    (VOID)WdfDeviceAssignProperty(Device, &property, DEVPROP_TYPE_STRING, (ULONG)(bytes + sizeof(WCHAR)), endpoint->Name);

    return VadCircuitCreate(Device);
}

static EVT_WDF_DEVICE_RELEASE_HARDWARE VadEvtChildReleaseHardware;
static NTSTATUS
VadEvtChildReleaseHardware(_In_ WDFDEVICE Device, _In_ WDFCMRESLIST Translated)
{
    PCHILD_CONTEXT child = VadChildContext(Device);

    UNREFERENCED_PARAMETER(Translated);
    if (child->Circuit != NULL) {
        (VOID)AcxDeviceRemoveCircuit(Device, child->Circuit);
        child->Circuit = NULL;
    }
    return STATUS_SUCCESS;
}

// The child device object is going: the removal is complete.
static EVT_WDF_OBJECT_CONTEXT_CLEANUP VadEvtChildCleanup;
static VOID
VadEvtChildCleanup(_In_ WDFOBJECT Object)
{
    PCHILD_CONTEXT child = VadChildContext(Object);
    PVAD_ENDPOINT  endpoint = child->Endpoint;
    BOOLEAN        dropSlot = FALSE;
    KIRQL          irql;

    if (endpoint == NULL) {
        return;
    }
    child->Endpoint = NULL;

    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    endpoint->State = VadGone;
    endpoint->Child = NULL;
    if (!IsListEmpty(&endpoint->Link)) {
        RemoveEntryList(&endpoint->Link);
        InitializeListHead(&endpoint->Link);
    }
    if (endpoint->Slot != VAD_NO_SLOT && g_Vad.Slots[endpoint->Slot].Endpoint == endpoint) {
        // The number stays answerable: Status reports the completed removal.
        VAD_SLOT *slot = &g_Vad.Slots[endpoint->Slot];
        slot->Endpoint = NULL;
        slot->Removed = TRUE;
        slot->Counters.FreeRuns = (ULONGLONG)endpoint->Control->FreeRuns;
        slot->Counters.MissedPeriods = (ULONGLONG)endpoint->Control->MissedPeriods;
        slot->Counters.StreamsOpened = (ULONGLONG)endpoint->Control->StreamsOpened;
        slot->FreedAt = ++g_Vad.FreeOrder;
        endpoint->Slot = VAD_NO_SLOT;
        dropSlot = TRUE;
    }
    KeReleaseSpinLock(&g_Vad.TableLock, irql);

    VadTrace("%ws: removal complete\n", endpoint->Key);
    if (dropSlot) {
        VadEndpointRelease(endpoint);
    }
    VadEndpointRelease(endpoint);
}

// Lock held.
static NTSTATUS
VadEndpointCreateChild(_In_ PVAD_ENDPOINT Endpoint)
{
    DECLARE_CONST_UNICODE_STRING(hardwareId, L"cachyqvad\\Endpoint");
    DECLARE_CONST_UNICODE_STRING(description, L"CachyQ Virtual Audio Mixer Endpoint");
    DECLARE_CONST_UNICODE_STRING(location, L"CachyQ Virtual Audio Mixer");
    PWDFDEVICE_INIT              init;
    ACX_DEVICEINIT_CONFIG        acxInit;
    ACX_DEVICE_CONFIG            acxConfig;
    WDF_PNPPOWER_EVENT_CALLBACKS pnp;
    WDF_OBJECT_ATTRIBUTES        attributes;
    WDF_DEVICE_PNP_CAPABILITIES  capabilities;
    UNICODE_STRING               instance;
    WDFDEVICE                    child;
    KIRQL                        irql;
    NTSTATUS                     status;

    init = WdfPdoInitAllocate(g_Vad.Root);
    if (init == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    RtlInitUnicodeString(&instance, Endpoint->Instance);

    // A raw device: this driver is all there is in its stack. The INF still
    // installs it (class MEDIA), without which Windows builds no endpoint.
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
        return status;
    }

    WDF_PNPPOWER_EVENT_CALLBACKS_INIT(&pnp);
    pnp.EvtDevicePrepareHardware = VadEvtChildPrepareHardware;
    pnp.EvtDeviceReleaseHardware = VadEvtChildReleaseHardware;
    WdfDeviceInitSetPnpPowerEventCallbacks(init, &pnp);

    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attributes, CHILD_CONTEXT);
    attributes.EvtCleanupCallback = VadEvtChildCleanup;
    status = WdfDeviceCreate(&init, &attributes, &child);
    if (!NT_SUCCESS(status)) {
        WdfDeviceInitFree(init);
        return status;
    }
    // From here the child's clean-up finishes the endpoint, also on failure.
    VadEndpointReference(Endpoint);
    VadChildContext(child)->Endpoint = Endpoint;
    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    InsertTailList(&g_Vad.Endpoints, &Endpoint->Link);
    KeReleaseSpinLock(&g_Vad.TableLock, irql);

    WDF_DEVICE_PNP_CAPABILITIES_INIT(&capabilities);
    capabilities.Removable = WdfTrue;
    capabilities.SurpriseRemovalOK = WdfTrue;
    // The instance id is unique on the whole machine, not only under this
    // parent: the device path, and with it the Windows endpoint id, then
    // stays the same when the root device node is ever made anew.
    capabilities.UniqueID = WdfTrue;
    WdfDeviceSetPnpCapabilities(child, &capabilities);

    ACX_DEVICE_CONFIG_INIT(&acxConfig);
    status = AcxDeviceInitialize(child, &acxConfig);
    if (NT_SUCCESS(status)) {
        status = AcxDeviceAddCircuitDevice(g_Vad.Root, child);
    }
    if (!NT_SUCCESS(status)) {
        WdfObjectDelete(child);
        return status;
    }
    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    if (Endpoint->State == VadLive) {
        Endpoint->Child = child;
    }
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    return STATUS_SUCCESS;
}

// ---------------------------------------------------------------------------
// Creation
// ---------------------------------------------------------------------------

// Copies a counted name, refusing what the contract refuses.
static NTSTATUS
VadCopyName(_Out_writes_(VAD_MAX_NAME_UNITS + 1) PWCHAR To, _In_ const VAD_NAME *From)
{
    ULONG i;

    if (From->Len == 0 || From->Len > VAD_MAX_NAME_UNITS) {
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

// The key as a device instance id: what such an id may not hold becomes '_',
// and letters are folded, because Windows compares instance ids without case.
// Two keys with the same result are the same device node.
static VOID
VadInstanceFromKey(_Out_writes_(VAD_MAX_NAME_UNITS + 1) PWCHAR To, _In_z_ PCWSTR Key)
{
    ULONG i;

    for (i = 0; Key[i] != 0 && i < VAD_MAX_NAME_UNITS; i++) {
        WCHAR c = Key[i];
        if (c <= 0x20 || c > 0x7E || c == L',' || c == L'\\' || c == L'/') {
            c = L'_';
        } else if (c >= L'A' && c <= L'Z') {
            c = (WCHAR)(c - L'A' + L'a');
        }
        To[i] = c;
    }
    To[i] = 0;
}

// Is this device node still in use? Two device objects with one instance id
// would be fatal to Plug and Play, so a creation is refused while one exists:
// as the caller's mistake if it is a live endpoint of the handle, as a matter
// of waiting if it is still on its way out. The endpoint is judged under the
// table's lock, because its child device's clean-up can end it at any time.
static NTSTATUS
VadInstanceInUse(_In_z_ PCWSTR Instance)
{
    NTSTATUS    status = STATUS_SUCCESS;
    PLIST_ENTRY entry;
    KIRQL       irql;

    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    for (entry = g_Vad.Endpoints.Flink; entry != &g_Vad.Endpoints; entry = entry->Flink) {
        PVAD_ENDPOINT endpoint = CONTAINING_RECORD(entry, VAD_ENDPOINT, Link);
        if (wcscmp(endpoint->Instance, Instance) == 0) {
            status = (endpoint->State == VadLive && endpoint->Slot != VAD_NO_SLOT) ? STATUS_INVALID_PARAMETER : STATUS_DEVICE_BUSY;
            break;
        }
    }
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    return status;
}

// Lock held.
NTSTATUS
VadEndpointCreate(_In_ const VAD_CREATE_IN *In, _Out_ ULONG *Number)
{
    PVAD_ENDPOINT endpoint;
    ULONG         slot = VAD_NO_SLOT;
    ULONG         i;
    KIRQL         irql;
    NTSTATUS      status;

    *Number = 0;
    if (In->Kind != VAD_KIND_RENDER && In->Kind != VAD_KIND_CAPTURE) {
        return STATUS_INVALID_PARAMETER;
    }
    endpoint = (PVAD_ENDPOINT)ExAllocatePool2(POOL_FLAG_NON_PAGED, sizeof(*endpoint), VAD_TAG);
    if (endpoint == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    endpoint->Refs = 1;        // the caller's, handed to the slot on success
    endpoint->Slot = VAD_NO_SLOT;
    endpoint->Kind = In->Kind;
    endpoint->State = VadLive;
    InitializeListHead(&endpoint->Link);

    status = VadCopyName(endpoint->Key, &In->Key);
    if (NT_SUCCESS(status)) {
        status = VadCopyName(endpoint->Name, &In->Name);
    }
    if (!NT_SUCCESS(status)) {
        goto fail;
    }
    VadInstanceFromKey(endpoint->Instance, endpoint->Key);

    if (g_Vad.Root == NULL) {
        status = STATUS_DEVICE_NOT_READY;
        goto fail;
    }
    status = VadInstanceInUse(endpoint->Instance);
    if (!NT_SUCCESS(status)) {
        goto fail;
    }

    // A number: a slot never used, else the one free for longest.
    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    for (i = 0; i < VAD_MAX_ENDPOINTS; i++) {
        VAD_SLOT *candidate = &g_Vad.Slots[i];
        if (candidate->Endpoint != NULL) {
            continue;
        }
        if (slot == VAD_NO_SLOT || candidate->FreedAt < g_Vad.Slots[slot].FreedAt) {
            slot = i;
        }
    }
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    if (slot == VAD_NO_SLOT) {
        status = STATUS_QUOTA_EXCEEDED;
        goto fail;
    }

    status = VadEndpointAllocateBlock(endpoint);
    if (NT_SUCCESS(status)) {
        status = VadEndpointCreateChild(endpoint);
    }
    if (!NT_SUCCESS(status)) {
        VadTrace("%ws: not created, %08lx\n", endpoint->Key, status);
        goto fail;
    }

    // The slot takes over the caller's reference. Should Windows have removed
    // the child already, its clean-up has run without a slot to mark, so the
    // slot becomes a record of a removed endpoint here.
    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    RtlZeroMemory(&g_Vad.Slots[slot], sizeof(VAD_SLOT));
    if (endpoint->State == VadGone) {
        g_Vad.Slots[slot].Removed = TRUE;
        g_Vad.Slots[slot].FreedAt = ++g_Vad.FreeOrder;
    } else {
        g_Vad.Slots[slot].Endpoint = endpoint;
        endpoint->Slot = slot;
    }
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    if (endpoint->Slot == VAD_NO_SLOT) {
        VadEndpointRelease(endpoint);
    }
    *Number = slot + 1;
    VadTrace("endpoint %lu created (%s)\n", slot + 1, In->Kind == VAD_KIND_RENDER ? "render" : "capture");
    return STATUS_SUCCESS;

fail:
    VadEndpointRelease(endpoint);
    return status;
}

// ---------------------------------------------------------------------------
// Removal
// ---------------------------------------------------------------------------

// Lock held. Asks Windows to remove the endpoint's child device. Windows
// completes it later, and the child device's clean-up records that. If the
// request cannot be made now (ACX refuses it, or the root device is stopped),
// the endpoint stays as it is with `RemoveWanted` set and is tried again.
static VOID
VadEndpointTryRemoval(_In_ PVAD_ENDPOINT Endpoint, _In_z_ PCSTR Why)
{
    WDFDEVICE child = NULL;
    NTSTATUS  status;
    KIRQL     irql;

    if (g_Vad.Root == NULL) {
        return;
    }
    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    if (Endpoint->State == VadLive && Endpoint->Child != NULL) {
        Endpoint->State = VadDeparting;
        child = Endpoint->Child;
        WdfObjectReference(child);
    }
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    if (child == NULL) {
        return;
    }

    status = AcxDeviceRemoveCircuitDevice(g_Vad.Root, child);
    VadTrace("%ws: removal started (%s), %08lx\n", Endpoint->Key, Why, status);
    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    if (NT_SUCCESS(status)) {
        if (Endpoint->Child == child) {
            Endpoint->Child = NULL;
        }
    } else if (Endpoint->State == VadDeparting) {
        // Not started: the child is still there, and so is the endpoint.
        Endpoint->State = VadLive;
    }
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    WdfObjectDereference(child);
}

// Lock held. The endpoint is to go: its owner loses the mapping now, and the
// child device's removal is started, or left to be tried again.
VOID
VadEndpointStartRemoval(_In_ PVAD_ENDPOINT Endpoint, _In_z_ PCSTR Why)
{
    VadEndpointUnmapUser(Endpoint);
    Endpoint->RemoveWanted = TRUE;
    VadEndpointTryRemoval(Endpoint, Why);
}

// Lock held. Every endpoint whose removal was asked for but has not started
// is tried again: called whenever the handle is opened or cleaned up, on
// Create and Remove all, and when the root device starts.
VOID
VadEndpointsRetryRemovals(VOID)
{
    PVAD_ENDPOINT again[2 * VAD_MAX_ENDPOINTS];
    ULONG         count = 0;
    PLIST_ENTRY   entry;
    KIRQL         irql;

    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    for (entry = g_Vad.Endpoints.Flink; entry != &g_Vad.Endpoints && count < ARRAYSIZE(again); entry = entry->Flink) {
        PVAD_ENDPOINT endpoint = CONTAINING_RECORD(entry, VAD_ENDPOINT, Link);
        // An endpoint of a closed handle is wanted gone whatever its flag says.
        if (endpoint->State == VadLive && (endpoint->RemoveWanted || endpoint->Slot == VAD_NO_SLOT) && endpoint->Child != NULL) {
            VadEndpointReference(endpoint);
            again[count++] = endpoint;
        }
    }
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    while (count != 0) {
        PVAD_ENDPOINT endpoint = again[--count];
        VadEndpointTryRemoval(endpoint, "retry");
        VadEndpointRelease(endpoint);
    }
}

// The root device is stopping or gone. If Windows removes the children with
// it, their clean-up ends the endpoints; if it only stops the root, they
// stay, and whatever was to be removed is removed when the root is back.
// Until then nothing is handed to ACX and nothing can be created.
VOID
VadEndpointsRootGone(VOID)
{
    KIRQL irql;

    WdfWaitLockAcquire(g_Vad.Lock, NULL);
    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    g_Vad.Root = NULL;
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    WdfWaitLockRelease(g_Vad.Lock);
}
