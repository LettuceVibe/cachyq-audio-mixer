# The virtual audio driver

`cachyqvad.sys`: an ACX driver for Windows 11 (chapter 70 §1), written from
Microsoft's documentation and the WDK's headers alone. No driver sample was
used; no file here carries a Microsoft Public License notice.

| Path | What |
|---|---|
| `cachyqvad/` | the driver: sources, INF, MSBuild project |
| `include/cachyqvad_contract.h` | generated from `crates/cachyq-vad-contract`; its `tests/header.rs` fails when this file is stale |
| `vm/` | scripts for the test VM: build, sign, install, and two test helpers |
| `spike/` | W2 step 1's throw-away driver and what it showed (`FINDINGS.md`) |

The test tool is `crates/cachyq-vadctl`.

## How it works

- **One root device**, `Root\cachyqvad`, an ACX device that shows nothing.
- **A control device**, `\\.\cachyqvad`, outside ACX, because a device ACX
  manages is never told when a handle to it is closed. It opens once; a
  second open gets a sharing violation. Its clean-up removes everything the
  handle made, however the owning process ended.
- **An endpoint** is a raw child device (`cachyqvad\Endpoint\<key>`,
  installed through the INF as class MEDIA) with one circuit. Windows lists
  it as "CachyQ (label)": the bridge pin's name is `CachyQ`, answered by the
  driver, and the label is the child's friendly name, which Windows reads at
  every creation. Render endpoints are line-out, capture ones microphones.
- **Its memory** is one section of six pages: a control page and a cyclic
  buffer of 2 560 frames. The driver maps and locks it; the owner gets a view
  of it, which the system removes when the owner's process ends. Its slot in
  the table, its child device, an open stream and that stream's packets each
  hold a reference.
- **A stream** is that cyclic buffer, and its position is the performance
  counter since it started. The driver does nothing while it runs.
- **A timer at every period boundary** watches the engine's frame counter:
  it counts a missed period, keeps a capture endpoint silent that the engine
  is not feeding, and starts free-running after three periods without
  movement.

## Building and testing, in the test VM

From the repository's root, in a shell with `CACHYQ_TEST_DRIVER=1`:

```
driver\vm\build.cmd                   cachyqvad.sys
driver\vm\package.cmd                 INF check, catalogue, test signature, trust
driver\vm\devcon.cmd install          the root device (update, remove, restart)
cargo build -p cachyq-vadctl
target\debug\cachyq-vadctl.exe check check-limit
cargo test -p cachyq-vadctl --test win_driver -- --ignored --test-threads=1
```

Take a snapshot before the first install and restore it afterwards.

**Someone must be logged on at the VM's desktop for every test with audio.**
With nobody logged on (the state after a snapshot is restored), a stream
opened from an SSH session runs and reports its position, but Windows passes
only silence through it, both ways, with any driver. `cachyq-vadctl` prints a
warning then, and the guarded tests refuse to start.

## Results, 2026-11-22

Test VM: Windows 11 Home 10.0.26300, test signing on, **Driver Verifier on
for `cachyqvad.sys`** with its standard checks (special pool, forced IRQL
checking, pool tracking, I/O verification, deadlock detection, DMA, security,
miscellaneous, DDI compliance, WDF verification).

| Row | What ran | Result |
|---|---|---|
| WIN-03, tool part | `cachyq-vadctl check` (52 checks) and `check-limit` | pass; 32 endpoints accepted, the 33rd refused |
| WIN-03, endpoints | names, kinds, times | "CachyQ (label)"; a settled key active after 670 to 900 ms, a key never created before within 3 s; a settled endpoint's removal complete in 55 to 300 ms, also with a stream running |
| WIN-04, driver side | guarded test: one key removed and created again under new names | same endpoint id every time; the new name is listed |
| WIN-05, driver side | `killtime.ps1`: `taskkill /F` on the owner while a program plays, three runs | not active after 82 to 131 ms; the player gets "device invalidated" within about 250 ms; no bug check |
| WIN-07, driver side | guarded test: the stand-in engine stops for 200 ms | the player keeps running; free-running count +1; the recorder gets 140 ms of silence (limit 220 ms), then the tone |
| WIN-08 | `cycle` 1 000 times, 50 ms apart, a player trying to reopen; and 150 times, 1.5 s apart, so that the player is attached at every removal | 1 000 of 1 000 and 150 of 150; no bug check, no verifier stop; the driver's pool use 0 before and 0 after |
| WIN-11, so far | everything above under Driver Verifier; `infverif /v /w` | no bug check, no verifier stop; the INF passes |
| WIN-21, driver part | search of `driver/` and the two crates for Microsoft Public License text | none |

Also seen:

- Removing the root device while the handle is open (no stream): the
  endpoints report "removed", a create is refused with "not ready"
  (Win32 21), the handle's other requests still answer, and after the handle
  closes the control device is gone. Installing the root again works without
  a reboot.
- Removing or restarting the root while a stream runs: Windows defers it to
  the next reboot; nothing breaks meanwhile.
- Windows removing or disabling an endpoint's device by itself
  (`pnputil /remove-device`, `/disable-device`) while the handle holds it:
  no bug check; the handle's requests keep answering.
- A second root device is refused (`STATUS_DEVICE_ALREADY_ATTACHED`).
- The stand-in engine reads the played tone at exactly 0.5 from the period
  behind the position, and a recorder gets a clean 1 kHz tone from what it
  writes one period ahead (largest step between samples 0.0652).

## Without Driver Verifier, and with memory integrity

- **Driver Verifier off** (same VM, a user logged on): the four guarded tests
  pass twice; after a kill of the owner no endpoint is active after 51 to
  69 ms; 200 remove-and-add cycles take 13 s.
- **Memory integrity on** (snapshot `tools-wdk-hvci`; virtualisation-based
  security running, the hypervisor-enforced code integrity service running,
  test signing on): **the driver loads and starts.** The control checks (52)
  and the endpoint limit pass. With memory integrity alone the times are as
  without it.
- **Memory integrity and Driver Verifier together** make this VM too slow for
  the timing limits: under load an endpoint took 11 to 28 s to become active
  and a removal more than 1 s. Nothing failed otherwise, and there was no bug
  check or verifier stop.
- **Audio with memory integrity on** (a user logged on, Driver Verifier off):
  it passes both ways. The stand-in engine read a played tone at exactly 0.5
  with no missed period, and the stall test (WIN-07's driver side) passed in
  full once. Its other runs, and WIN-04's, failed on time alone in this
  nested VM: a stream took a few tenths of a second longer to start (the
  player delivered 184 000 frames in 5.5 s where the test wants 240 000),
  an endpoint was still listed active more than 1 s after its removal, and
  after the 32-endpoint test a new endpoint needed more than 10 s. The real
  PC has to show these times with memory integrity on.

## Not shown yet

- The 24-hour soak (WIN-10) and every row that needs the engine: the full
  WIN-04 to WIN-07, WIN-06's hold-open cases, sign-out, a crash of the app.
- How close to the position Windows reads a capture buffer. The engine
  writes one period ahead until that is measured (W4).
- An exclusive-mode or small-period client. A stream that asks for anything
  but one buffer of 2 560 frames is refused.
- A second user session opening the control device.
