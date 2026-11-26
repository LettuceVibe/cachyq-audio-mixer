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
  every creation. Render endpoints are line-out and capture ones line-in:
  both pins are line connectors. A microphone pin would get Windows' own
  noise suppression in default mode (see "No Windows processing" below).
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

## After the independent review (W7)

The review is `driver/REVIEW-W7.md` on branch `w7-review`: 16 findings and
four points it could not judge by reading. What was done about each, and
what the runs it named showed (test VM, Driver Verifier on, a user logged on):

| # | Finding | Now |
|---|---|---|
| 1 | The timer used the section view's pageable address at dispatch level | **Fixed.** The driver works on the block through the non-paged system mapping of the locked pages; the view's address is only what the descriptors are built from. The run the review names (emptying the system working set) was not done: it needs a Sysinternals tool that is not in the VM |
| 2 | Any interactive user can open the control device | Not changed: it is what chapter 70 §1.3 says. The owner's decision |
| 3 | A removal that fails to start was never tried again | **Fixed.** The endpoint keeps its child and a "removal wanted" mark, and is tried again at every open, clean-up, Create and Remove all, and when the root device starts. A stopped root no longer makes the driver forget its children |
| 4 | Clean-up follows the last handle, not the process | Not changed in the driver. A rule for the engine: open the handle non-inheritable and never duplicate it |
| 5 | A stream's position carried on across a stop | **Fixed:** a stop (release-hardware) resets the position; only a pause keeps it. Run: a tone, 75 s with no client, a tone again, read back at 0.5 with no missed period. Windows closed the idle stream and opened a new one |
| 6 | Only one stream shape is accepted while a 3 ms period is advertised | Run: the endpoint offers shared periods of 480 frames only (default, fundamental, least and most), and a client asking for the least gets a working stream. **An exclusive-mode open is refused ("not supported"), and the attempt ends the shared streams running on that endpoint: a player beside it got "device invalidated".** Not fixed; see below |
| 7 | Wide-string traces in the timer | **Fixed:** the timer traces the endpoint's number |
| 8 | A process reference leaked when the root went while a block was mapped | **Fixed:** the last release drops it. The owner's view is left to its process, which may still be using it |
| 9 | A far epoch made the timer spin | **Fixed:** Hello refuses an epoch more than an hour from now, and the timer's wait is computed without the overflow. (Since W4-1, below: more than an hour *ahead*, or below zero) |
| 10 | A Hello racing the handle's clean-up left the driver greeted | **Fixed:** the open is judged and ended under the lock. Run: 300 tries, Create on the next handle refused every time |
| 11 | Two callbacks assumed passive level | **Fixed:** the control device asks for passive-level callbacks; a stream's clean-up callback frees nothing any more (the endpoint's reference goes with the stream's packets, at passive level) |
| 12 | A stall was counted per tick | **Fixed:** one judgement per boundary number |
| 13 | The running flag belonged to no stream | **Fixed:** only the stream that set it clears it |
| 14 | The owner's view is unmapped by address alone | Not changed: it can only harm the process that does it |
| 15 | Reinstalling the root while an old handle is open fails | Not changed: the installer asks the app to quit first |
| 16 | A second Hello silently kept the first epoch; a half-made circuit was left behind | **Fixed:** such a Hello is refused unless its epoch is the same; the circuit is deleted. The timer still runs from Hello to close, as chapter 70 §1.6 says |

Could not judge by reading:

1. **The pin-name request's buffer: safe.** Sent from user mode with an
   answer buffer that has no access and with one that is read-only, on both
   pins of a render and a capture filter, under Driver Verifier: refused each
   time, no bug check. The bridge pin answers "CachyQ" into a good buffer.
2. A removed child's device node: 300 more remove-and-add cycles, clean.
3. **Sleep and hibernation: not run.** For the real PC.
4. A child that fails after it was reported to Plug and Play: not run.

After the fixes: `check` and `check-limit` 61 of 61 twice, the four guarded
tests twice, 300 cycles, the root removed while two blocks were mapped and
installed again, the kill test (not active after 148 to 164 ms); the driver's
pool use 0 afterwards, no bug check, no verifier stop.

**The driver as merged on 2026-11-25** (`main` b9e484e, with two more fixes
after W7's second look: a repeated Hello with the same epoch is answered
however old the epoch is, and a capture stream starts running on a buffer of
silence), built from `main` and run in the test VM with a user logged on:

| What ran | Without Driver Verifier | With Driver Verifier |
|---|---|---|
| `check`, `check-limit`, `check-hello-race` | 62 of 62 | 62 of 62 |
| The guarded tests | 4 of 4, twice | 5 of 5 (with the exclusive-mode test), and 4 of 4 twice before it was written |
| The pin-name probe | | 9 of 9 |
| A recorder started after the stand-in engine stopped | pure silence (peak 0.0), no old tone | |
| `cycle` 1 000 times 50 ms apart, then 100 times 1.5 s apart, a player reattaching | | 1 000 of 1 000 in 79 s and 100 of 100; pool use 0 afterwards; no bug check |
| The kill test, three runs | | not active after 62 to 139 ms |

