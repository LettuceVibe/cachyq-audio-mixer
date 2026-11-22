# W2 step 1: what the driver spike showed

Run on 2026-11-22 by the W2 session (Claude Fable 5.2) in the test VM
`cachyq-win11`: Windows 11 Home 10.0.26300, test signing on, Secure Boot off,
WDK 10.0.26100.6584 with Visual Studio 2022 Build Tools, ACX 1.1 on KMDF 1.33.
The spike is `spike.c` (driver) and `spiketool.cpp` (test tool) in this folder.
Neither ships. Driver Verifier was **not** on for these runs.

Sources: Microsoft's ACX, WDF and audio documentation pages and the WDK's
headers and build files. No driver sample was opened. Several documentation
pages print long fragments that come from Microsoft's samples (the reference
pages for `EVT_ACX_CIRCUIT_CREATE_STREAM`, `EVT_ACX_STREAM_ALLOCATE_RTPACKETS`
and `EVT_ACX_STREAM_FREE_RTPACKETS`, and "ACX streaming"); they were read as
documentation examples.

## Answers to the brief's five questions

### 1. Packets and format

- **A float-only pin gives no usable endpoint.** With one data range of
  48 kHz, stereo, 32-bit IEEE float on the host pin, Windows wrote an endpoint
  record but left it "not present" for good. Microsoft's "Audio Endpoint
  Builder Algorithm" page says why: an endpoint is active only when a path
  leads to a host pin "that supports pulse code modulation (PCM)".
- **32-bit integer PCM works** (48 kHz, stereo, 32 valid bits). The endpoint
  goes active, and the audio engine's shared mix format on it is 32-bit float
  at 48 kHz, so Windows converts. This is chapter 70 §1.6's fallback.
- **The Windows audio engine asks for one packet, not two.** For a shared-mode
  stream (default and raw processing modes, render and capture alike) the
  driver's `EvtAcxStreamAllocateRtPackets` was called with
  `PacketCount = 1, PacketSize = 20480` bytes: **2 560 frames, 53.3 ms, five
  pages**. That is ACX's timer-driven mode. It was the same:
  - with `AcxStreamInitSetAcxRtStreamSupportsNotifications` called;
  - with `DEVPKEY_KsAudio_PacketSize_Constraints2` set on the circuit's audio
    interface (10 ms minimum, 3 840 bytes maximum, 10 ms for the raw and
    default modes), on an old endpoint and on a key never created before.
  The driver cannot choose two packets of 480 frames; the client does.
- The endpoint reports a default device period of 10 ms and a minimum of 3 ms
  to WASAPI clients in every run.
- Not tried: an exclusive-mode client, and a client that asks for a small
  shared period. Either may ask for two packets or another size.

### 2. Where the control interface hangs

- **Not on the root device.** The root device must be an ACX device (it is the
  parent passed to `AcxDeviceAddCircuitDevice`). On an ACX device the driver's
  `EvtDeviceFileCreate` is called, but its `EvtFileCleanup` and `EvtFileClose`
  are **never** called, whichever of `WdfDeviceInitSetFileObjectConfig` and
  `AcxDeviceInitInitialize` comes first. A handle opened on the root's device
  interface therefore stays "open" for ever from the driver's side.
- **A control device object works** (`WdfControlDeviceInitAllocate`, named
  `\Device\cachyqvad` with the link `\DosDevices\cachyqvad`, opened as
  `\\.\cachyqvad`). Create, clean-up and close all arrive. The driver's own
  count refuses a second open with `STATUS_SHARING_VIOLATION` (Win32 error 32).
  The root device deletes the control device in its clean-up callback.
- A control device object has no device interface, so the GUID of UNKNOWN 6
  has nothing to name. One was generated all the same and is in `spike.c`:
  `{0992665F-A2EC-4133-AC37-CF296EC58278}`.

### 3. Mapping teardown when the owner is killed

- The block is non-paged pool, page-aligned, described by one MDL, and mapped
  with `MmMapLockedPagesSpecifyCache(UserMode, …, MdlMappingNoExecute)`.
- `taskkill /F` on the owner while a program played into the endpoint: the
  control handle's clean-up ran **in the killed process's own context at
  passive level**, so `MmUnmapLockedPages` could be called directly. The
  endpoint was removed, the player got `AUDCLNT_E_DEVICE_INVALIDATED` and did
  not hang, and there was no bug check.
- The order seen: clean-up → unmap → stream paused and released → child's
  release-hardware → `AcxDeviceRemoveCircuitDevice` → control close → stream
  object clean-up → `EvtAcxStreamFreeRtPackets` → child device clean-up.
  So the stream's packets are freed **after** the removal has been asked for,
  and the block needs its own reference for an open stream (chapter 70 §1.3).
- A section view was not needed and was not tried.

### 4. Endpoint id when a key is created again (UNKNOWN 7)

- **The same.** `cachyq.strip.1` kept endpoint id
  `{0.0.0.00000000}.{788ea94b-d328-4d0e-8d31-804d3247bf7d}` through more than
  ten creations, two driver updates and one reboot (after the crash below).
- What gives it: the child node's instance id is the key
  (`cachyqvad\Endpoint\1&2a215b38&0&cachyq.strip.1`) and the circuit's name is
  fixed (`Render` or `Capture`). The reference string is the circuit name, not
  the key; the key lives in the instance id.

### 5. What Windows keeps of a removed child node

- The child device node stays as a "Disconnected" node, one per key ever
  created, and comes back when the key is created again.
- One endpoint record per key stays in the "not present" state. Their number
  grew with the number of distinct keys, not with the number of runs.

## Other things the real driver must take from this

