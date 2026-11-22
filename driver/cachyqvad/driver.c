// The driver object and the root device.

#include "vad.h"

VAD_GLOBALS g_Vad;

static EVT_WDF_DEVICE_PREPARE_HARDWARE VadEvtRootPrepareHardware;
static NTSTATUS
VadEvtRootPrepareHardware(_In_ WDFDEVICE Device, _In_ WDFCMRESLIST Raw, _In_ WDFCMRESLIST Translated)
{
    KIRQL irql;

    UNREFERENCED_PARAMETER(Raw);
    UNREFERENCED_PARAMETER(Translated);
    WdfWaitLockAcquire(g_Vad.Lock, NULL);
    KeAcquireSpinLock(&g_Vad.TableLock, &irql);
    g_Vad.Root = Device;
    KeReleaseSpinLock(&g_Vad.TableLock, irql);
    // Whatever was to be removed while the root was stopped goes now.
    VadEndpointsRetryRemovals();
    WdfWaitLockRelease(g_Vad.Lock);
    return STATUS_SUCCESS;
}

// The root is stopping or going. Its child devices go with it, so from here
// on no endpoint may be handed to ACX again, and none can be created.
static EVT_WDF_DEVICE_RELEASE_HARDWARE VadEvtRootReleaseHardware;
static NTSTATUS
VadEvtRootReleaseHardware(_In_ WDFDEVICE Device, _In_ WDFCMRESLIST Translated)
{
    UNREFERENCED_PARAMETER(Device);
    UNREFERENCED_PARAMETER(Translated);
    VadTrace("the root device is released\n");
    VadEndpointsRootGone();
    return STATUS_SUCCESS;
}

static EVT_WDF_OBJECT_CONTEXT_CLEANUP VadEvtRootCleanup;
static VOID
VadEvtRootCleanup(_In_ WDFOBJECT Object)
{
    UNREFERENCED_PARAMETER(Object);
    VadEndpointsRootGone();
    VadControlRootGone();
}

static EVT_WDF_DRIVER_DEVICE_ADD VadEvtDeviceAdd;
static NTSTATUS
VadEvtDeviceAdd(_In_ WDFDRIVER Driver, _Inout_ PWDFDEVICE_INIT DeviceInit)
{
    ACX_DEVICEINIT_CONFIG        acxInit;
    ACX_DEVICE_CONFIG            acxConfig;
    WDF_PNPPOWER_EVENT_CALLBACKS pnp;
    WDF_OBJECT_ATTRIBUTES        attributes;
    WDFDEVICE                    device;
    NTSTATUS                     status;

    // One root device only: the control device and the table are the driver's.
    if (g_Vad.Control != NULL) {
        return STATUS_DEVICE_ALREADY_ATTACHED;
    }

    ACX_DEVICEINIT_CONFIG_INIT(&acxInit);
    status = AcxDeviceInitInitialize(DeviceInit, &acxInit);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    WDF_PNPPOWER_EVENT_CALLBACKS_INIT(&pnp);
    pnp.EvtDevicePrepareHardware = VadEvtRootPrepareHardware;
    pnp.EvtDeviceReleaseHardware = VadEvtRootReleaseHardware;
    WdfDeviceInitSetPnpPowerEventCallbacks(DeviceInit, &pnp);

    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    attributes.EvtCleanupCallback = VadEvtRootCleanup;
    status = WdfDeviceCreate(&DeviceInit, &attributes, &device);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    ACX_DEVICE_CONFIG_INIT(&acxConfig);
    status = AcxDeviceInitialize(device, &acxConfig);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    // An ACX device is never told when a handle to it is closed, and the
    // lifetime rule rests on exactly that, so the control handle gets a
    // device object of its own.
    status = VadControlCreate(Driver);
    VadTrace("root device added, control device %08lx\n", status);
    return status;
}

DRIVER_INITIALIZE DriverEntry;
NTSTATUS
DriverEntry(_In_ PDRIVER_OBJECT DriverObject, _In_ PUNICODE_STRING RegistryPath)
{
    WDF_DRIVER_CONFIG     config;
    WDF_OBJECT_ATTRIBUTES attributes;
    ACX_DRIVER_CONFIG     acxConfig;
    WDFDRIVER             driver;
    NTSTATUS              status;

    RtlZeroMemory(&g_Vad, sizeof(g_Vad));
    KeInitializeSpinLock(&g_Vad.TableLock);
    InitializeListHead(&g_Vad.Endpoints);

    WDF_DRIVER_CONFIG_INIT(&config, VadEvtDeviceAdd);
    status = WdfDriverCreate(DriverObject, RegistryPath, WDF_NO_OBJECT_ATTRIBUTES, &config, &driver);
    if (!NT_SUCCESS(status)) {
        return status;
    }
    WDF_OBJECT_ATTRIBUTES_INIT(&attributes);
    attributes.ParentObject = driver;
    status = WdfWaitLockCreate(&attributes, &g_Vad.Lock);
    if (!NT_SUCCESS(status)) {
        return status;
    }
    ACX_DRIVER_CONFIG_INIT(&acxConfig);
    return AcxDriverInitialize(driver, &acxConfig);
}