Afterwards the driver was taken out with `driver\vm\uninstall.ps1` (40 child
nodes, the root node, the package and the test certificate), leaving no
device, package, certificate or service key.

**Exclusive mode (chapter 70 UNKNOWN 12, owner decision 2026-11-25):** no
documented way was found for a driver to declare an endpoint shared-only, so
the refusal stands as a known limit. The guarded test
`win_03_an_exclusive_mode_open_is_refused_and_nothing_breaks` holds the
driver's part: the open is refused, the endpoint stays, shared playback works
afterwards.

**An old epoch is answered (W7's finding W4-1, owner decision 2026-11-25;
built and run, but the old epoch itself not shown yet).** An engine that has run for more than an hour sends
its first epoch again when the root device has come back (chapter 70 §2.1),
on a table its old handle's clean-up has emptied. Hello refused that as "more
than an hour from now", and the virtual strips stayed offline until the app
was restarted. Now Hello refuses only an epoch below zero or more than an
hour ahead; any other past one is taken. The timer needs no more than that:
an old epoch makes the boundary number large and nothing else. `check` sends
the counter's first tick (answered) and an epoch of -1 (refused) in place of
"two hours back", so it counts one check more. On a machine up for less than
an hour `check` says so, because the first tick is not an old epoch there.

Run in the test VM on 2026-11-25, built from `w7-review-fixes` (8c66db8):

| What ran | Result |
|---|---|
| The driver's build, the INF check, the package | no error or warning; `infverif` 0 |
| The test tool's build | compiles |
| `check`, `check-limit`, `check-hello-race`, Driver Verifier off | 63 of 63 |
| The same with Driver Verifier on (standard checks and WDF verification) | 63 of 63; no bug check, no dump |

**Not shown yet: an epoch more than an hour old being answered.** Both runs
were made within minutes of a restart (a snapshot before the install, then
the restart Driver Verifier needs), so the first tick was a young epoch and
the unchanged driver would have answered it too. The run that waited for an
hour of uptime was cut short when another session restored a snapshot. Still
to do, on a VM left alone for about 75 minutes: `check` with the machine up
for more than an hour, under Driver Verifier; and once with the unchanged
driver from `main`, where the first-tick check must fail.

Snapshot `w7-before-epoch-fix` (shut off, before the install) was left in
place: it is the only snapshot that holds the tools W6 put on the disk.

**No Windows processing on the capture endpoints (owner decision
2026-11-26, WIN-32's driver side).** Windows 11 attaches its "Voice Clarity"
effect pack to a microphone endpoint whose driver brings no effects: noise
suppression that a program cannot switch off, in default mode. A 1 kHz tone
at 0.5 from the stand-in engine was recorded at 0.002 in default mode and at
0.5 in raw mode. Microsoft documents no way for a driver to refuse it.
Declaring raw mode alone changed nothing. With the capture pin a line
connector, Windows lists no effect and both recordings are at 0.5, so that is
what the driver does. The capture circuit is also named `LineIn`, not
`Capture`: a key that once had a microphone endpoint got no endpoint on its
first creation as a line connector under the old name. On a machine that ran
an earlier build each capture endpoint therefore has a new id once.

Run in the test VM on 2026-11-26 (Windows 11 build 26300, a user logged on,
Driver Verifier off):

| What ran | Result |
|---|---|
| `effects` on CachyQ (Stream Mic) and CachyQ (Aux) | none listed |
| `rec-after … 4000 1500`, default mode and `CACHYQ_VADCTL_RAW=capture`, both endpoints | peak 0.5000 and largest step 0.0653 in both modes |
| `check`, `check-limit`, `check-hello-race` | 63 of 63 |
| The guarded tests, with `win_32_a_default_mode_recorder_gets_the_engines_samples_unchanged` | 6 of 6; the new one fails on the microphone build |

Not shown: the same on a released Windows 11 build and on the real PC, and
WIN-32 with the real engine.

**Open after the review (as first written):** exclusive mode. A program that tries it on a
CachyQ endpoint fails, and knocks the other programs' streams on that
endpoint off (they have to reopen). Either the endpoints have to tell Windows
that they do not allow exclusive mode, or the driver has to serve the stream
Windows asks for then, which the frozen contract does not describe.

## Not shown yet

- The 24-hour soak (WIN-10) and every row that needs the engine: the full
  WIN-04 to WIN-07, WIN-06's hold-open cases, sign-out, a crash of the app.
- How close to the position Windows reads a capture buffer. The engine
  writes one period ahead until that is measured (W4).
- An exclusive-mode or small-period client. A stream that asks for anything
  but one buffer of 2 560 frames is refused.
- A second user session opening the control device.