- **The child node must be installed through the INF** to give an endpoint.
  As a bare raw device (class "Unknown") ACX registered every audio interface
  and the filter answered KS requests correctly, yet Windows made no endpoint.
  With an INF entry for `cachyqvad\Endpoint` (class MEDIA, the `KS.Registration`
  and `WDMAUDIO.Registration` sections, a null service) it did. Windows
  restarts the child once while it installs it the first time: release
  hardware, then prepare hardware again.
- **Times.** A key created before: active after 734 to 797 ms. A key never
  created before, once the INF was in the driver store: about 750 to 800 ms
  too. The create request itself returns in 1.5 to 4 ms. Removal: "not
  present" well inside 1.5 s (not measured more finely).
- **`EvtAcxStreamFreeRtPackets` runs after the stream object's own clean-up
  callback.** The spike's first version cleared its endpoint pointer in the
  clean-up callback and read it in the free callback: bug check 0x1E
  (access violation) in `SpikeEvtFreeRtPackets`, the only crash of the spike.
  It is not called at all for a stream that never allocated packets.
- **Names** (second round, after the owner asked for "CachyQ <strip name>").
  Windows shows an endpoint as "NAME (DEVICE)".
  - NAME is the bridge pin's name. The driver can answer it itself, per
    endpoint, from a circuit request-preprocess callback on
    `KSPROPSETID_Pin` / `KSPROPERTY_PIN_NAME`. (A property item on the pin for
    the same property makes `AcxPinCreate` fail with invalid-parameter.)
  - For a pin of category `KSNODETYPE_SPEAKER` or `KSNODETYPE_DESKTOP_SPEAKER`
    Windows ignores that and shows "Speakers", as its endpoint-builder page
    says. With `KSNODETYPE_HEADPHONES`, `KSNODETYPE_LINE_CONNECTOR` or
    `KSNODETYPE_SPDIF_INTERFACE` the render endpoint shows the driver's name:
    "CachyQ Music (…)". `KSNODETYPE_OUTPUT_UNDEFINED` gave a disabled
    endpoint. A microphone pin shows the driver's name: "CachyQ B7 (…)".
  - **NAME is stored once.** Creating an existing key again with another name
    left the old NAME in place ("CachyQ Hh" stayed after a create as
    "CachyQ Renamed"). So a rename by recreating does not reach NAME.
  - DEVICE is the child node's friendly name
    (`WdfDeviceAssignProperty` with `DEVPKEY_Device_FriendlyName` in prepare
    hardware). It **is** read again at every creation. When two nodes have the
    same text Windows numbers them ("2- CachyQ Virtual Audio Mixer"); with a
    different text per node it does not.
  - `DEVPKEY_DeviceInterface_FriendlyName` on the audio interface changed
    nothing.
- **The audio engine opens and closes a stream on each new endpoint by itself**
  (once per processing mode) before any program uses it, without allocating
  packets. "Streams opened" will count those.
- The INF passes `infverif /v /w`.
- The WDK has no project property for ACX: the project adds
  `$(DDK_INC_PATH)acx\km\1.1` and `acxstub.lib` by hand, plus `ksguid.lib` for
  a C driver.

## Round two: one cyclic buffer, position from the clock

After the owner's answers of 2026-11-22 the spike was changed: a stream that
asks for one packet of 20 480 bytes gets the endpoint's own block (a control
page, then five pages of cyclic buffer); the reported position is only
`(counter now - counter at Run) x 48 000 / frequency`; and the driver runs **no
timer and never calls `AcxRtStreamNotifyPacketComplete`**. Names follow the
owner's choice: pin name `CachyQ`, child friendly name the label, render
endpoints as line-out.

- **It streams.** A shared-mode player delivered 48 000 frames a second for
  10 s with no error, and a recorder received 48 000 frames a second, with no
  per-period work in the driver at all. Windows asked for the position about
  once per 10 ms (1 003 times in 10 s).
- **Names.** A new key appears as "CachyQ (System)", active after 984 ms the
  first time.
- **Render: Windows writes ahead of the position.** Its first write starts
  about 480 frames ahead of the position it has just read (slots 536 and 545
  in two runs, with the position near 56 and 65), then it adds 480 frames
  every 10 ms. In steady state the end of a write is about 960 to 1 100
  frames ahead of the position and its start about 480 to 620. Once, in 20 s,
  a write was seen starting only 46 frames ahead (the VM's audio engine woke
  late). So **the frames behind the position are complete**, as on hardware,
  and the frames ahead of it are not promised. A mixer that reads the period
  that has just passed is safe; reading ahead of the position is not.
- **Capture: not measured.** The attempt (a writer in the test tool that
  fills one period at a chosen delay, a recorder that looks for phase jumps
  in a 1 kHz tone) gave no usable figure: with ordinary sleeps the writer
  overslept by Windows' 15 ms timer, and spinning at high priority starved
  the VM (the writer was up to 1 400 frames late). Windows also runs its own
  processing on the capture stream (a counting signal came back changed, and
  the level was about 0.85 of what was written), so only gain-proof signals
  can be compared. How far behind the position Windows reads a capture
  buffer has to be measured with the engine's real audio thread
  (multimedia class scheduler, the W3 clock) and the test recorder, in W4.
  Until then the safe rule is hardware's: **every frame behind the position
  must already be written**, which means the mixer writes one period ahead.
- `certutil -addstore TrustedPublisher` silently did nothing when it was
  chained after another `certutil` command on one line; run it on its own.

## What the spike did not cover

Driver Verifier and memory integrity; the period timer aligned to the shared
epoch; free-running; more than three endpoints at once; removing an endpoint
1 000 times; a second user session opening `\\.\cachyqvad`; sign-out; a crash
of the owner rather than a kill.
