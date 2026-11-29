# CachyQ on a real Windows PC: the manual checklist (GATE-W4)

This is the list of checks only a real Windows 11 PC can run. Gate GATE-W4 of
`spec/90-acceptance.md` §9.4 passes when every row below passes, except the
ones marked **waiting**. You can work through it alone, in the order given.
Each row says what to do, what you should see, and what to save as evidence.

Bring the evidence folder back (section 1.4). A session then reads it and
reports each row as passed, failed or waiting.

Sources: spec chapter 70 §3, §5.3 and decision 4, chapter 90 §8 and §9, and
the items the W2 to W7 sessions left for the real PC. Only Windows tools are
used here: Settings, Sound settings, Device Manager, Task Manager, Command
Prompt, PowerShell, System Information (`msinfo32`), the app's log file and
the test tool `cachyq-vadctl`.

---

## Part 1. Before you start: the test-signed install

### 1.1 Which machine: use the second PC, not a dual boot

The driver runs in the Windows kernel. If it has a fault, the whole machine
crashes (a blue screen), along with everything else running on it. On a dual boot, that would be your
main desktop. A spare PC can crash without costing you anything, so **use the
second PC** (spec 70 decision 4). Use a dual boot only if the second PC
can't be used at all.

### 1.2 What test signing does to the machine: read this first

Windows loads only kernel drivers signed by Microsoft. CachyQ's driver is
signed with a home-made **test certificate** (the release signing is not
decided yet, spec 70 UNKNOWN 2). For Windows to accept that, the machine needs
three changes:

1. **Secure Boot off** (in the PC's firmware setup). Test signing has no
   effect while Secure Boot is on.
2. **Test signing on** (`bcdedit /set testsigning on`, then a restart).
3. **The test certificate trusted** in the machine's *Trusted Root* and
   *Trusted Publishers* stores.

What this does to the machine:

- Windows shows **"Test Mode"** with the build number in the bottom-right
  corner of the desktop for as long as test signing is on.
- **Some games' anti-cheat software refuses to run** on a machine with test
  signing on or Secure Boot off. Expect some multiplayer games not to start
  on this PC until you undo the changes (section 1.8).
- **BitLocker / device encryption:** if the PC's drive is encrypted, turning Secure Boot off makes
  Windows ask for the **BitLocker recovery key** at the next start. Before
  you change anything, find the key at your Microsoft account's recovery-key
  page, or run `manage-bde -protectors -get C:` in an administrator Command Prompt
  and write the numerical password down. Alternatively, suspend BitLocker for
  two restarts: `manage-bde -protectors -disable C: -RebootCount 2`.

### 1.3 What you need

From the build: on the build VM, `make handover-windows` collects everything
into one folder, `build\windows\handover\`. Ask the coordinator session to
run it and put the folder on a USB stick. Copy the folder to the PC; it
holds:

| File | What it is |
|---|---|
| `CachyQ Virtual Audio Mixer_<version>_x64-setup.exe` | the installer, with the test-signed driver inside |
| `cachyq-test.cer` | the test certificate the driver package is signed with. Windows must trust it before the install (section 1.6, step 2). |
| `cachyq-vadctl.exe` | the driver test tool (a release build); not part of the installer. Copy it to `C:\cachyq-tools\` (section 1.5). |
| `cachyq-debug\` | a **debug** build of the app, for the test switches only: WIN-05's crash, WIN-07's stall and Part 3's capture lead. They take effect only in a debug build with `CACHYQ_TEST_DRIVER=1` set. It holds `cachyq-audio-mixer.exe`, `cachyq-audio-mixer-policy.exe` and `clap\lsp-plugins.clap`. Copy the whole folder to `C:\cachyq-debug\`. The installer carries no debug build. |
| `cachyq-soak\` | an **optimised** build of the app that keeps the test switches, for WIN-10's 24-hour soak only. The debug build above is too slow for a whole day's audio. It holds `cachyq-audio-mixer.exe`, `cachyq-audio-mixer-policy.exe` and `clap\lsp-plugins.clap`. Copy the whole folder to `C:\cachyq-soak\`. |
| `windows-soak.ps1` | the soak script (WIN-10). Copy it to `C:\cachyq-tools\`, beside `cachyq-vadctl.exe`. |
| `windows-manual-checklist.md` | this checklist |
| `README.txt` | what each file is, and the **SHA-256** of every file in the folder |

Before you use them, check that the copies arrived whole. In PowerShell, in
the folder, run `Get-FileHash <file>` for each file `README.txt` lists, and
compare the hash with the one in `README.txt` (letter case doesn't matter).
If one differs, don't use it; ask for a new copy.

Hardware: a **mono USB microphone**, a **headset** (USB or analogue) besides
the speakers, a **loopback cable** (an audio cable from a line or headphone
output back into a line or mic input, on the same sound card if possible), and a
**Bluetooth headset** if you have one.

### 1.4 Where to keep evidence

- Make a folder `C:\cachyq-evidence\` and in it one folder per row
  (`WIN-03`, `WIN-04`, …). Save every screenshot and text file into the row's
  folder.
- Screenshots: **Win+Shift+S**, then paste into Paint and save, or use the
  Snipping Tool's save button. Screen recordings (for the 2 s timings):
  Snipping Tool → the video camera button (or **Win+Shift+R**).
- **The app's log** is
  `%LOCALAPPDATA%\cachyq-audio-mixer\logs\cachyq-audio-mixer.log` (paste
  that into Explorer's address bar). Each launch starts a new file, and the
  older ones are renamed `.1.log` … `.4.log`, so **copy the log into the
  row's folder before you start the app again**. For more detail, start the
  app from a Command Prompt after `set RUST_LOG=debug`.
- **The settings folder** is `%APPDATA%\cachyq-audio-mixer\` (profiles in
  `profiles\`, the backup copy `profile-backup.toml`).
- At the end, zip `C:\cachyq-evidence\` and bring it back.

### 1.5 Setting up the test tool

Copy `cachyq-vadctl.exe` to `C:\cachyq-tools\`. It works only in a Command
Prompt where the test switch is set:

```bat
cd C:\cachyq-tools
set CACHYQ_TEST_DRIVER=1
cachyq-vadctl list
```

`list` prints every audio endpoint Windows knows, in every state (active,
disabled, unplugged, not present), with its id and name. CachyQ's endpoints
are named like `CachyQ (System)`. To save the output into a row's folder, add
`> C:\cachyq-evidence\WIN-03\before.txt` to the command. If the tool reports a
missing DLL, note it and tell the coordinator.

The other steps of the tool are used in the rows below: `wait-active NAME MS`,
`wait-inactive NAME MS` (NAME matches any endpoint whose name contains it),
`play NAME MS` (a 1 kHz tone at half scale), `rec NAME MS` (records and
reports the peak, the longest run of exact zeros and the largest sample
step), `rec-after NAME MS SKIP` (the same, measuring only what arrives after
the first SKIP ms), `play-hz NAME MS HZ` (a tone of any pitch), `effects NAME`
(the processing Windows lists for the endpoint), `latency OUT IN N GAP`
(WIN-09 part 2), and `check`, `check-limit`, `check-hello-race` (the driver's
own checks, run only while the app is **not** running).

**Recording mode.** The tool records in Windows' default mode, as most
programs do. CachyQ's capture endpoints are **line-in** endpoints (driver
fix 412ceea), so Windows applies no processing to them, and default mode
records exactly what raw mode does. WIN-32 checks that. `set
CACHYQ_VADCTL_RAW=capture` makes the tool's recorder open in raw mode
instead; `=1` makes both sides raw, and `=render` only the player. Use it
only where a row says so, and clear it afterwards with `set
CACHYQ_VADCTL_RAW=`.

**New endpoint ids once.** On a PC that ran a CachyQ test build from before
412ceea, the two capture endpoints (B1 `CachyQ (Stream Mic)` and B2 `CachyQ
(Aux)`) get **new endpoint ids** the first time the new build creates them,
and their old ids stay listed as *not present*. That happens once, and it is
expected. From then on the ids stay the same (WIN-04). A program that had
chosen the old Stream Mic in its own settings must be pointed at it again.

### 1.6 Install order, with WIN-22's first half on the way

Keep **memory integrity on** throughout (GATE-W4 runs WIN-03 to WIN-05 with
it on). Do these steps in order.

1. **Check the starting state**, then save a screenshot of each item to
   `WIN-22\`:
   - `msinfo32` → System Summary: *Secure Boot State* **On**;
     *Virtualization-based security Services Running* lists **Hypervisor
     enforced Code Integrity**.
   - Windows Security → Device security → Core isolation details →
     **Memory integrity On**. If it is off, turn it on and restart.
   - In an administrator Command Prompt, run `bcdedit /enum {current}`. The
     output has no `testsigning Yes` line.
2. **Trust the certificate.** In an administrator Command Prompt, in the
   folder that holds `cachyq-test.cer`:
   ```bat
   certutil -addstore Root cachyq-test.cer
   certutil -addstore TrustedPublisher cachyq-test.cer
   certutil -store TrustedPublisher | findstr "CachyQ Test Driver Signing"
   ```
   The last command must print the certificate's name. The Trusted Publishers
   store sometimes ignores the certificate for a few seconds after it was
   added; if nothing prints, run the second command again.
   Do this **before** the installer runs, and with the `cachyq-test.cer` that
   came with **this** installer: every build makes its own certificate, so one
   from an earlier hand-over does not match (the thumbprint is in `README.txt`).
   Without it the installer's driver step fails with error 0x800B0109, and a
   silent run ends with exit code 3.
3. **Install CachyQ** (double-click the installer). Note any message it shows.
4. **WIN-22, test-signed build without test signing.** See row WIN-22
   (part 2), steps A1 to A4. Do them now, before step 5.
5. **Turn Secure Boot off.** Go to Settings → System → Recovery → Advanced
   startup → **Restart now**, then Troubleshoot → Advanced options → **UEFI
   Firmware Settings** → Restart. In the firmware, find Secure Boot (often
   under *Boot* or *Security*), set it to **Disabled**, then save and exit.
   Each firmware is different. If you can't find the setting, note the PC's
   make and model.
6. **Turn test signing on.** In an administrator Command Prompt, run
   `bcdedit /set testsigning on`, then restart. (If it says the value is
   protected by Secure Boot policy, Secure Boot is still on.)
7. **Check:** "Test Mode" shows at the bottom right of the desktop. In
   `msinfo32`, *Secure Boot State* is **Off** and memory integrity is still
   running. Save screenshots to `WIN-22\`.
8. **Device Manager** (Win+X → Device Manager). Turn on View → *Show hidden
   devices*, then find the **CachyQ** root device (look under *Sound, video
   and game controllers*, *Software devices* and *System devices*). Open it.
   Its status should say *This device is working properly*. Save a
   screenshot.

### 1.7 Running a build from the coordinator later

For a fixed build, quit CachyQ from its tray menu and run the new installer
over the old one. The installer waits until the app has quit and does not
close it for you.

### 1.8 Undoing it all afterwards

1. Uninstall CachyQ from Settings → Apps.
2. In an administrator Command Prompt, run `bcdedit /set testsigning off`,
   then restart.
3. Remove the certificate from both stores. Run `certmgr.msc`, open *Trusted
   Root Certification Authorities* and *Trusted Publishers*, and delete
   *CachyQ Test Driver Signing* from each.
4. Turn Secure Boot back on in the firmware.

---

## Part 2. The rows

Before each row: make sure a user is logged on at the PC itself, not over
Remote Desktop or SSH. Windows passes only silence through a stream started
from outside a desktop session.

The **starter layout** is what the app makes with an empty settings folder:
virtual strips System, Music and Chat, and buses B1 "Stream Mic" and B2 "Aux".
"Strip 1" in the spec's reference chain means the **first virtual strip**,
System.

A **reference chain** (spec 90 §9.2) is: strip 1 routed to **B1 only**, gate,
compressor and EQ off, strip volume 0 dB, B1's limiter off and B1 at 0 dB.

### WIN-22 · Signed install `waiting` for its release half

**Part 1: the release-signed build — WAITING.** It needs the owner's release-signing decision
(spec 70 UNKNOWN 2). This part is **waiting, not failed**. Skip it.

**Part 2: the test-signed build** (done during section 1.6).

| Step | What to look for | Evidence |
|---|---|---|
| A1. After the install, with Secure Boot **on** and test signing **off**, open Device Manager (with *Show hidden devices* on) and find the CachyQ root device. | It shows a yellow warning. Its status is **Code 52**: Windows cannot verify the driver's digital signature. | Screenshot of the device's General tab. |
| A2. Start CachyQ from the Start menu entry **CachyQ**. | **One** notification: "The CachyQ Virtual Audio Mixer audio driver is not running. Reinstall CachyQ Virtual Audio Mixer." The window says it is connecting, with a retry count. | Screenshot. |
| A3. Wait without touching anything. | The app **quits by itself at about 75 s** after it started. The notification does not come back. | The log, copied as `WIN-22\no-testsigning.log`. It shows the start retries and the reason, "opening the driver". |
| A4. In Sound settings (Settings → System → Sound), look at the output and input lists. | No `CachyQ (…)` device. | Screenshot. |
| B1. Steps 5 to 8 of section 1.6, then start CachyQ. | It works as WIN-03 says (the row below): the starter layout's five endpoints appear. "Test Mode" shows, and memory integrity is on. | The screenshots of 1.6 step 7 and 8, and WIN-03's evidence. |

Spec 90 WIN-22 (as of spec 0a8aebc): the steps without test signing run with
Secure Boot and memory integrity on, and the driver must not load (Code 52).
The step with test signing needs Secure Boot off (§5.3), with memory
integrity still on. The release-signed half, once it comes, runs with Secure
Boot **on**.

### WIN-03 · Endpoints appear and go, memory integrity on

Memory integrity is **on** for this row (GATE-W4, WIN-11, spec 70 UNKNOWN 13).
Time limits are judged on this PC.

| Step | What to look for | Evidence |
|---|---|---|
| 1. Restart the PC. Don't start CachyQ (if autostart is on, quit it from the tray). In the tool console, run `cachyq-vadctl list`. | **No** `CachyQ (…)` endpoint in any state (active, disabled or unplugged). Device Manager with *Show hidden devices*: no CachyQ child device that is **present** (greyed-out ones are not present, and those are fine). | `list > WIN-03\before.txt`, Device Manager screenshot. |
| 2. Note whether CachyQ has ever run on this PC. In the tool console, run `cachyq-vadctl wait-active "CachyQ (Stream Mic)" 15000`. Then, within a second, start CachyQ from the Start menu. | The tool reports the time it waited. Your reaction time is included, so this is an upper bound. The limit is **1 s** after the mixer shows, or **10 s** on the very first run on this PC. Note which case applies. | The tool's output, and the log as `WIN-03\start.log`. |
| 3. Run `cachyq-vadctl list` again, and open Sound settings. | Exactly **3 active render** endpoints, `CachyQ (System)`, `CachyQ (Music)` and `CachyQ (Chat)`, and **2 active capture** endpoints, `CachyQ (Stream Mic)` and `CachyQ (Aux)`. None for a hardware strip or A bus. In the Sound control panel (Sound settings → *More sound settings*), the outputs are shown as line-out and the inputs as **line-in** (not microphones; since 412ceea). | `list > WIN-03\running.txt`, screenshots of both tabs. |
| 4. Add a virtual strip once to learn the name the app gives a new one, then remove it. Now start `cachyq-vadctl wait-active "CachyQ (<that name>)" 15000` and add a strip again. Do the same for a bus pair, with the new B bus's name. | Each appears within **1 s** (10 s for a name never used on this PC before). Each is one new child device under the CachyQ root in Device Manager (View → *Devices by connection*). | The tool's output, and a Device Manager screenshot. |
| 5. Start `cachyq-vadctl wait-inactive "CachyQ (<that strip's name>)" 5000`, then remove the strip. | It is no longer active within **1 s**. | The tool's output. |
| 6. Quit CachyQ from its tray menu. In the tool console, run `cachyq-vadctl check check-limit check-hello-race > WIN-03\checks.txt`. Run it once within an hour of a restart, and once after the PC has been up for **more than an hour** (that run exercises an old epoch, which the VM never showed). | Each step ends with all checks passed (the summary line). The 33rd endpoint is refused, and everything is gone afterwards. | `checks.txt`, `checks-after-1h.txt`. |
| 7. Start CachyQ, then run `cachyq-vadctl playx "CachyQ (System)" 2000` while something plays into System (for example `cachyq-vadctl play "CachyQ (System)" 10000` in a second console). | The exclusive open is refused. The app does not crash. The other player may be told "device invalidated" (0x88890004): that is a known limit, spec 70 UNKNOWN 12. | Both consoles' output. |

### WIN-04 · Same endpoint ids across a rename and restarts, memory integrity on

| Step | What to look for | Evidence |
|---|---|---|
| 1. CachyQ running. In a second console, run `cachyq-vadctl play "CachyQ (Music)" 60000`. Then `cachyq-vadctl list > WIN-04\a.txt`. | The player runs. | `a.txt` |
| 2. In the app, rename Music to **Tunes**. Right away, run `cachyq-vadctl wait-active "CachyQ (Tunes)" 3000`, then `list > WIN-04\b.txt`. | It's listed as `CachyQ (Tunes)` within **1 s**, with the **same id** as Music in `a.txt`. The player is either still running or playing again within 2 s; restart it on `CachyQ (Tunes)` if it ended. | `b.txt`, the player's output. |
| 3. Quit and start CachyQ 10 times. After each start, run `list >> WIN-04\restarts.txt`. | Every CachyQ endpoint keeps its id across the restarts. (If this PC ran a build from before 412ceea, B1's and B2's ids change **once**, at the first start of the new build, as section 1.5 says. Count from the second start.) The number of CachyQ entries in the **not present** state does not grow from the first restart to the tenth. | `restarts.txt` |

### WIN-05 · Every exit removes the endpoints, memory integrity on

Use the starter layout, with something playing on System: run
`cachyq-vadctl play "CachyQ (System)" 600000` in its own console. Before each
exit, note the modification times of the files in
`%APPDATA%\cachyq-audio-mixer\profiles\` and of `profile-backup.toml`.

| Exit | How | What to look for | Evidence |
|---|---|---|---|
| Tray Quit | Tray icon → Quit. Then at once run `cachyq-vadctl wait-inactive CachyQ 1000`. | None active within **1 s**. The profile and its backup have new times. | Tool output, `dir` of the folder. |
| Ctrl-C | Start the app from a console: `"C:\Program Files\CachyQ Virtual Audio Mixer\cachyq-audio-mixer.exe"`. Press Ctrl-C in that console, then run `wait-inactive` in the tool console. | As for Quit; saved. | Same. |
| Sign out | Start menu → your account → Sign out. Sign back in, and run `cachyq-vadctl list`. | No CachyQ endpoint active. Saved (the file times are from the sign-out). | `list` output, `dir` output. |
| `taskkill /F` | In the tool console, run `taskkill /F /IM cachyq-audio-mixer.exe & cachyq-vadctl wait-inactive CachyQ 1000`. | None active within **1 s**. **Nothing** saved (file times unchanged). | Tool output, `dir` output. |
| End task | Task Manager → CachyQ → End task. Then run `wait-inactive` at once. | As for `taskkill /F`. | Same. |
| A crash | Use the **debug build** (`C:\cachyq-debug\`). Quit the installed app from the tray. Note the profile file times. In a Command Prompt, run `set CACHYQ_TEST_DRIVER=1` and `set CACHYQ_TEST_ABORT_AFTER_MS=20000`. Then run `start "" /wait C:\cachyq-debug\cachyq-audio-mixer.exe`. When it returns, run `echo exit %errorlevel%` on its own line. Start the test player on `CachyQ (System)` as soon as the endpoints appear. Once the app is gone, run `cachyq-vadctl wait-inactive CachyQ 1000` at once in the tool console. | The log shows `CACHYQ_TEST_ABORT_AFTER_MS: the engine will end the whole process 20000 ms after it starts running (a test switch)`. If that line is missing, the switch didn't take effect and the run doesn't count. About 20 s after the mixer shows, the process ends by itself. The exit code is **-1073740791** (0xC0000409). No CachyQ endpoint is active within **1 s**. **Nothing** is saved (file times unchanged). Windows may show a "stopped working" dialog; close it. | Tool output, the `exit` line, the log, `dir` output. |

Every time: the test player reports its device gone (`ended_with`
0x88890004) and doesn't hang. No blue screen happens.

### WIN-07 · A stalled audio thread (extra: not in GATE-W4, worth running here)

This uses the **debug build** (`C:\cachyq-debug\`) and the reference chain.

| Step | What to look for | Evidence |
|---|---|---|
| 1. Quit the installed app. In a Command Prompt, run `set CACHYQ_TEST_DRIVER=1` and `set CACHYQ_TEST_STALL_AFTER_MS=30000`, then start `C:\cachyq-debug\cachyq-audio-mixer.exe`. Set up the reference chain if needed. | The log shows `CACHYQ_TEST_STALL_AFTER_MS: the audio thread will stand still for 200 ms, 30000 ms after the engine starts running (a test switch)`. | The log. |
| 2. Before 30 s are up: in console 1 run `cachyq-vadctl play "CachyQ (System)" 40000`, and in console 2 run `cachyq-vadctl rec "CachyQ (Stream Mic)" 35000`. | The player runs to the end with no `ended_with`, so it saw no error. The recorder's `longest_silence` is at most **10 560 frames** at 48 kHz (200 ms + 2 periods), and it is more than 0, so the gap was really there. After the stall the tone comes back. | Both outputs. |
| 3. Read the log around the 30 s mark. | One `endpoint cachyq.strip.2: the driver started free-running 1 time(s)` (the System strip). There may also be a line that the audio thread woke more than a period late. Nothing else breaks. | The log, as `WIN-07\stall.log`. |

### WIN-28 · The driver's root device disabled and enabled (extra: not in GATE-W4, worth running here)

This uses the installed app with the starter layout. Run it **twice**: once
within a few minutes of starting the app, and once with the app started
**more than an hour** before the disable.

| Step | What to look for | Evidence |
|---|---|---|
| 1. Before the disable: copy the open profile's file from `%APPDATA%\cachyq-audio-mixer\profiles\` to `WIN-28\before\`, and note its modification time (`dir` shows it). Run `cachyq-vadctl list > WIN-28\ids-before.txt`. Start `cachyq-vadctl play "CachyQ (System)" 120000` in a second console, then stop it again with Ctrl-C, so that **no stream runs on the driver** when you disable it (spec 90 WIN-28). Close any other program that plays into a CachyQ device. | | The copied file, `ids-before.txt`, the `dir` output. |
| 2. In Device Manager, right-click the CachyQ root device → **Disable device** → Yes. | Every virtual strip and B bus goes **offline** in the app. A player started on `CachyQ (System)` now is told its device is gone. No crash. The device's status says it is disabled, **not** problem 31 or "not working properly". The log shows `the driver's root device went: its control handle is closed until the device starts again` (spec 70 §2.1). | Screenshot of the app and of Device Manager; the log. |
| 3. Right-click it → **Enable device**. Start a stopwatch. | The log shows `the driver's root device started again: opening its control device anew`. Within **3 s**, every virtual strip and B bus is **online** again. `cachyq-vadctl list > WIN-28\ids-after.txt` shows the same endpoint ids as `ids-before.txt`. `cachyq-vadctl play "CachyQ (System)" 5000` plays. | `ids-after.txt`, the player's output, the log (`WIN-28\run1.log`, `run2.log`). |
| 4. Compare the profile file with the copy from step 1: in PowerShell, run `Get-FileHash` on each and `(Get-Item <file>).LastWriteTime` on the live one. | The **contents and the modification time are unchanged**: nothing was saved because of the disable or the enable. | The two hashes and the time. |

If step 3 fails only in the run started an hour earlier, note that: the old
epoch at Hello was the case that failed before (spec 70 §1.5).

### WIN-09 · Levels and latency (both parts)

**Part 1: levels through the driver.** Set up the reference chain.

| Step | What to look for | Evidence |
|---|---|---|
| 1. Console 1: `cachyq-vadctl play "CachyQ (System)" 20000`. Console 2, a second later: `cachyq-vadctl rec "CachyQ (Stream Mic)" 10000`. | The recorder's peak is 0.5 (−6.02 dBFS) ±1.5 dB, meaning between 0.42 and 0.59. Its `longest_silence` is small (no gap), and its `largest_step` is at most 0.07. In the app, the System and B1 meters show a peak of about −6 and an RMS of about −9 dBFS. | Both outputs, and a screenshot of the meters. |
| 2. Engine-inside latency (960 frames at most). | **Not measurable by hand.** It is covered by the engine test against the fake driver (480 frames) and W4's runs. If the coordinator provides a test build with the measurement, run it here. | |

**Part 2: through real hardware.** Connect the loopback cable from output O
to input I. Run `cachyq-vadctl list` to get their names as Windows gives
them; below they're `<O>` and `<I>`. Turn I's level to where a 1 ms impulse
at half scale arrives clearly but not clipped. Make sure nothing else plays
or records on O or I. The tool counts "stray loud moments" and warns if it
hears anything else.

`latency OUT IN N GAP` plays N impulses of 1 ms at half scale, GAP ms apart,
into OUT, and times when each one arrives at IN. It prints each impulse's
time, then a summary line: *from the write average … ms, largest … ms; from
the play-out average … ms, largest … ms; … frames queued ahead*.

Both runs below record the PC's own input I in raw mode, so that any
processing Windows applies to that input (a microphone jack may get voice
processing) doesn't smear the impulses. It's the same in both runs, so the
difference is still the mixer's.

| Step | What to look for | Evidence |
|---|---|---|
| 1. **The hardware alone (the baseline).** Make sure the app doesn't route anything to O and has no strip on I, or quit it. In the tool console, run `set CACHYQ_VADCTL_RAW=capture`, then `cachyq-vadctl latency "<O>" "<I>" 20 500 > WIN-09\baseline.txt`. | All 20 impulses arrive, with no strays. This is Windows' own render and capture buffering plus the cable and converters. | `baseline.txt` |
| 2. **Through the mixer.** Start the app. Route the System strip **only** to an A bus on O. Don't put a hardware strip on I, or route one to nothing, so there's no feedback loop. Set gate, compressor, EQ and the limiter off, and keep strip and bus at 0 dB. In the same console, run `cachyq-vadctl latency "CachyQ (System)" "<I>" 20 500 > WIN-09\mixer.txt`. | All 20 arrive, with no strays. **The delay the mixer adds** is mixer.txt's *from the play-out* average minus baseline.txt's. The limit is the render device's queued periods plus **40 ms**, on average over the 20 (spec 90 WIN-09; Windows' own buffering is in both runs and cancels out). Note the **largest** of the 20 too. | `mixer.txt` |
| 3. From the log, copy the `playing to …` line for O. | It gives O's rate and period (`period_frames`). The engine keeps **two** of O's periods queued. That count is recorded for the one-or-two-periods decision (spec 70 §2.3). | `WIN-09\loopback.log` |
| 4. Repeat steps 1 and 2 with `GAP` 1000 if any impulse was lost, and once with the PC busy. | The same within a few ms. | `baseline-2.txt`, `mixer-2.txt` |

### WIN-32 · A default-mode recording of a B bus is the engine's own audio

Most programs that record a B bus (a chat program, a streaming program,
Sound Recorder) open it in Windows' default mode. Until 412ceea, Windows ran
its "Voice Clarity" noise suppression on CachyQ's capture endpoints in that
mode, and a tone arrived about 30 dB down. The driver now makes them line-in
endpoints, which Windows leaves alone. This row checks that on this PC; the
VM ran an Insider build of Windows 11, so note this PC's Windows version
(`winver`). The pass mark is spec 90 WIN-32's (spec 20d0b2b). WIN-32 is in
**GATE-W2** (the VM) and **GATE-W4** (this PC).

Use the reference chain, then the same with System routed to **B2 only**.
Keep `CACHYQ_VADCTL_RAW` cleared (`set CACHYQ_VADCTL_RAW=`) except where a
step sets it.

| Step | What to look for | Evidence |
|---|---|---|
| 1. Run `cachyq-vadctl effects "CachyQ (Stream Mic)" effects "CachyQ (Aux)" > WIN-32\effects.txt`. | For both: `none listed`, or every effect listed as **off**. Device Manager shows no *Voice Clarity* device attached to them. Also note what `effects "<your USB mic>"` lists, for comparison only; it doesn't count. | `effects.txt` |
| 2. **Tone, default mode.** Console 1: `cachyq-vadctl play "CachyQ (System)" 15000`. Console 2, a second later: `cachyq-vadctl rec-after "CachyQ (Stream Mic)" 10000 500 > WIN-32\b1-tone-default.txt`. | Note the peak and `largest_step`. | the file |
| 3. **Tone, raw mode.** In console 2, `set CACHYQ_VADCTL_RAW=capture`, repeat step 2 into `b1-tone-raw.txt`, then `set CACHYQ_VADCTL_RAW=`. | The default peak is within **±0.1 dB** of the raw peak (a ratio from 0.9886 to 1.0116; at 0.5000 raw, 0.4943 to 0.5058). Both are 0.5 (±0.1 dB), and `largest_step` is about the same in both, at most 0.07. | the file |
| 4. **Impulse, default mode.** `cachyq-vadctl latency "CachyQ (System)" "CachyQ (Stream Mic)" 20 500 1 > WIN-32\b1-impulse-default.txt` (the last `1` makes each impulse a single sample). | All 20 arrive. The *loudest sample recorded* is 0.5 (±0.1 dB: 0.4943 to 0.5058). | the file |
| 5. **Impulse, raw mode.** `set CACHYQ_VADCTL_RAW=capture`, repeat step 4 into `b1-impulse-raw.txt`, then `set CACHYQ_VADCTL_RAW=`. | The default run's *from the write* average is within **48 frames** (1 ms at the endpoints' 48 kHz) of the raw run's, either way. In the VM, before the fix, it was about 31 ms later. | the file |
| 6. Route System to **B2 only**, and repeat steps 2 to 5 on `CachyQ (Aux)` (files `b2-…`). | As for B1. | the files |
| 7. Optional: record B1 with *Sound Recorder* for 10 s while the tone plays, and listen. | A steady, clean tone, not a faint or pumping one. | the recording |

### WIN-16 · Hardware devices, memory integrity on

| Step | What to look for | Evidence |
|---|---|---|
| 1. Put the mono USB mic on a hardware strip routed to B1. Speak. | B1's two meter bars move **equally**. Run `cachyq-vadctl rec "CachyQ (Stream Mic)" 5000` while speaking: the peak is clearly above 0. Recording B1 with Sound Recorder gives the voice on both channels (this is also X-03). | Screenshot of the meters, the tool output, the WAV. |
| 2. Set the headset to **44.1 kHz** (Sound settings → the headset → *Output settings* → Format, 2 channels 16 bit 44100 Hz) and put it on A2. Play music into a virtual strip routed to A2, for **10 minutes**. | The pitch is right. There are no clicks or dropouts. The log has no `playback to … ran dry` line for the headset after the first second. | The log, `WIN-16\headset.log`. |
| 3. Unplug the headset, wait 5 s, and plug it back in. | A2 goes **offline**, then comes back **with sound** by itself. | The log lines, screenshots. |
| 4. In an administrator Command Prompt, run `net stop audiosrv` (answer **Y** if it asks to stop dependent services). Wait 10 s, run `cachyq-vadctl list`, then run `net start audiosrv`. | While the service is stopped, every hardware strip and A bus shows offline, and the CachyQ endpoints are **still listed**. After the start, everything is back. The engine is **not restarted**: the log shows no second `driver contract` line. | `list` output, the log, screenshots. |

**Also on this PC: the hardware items W3 left**

| Item | Steps | What to look for | Evidence |
|---|---|---|---|
| **Capture-start underrun** (W3: about 200 ms on the VM's emulated card, 1.5 to 3 s on a busy VM; the owner left it for this PC) | Start CachyQ with the mic on a hardware strip. Look in the log for `capture from <mic>: the ring ran dry N time(s)`. Quit, start, and repeat **10 times**, once with the PC idle and once while something else is busy (for example, a game launcher updating). Also switch a hardware strip's device to the mic 5 times while the app runs. | Does `ran dry` appear? How many times, and how long after the `capturing from <mic>` line (compare the timestamps)? None means real hardware doesn't do it. | All logs, in `capture-start\`. Write a short table: start number, count, seconds after open. |
| **A device silent after sleep** (W3 finding 6) | With audio playing through a hardware A bus and the mic on a strip: Start → Power → **Sleep**. Wake it after a minute. | Within about 2 s of waking, sound comes back on the speakers and the mic meter moves, with no action from you. The log may show `the stream on … ended:` and then a new `playing to` / `capturing from` line. | The log, `sleep\`. |
| **A slow Bluetooth open** (W3 finding 5) | Pair the Bluetooth headset. Play music into another A bus on the speakers, then switch an A bus to the Bluetooth headset. | The app does **not** freeze. The Bluetooth bus shows offline at first and goes online once Windows has opened it. The speakers' music does not stutter while that happens. | The log, a screen recording. |

### WIN-10 · The 24-hour soak, with Driver Verifier on (GATE-W4, the binding run)

Spec 90 WIN-10 (spec b6ef732) runs the soak on the VM **and once on this
PC**, each time in one run with Driver Verifier on. This PC's run is the one
that counts, and here it holds **as written**: no late block, no missed
period and no glitch is allowed. The VM's excuses (a host vCPU wait, a
stall-probe line showing every thread late, the 15-minute wait after the VM
starts) don't apply here. The script still waits until the PC has been up
15 minutes (`-BootMinutes`, 15 by default). On this PC the wait isn't
required, so `-BootMinutes 0` is allowed, but keep the default: a late block
in the first minutes after the restart would still fail the row. The stall probe runs alongside the soak, but only
to **explain** a failure, never to excuse one. It takes a little over a day, so
start it when the PC can be left alone. A blue screen during the run is a
real finding: Driver Verifier stops the machine when it catches the driver
doing something wrong.

**What it uses from the hand-over folder** (section 1.3)

- **`C:\cachyq-tools\windows-soak.ps1`**, the soak script, beside
  `cachyq-vadctl.exe`.
- **`C:\cachyq-soak\cachyq-audio-mixer.exe`**, the soak build. Below it is
  `<APP>`. Only this build runs the soak: it's fast enough for a day of
  audio, and it has the soak switch (`CACHYQ_TEST_SOAK_EVERY_S`). Don't use
  the installed app or `cachyq-debug\` for it.

**Before the run**

1. **Turn Driver Verifier on for the driver.** In an administrator Command
   Prompt, run `verifier /standard /driver cachyqvad.sys`, then restart. After
   the restart, run `verifier /querysettings > C:\cachyq-evidence\WIN-10\verifier.txt`.
   It must list `cachyqvad.sys` with the standard checks, **Force IRQL
   checking** among them (spec 90 WIN-10 asks for it by name). Spec 70 §1.9's
   pool tracking, deadlock detection and I/O verification are among them too.
2. **Keep the PC awake for 25 hours.** Settings → System → Power → *Screen
   and sleep*: set sleep to **Never** (the screen may turn off). Settings →
   Windows Update → **Pause updates** for a week, so no restart comes in the
   middle. Plug a laptop in.
3. **Quit the installed CachyQ** from its tray menu, and turn its autostart
   off for now. The soak's app needs the driver's control handle to itself.
4. **Make the soak layout, by hand, in its own test folder.** In a Command Prompt, run:
   ```bat
   set CACHYQ_TEST_DRIVER=1
   set CACHYQ_CONFIG_DIR=C:\cachyq-audio-mixer-test.soak
   <APP>
   ```
   The folder name must contain `cachyq-audio-mixer-test.`, or the app
   ignores it and logs why. In that app, starting from the starter layout:
   - **add two virtual strips**. The second new one is the 440 Hz strip, and
     its endpoint name is `<STRIP2>`, for example `CachyQ (Virtual 5)`. Keep
     B1 and B2;
   - **System**: routed to **B1 only**, with gate, compressor and EQ off, at
     0 dB, not muted;
   - **`<STRIP2>`**: routed to **A1 only**, with gate, compressor and EQ off,
     at 0 dB, not muted;
   - **every other strip**: not routed to B1;
   - **B1**: limiter off, 0 dB, not muted.

   Wait 10 s, so the layout is saved, then quit from the tray.
5. **A short trial first (15 minutes).** In a PowerShell window **run as
   administrator**, at the PC itself (not Remote Desktop), with your user
   logged on, run:
   ```powershell
   cd C:\cachyq-tools
   powershell -ExecutionPolicy Bypass -File .\windows-soak.ps1 -App "<APP>" -Vadctl C:\cachyq-tools\cachyq-vadctl.exe -ConfigDir C:\cachyq-audio-mixer-test.soak -Strip1 "CachyQ (System)" -Strip2 "<STRIP2>" -Recorder "CachyQ (Stream Mic)" -Out C:\cachyq-evidence\WIN-10\trial -Hours 0.25 -WindowMinutes 5 -CycleSeconds 60
   ```
   It first prints how long the PC has been up. Within 15 minutes of a
   restart it says `waiting … min` and waits; that's expected. Then it prints
   `stall probe: … in …\stall-probe.txt` and
   `endpoints: …` with three ids, and then a `sample at …`
   line, a `window shown` line and a `window hidden` line every 5 minutes.
   At the end it prints `quit: the app left through its exit path …`, then
   `engine: …` with the engine's stop line (*the audio thread ran …*),
   `recorder: …`, `players: …`, a closing `stall probe: N line(s) …` (it
   can take a few minutes to come, since the probe runs on a little past the
   quit) and `done`. If it stops
   with `no active … endpoint named …`, a name is wrong: check it with
   `cachyq-vadctl list`. Copy the app's logs folder to `WIN-10\trial\`.

**The run**

6. Run the same command **without** the last three options (`-Hours`,
   `-WindowMinutes`, `-CycleSeconds`), and with `-Out
   C:\cachyq-evidence\WIN-10\run`. It runs for 24 h, adds, renames and removes
   a strip every 10 minutes, and shows and hides the mixer window once an
   hour by itself.
7. **During the run:**
   - **Don't close any window.** That includes the PowerShell window, the
     mixer window when the script shows it (the script hides it again a
     minute later), and any console. Closing the app's hidden console ends
     the app.
   - Don't quit CachyQ, sign out, switch user, restart, or let the PC sleep.
   - Don't use the CachyQ devices for anything else, and don't open Sound
     settings' device pages. Leaving the PC idle is best. If you have to use
     it, keep it light and write down when.
   - If a blue screen happens, write down the stop code, and after the
     restart collect the dumps as Part 3 says.

**After the run**

8. Copy the whole `%LOCALAPPDATA%\cachyq-audio-mixer\logs\` folder to
   `WIN-10\run\logs\` **before** you start any CachyQ again, because the next
   start renames the log. The run's folder already holds `soak.log`,
   `soak.csv`, `recorder.txt`, `player1.txt`, `player2.txt`, the three
   event files `recorder-events.txt`, `player1-events.txt` and
   `player2-events.txt`, and `stall-probe.txt`. Bring them all back, even if
   they're empty.
9. In an administrator Command Prompt, run `verifier /query >
   C:\cachyq-evidence\WIN-10\verifier-after.txt`. Then turn Driver Verifier
   off with `verifier /reset` and restart. Turn sleep, updates and CachyQ's
   autostart back to how you had them.

**What to look for** (spec 90 WIN-10). A session reads these from the files;
you only need to bring them back.

| Where | Pass when |
|---|---|
| `recorder.txt` | `largest_step` ≤ **0.1** and `longest_silence` < **48** frames. A glitch the recorder or a player reports as its own fault at the same moment (an empty player buffer, a packet after lost frames, in their own output) doesn't count. Anything else does. |
| `player1.txt`, `player2.txt` | They ran to the end. Any fault they report has its time, so it can be matched with the recording. |
| `recorder-events.txt`, `player1-events.txt`, `player2-events.txt` | One line for **every** glitch (`glitch`) and every fault of the tool's own stream (`own fault`), with its time, as it happened. The reports above keep only the first 50 of each, so these files are what the glitch rule is judged from. Each `glitch` line in `recorder-events.txt` must have an `own fault` at the same moment in one of the three files; any other glitch counts. Empty files mean none of either. |
| The app's log | No `the driver started free-running`, no `period(s) missed`, no `the audio thread woke more than a period late`. It also holds the engine's stop line, which the script copies into `soak.log`. |
| `soak.csv` | At 24 h, the app's private memory and handle count are within **5 %** of their 1 h values, and the driver's non-paged pool figure is the same, ± one page (4 096 bytes). |
| `soak.log` | A `window shown` / `window hidden` pair every hour, and no `the app ended during the soak` line. Near the end, `quit: the app left through its exit path`, then **`engine: … the audio thread ran …`**: the stop line, whose figures (the latest wake-up, the wake-ups later than half a period, the longest work) are reported. If it says instead `quit: … it was killed (Stop-Process), so its log has no stop line`, or `engine: no stop line`, the run ended by force. The audio figures still count, but **report it**: the stop line's numbers are missing, and the app didn't quit within 30 s. |
| `stall-probe.txt` | **It explains, never excuses.** The probe's lines show how late each of its Pro Audio threads (one kept on each processor, one free) was woken. If anything above fails, these lines help find out why, for example when every thread was late in the same second. But on this PC a late block, missed period or glitch fails the row **whatever the probe shows**. Bring the file back even if the run passed. |
| The machine | No blue screen, and no Driver Verifier stop. |

### WIN-19 · The shell on the real PC

Do the whole row at **100 %**, **150 %**, **200 %** and **300 %** scaling
(Settings → System → Display → Scale). Sign out and back in if the app looks
blurry. 300 % appears only on a high-resolution screen; if it isn't offered,
note that. Write down, for every step that fails, the scale and what you saw.
These were already passed on the VM at 100 %: the tray menu, close-to-tray,
the Explorer restart, the resize grips, maximise and restore, the move by the
top bar, the second launch, `--minimized`, `taskkill`, the stuck-engine restart.
Repeat them here quickly anyway.

**Tray**

| Step | What to look for |
|---|---|
| 1. Hover over the tray icon. Left-click it, then right-click it. | The tooltip says "CachyQ Virtual Audio Mixer". Both clicks open a two-item menu: Show mixer, Quit. (The `^` flyout closes when the pointer moves; drag the icon onto the taskbar first.) |
| 2. Task Manager → Windows Explorer → Restart. | The icon is back **within 2 s** of the taskbar coming back. |

**Icon colours**: the tray icon *and* the window's taskbar button. Change the
taskbar's theme at Settings → Personalization → Colors → *Choose your mode*
(Light or Dark; with *Custom*, it is *Choose your default Windows mode*). Set
MAIN APP in the app's Colors panel (gear → Colors). Do all eight cells:

| MAIN APP | Light taskbar | Dark taskbar |
|---|---|---|
| stock (RESET; `#3B3D3C`) | black | white |
| `#29C878` | green | green |
| `#FFFFFF` | black | white |
| `#000000` | black | white |

| Step | What to look for | Evidence |
|---|---|---|
| 3. Switch the theme with Snipping Tool recording the taskbar. Then change MAIN APP. | Both icons redraw **within 2 s** of the switch or the change. The 2 s is judged here, not on the VM. | The recordings. The log's `app icon: …` lines carry the times. |
| 4. Look at the icons at each scale. | Solid and sharp, with no faint glow. Clearly visible on both taskbars. | Zoomed screenshots (Win+Shift+S). |

**Window**

| Step | What to look for |
|---|---|
| 5. Close the window; run the app again; run it with `--minimized` while it runs; quit, then start it with `--minimized`; run `taskkill /IM cachyq-audio-mixer.exe` (no `/F`). | Close hides it to the tray. The second run shows the window, with one process in Task Manager. `--minimized` while running does nothing, and from cold it gives the tray icon only. `taskkill` hides the window to the tray. |
| 6. Look at the window's outline. | There is no Windows border or shadow around the transparent margin. |
| 7. Resize from all four corners and four sides: from rest, and with the pointer **already moving** as you press. Five tries each. | Every grip resizes on every try. |
| 8. Drag by the top bar. Maximise with the button, then restore. | The window moves. Maximised, there is no margin. Restored, it is **808 × 428**, not the size it had before. |
| 9. **Snapping**: Win+Left, Win+Right, then each **quarter** (Win+Left then Win+Up / Win+Down; Win+Right then Win+Up / Win+Down, including the **right-hand quarters**). Then a third from Snap Layouts (hover the maximise button). Drag away to un-snap. Then drag the window flush against a screen edge **without** snapping. | A snapped window has **no margin on any edge**. Un-snapping brings the margin back. The window that was only dragged flush keeps its margin. With a second monitor at another scale, repeat once there. |
| 10. **Knob turn**: drag any knob (gain or a dial). | The pointer hides and stays put while the turn follows the mouse. The turn doesn't stop at the screen edge, only at the knob's end. The pointer comes back where it was pressed. Esc cancels the turn (X-12). |
| 11. Quit from the tray. | The process ends, and the icon goes at once, leaving no ghost icon. |

Evidence: one note per scale (`WIN-19\100.txt` …) listing each step as
pass or fail with what you saw, plus screenshots of any failure and the log
of each scale's run.

### WIN-21 · Shipped files: the part this PC checks

The import tables, the notices file and the licence allow-list are read on
the build machine by a session (they need `dumpbin` from the build tools).
This PC checks **what the running app loads**:

| Step | What to look for | Evidence |
|---|---|---|
| 1. With CachyQ running, in PowerShell: `(Get-Process cachyq-audio-mixer).Modules \| Select-Object ModuleName, FileName \| Out-File C:\cachyq-evidence\WIN-21\modules.txt` | Every module is under `C:\Windows\…`, or is the app's own file under `C:\Program Files\CachyQ Virtual Audio Mixer\` (`lsp-plugins.clap` from `clap\`). WebView2's files are under its own Program Files folder. There is **no** `vcruntime140*.dll`, `msvcp140*.dll` or `ucrtbased.dll` from outside `C:\Windows`, and no GPL library. | `modules.txt` |
| 2. Open `C:\Program Files\CachyQ Virtual Audio Mixer\`. | `LICENSE`, `THIRD-PARTY-NOTICES.md`, the LGPL text and the source offer for the LSP bundle are there, next to `clap\lsp-plugins.clap`. | `dir /s > WIN-21\files.txt` |

### WIN-03 to WIN-05 with memory integrity on (WIN-11, UNKNOWN 13)

These are the three rows above. Their times, run with memory integrity on, are what
UNKNOWN 13 asks for. On the VM they were too slow. Write the measured times
in the results table at the end.

---

## Part 3. The driver's open items (`driver/README.md`, W7)

| Item | Steps | What to look for | Evidence |
|---|---|---|---|
| **Memory integrity timing** (UNKNOWN 13) | Covered by WIN-03 to WIN-05 above. Also run `cachyq-vadctl play "CachyQ (System)" 5000` with the reference chain and `rec` on Stream Mic. | The player delivers about 240 000 frames in 5 s (the `frames` value). On the VM it was 184 000 in 5.5 s, a late start. | Tool output. |
| **Sleep** | The app running, a tone playing into System and recorded from Stream Mic (`play … 300000`, `rec … 300000`). Sleep, wait 1 min, wake. | No blue screen. The CachyQ endpoints are still active (`list`). The players either kept going or were told the device went and can open it again. The app's strips are online. | `list`, tool output, the log. |
| **Hibernate** | In an administrator prompt, run `powercfg /hibernate on`. Then Start → Power → Hibernate (or `shutdown /h`). Power on. | As for sleep. | Same. |
| **Emptying the working set** (W7 finding 1, fixed but never run) | **Optional; your call.** It needs Sysinternals **RAMMap**, a Microsoft download from learn.microsoft.com (Sysinternals → RAMMap), and nothing else. With the reference chain playing (`play` and `rec` for 2 minutes), run RAMMap → Empty → **Empty System Working Set**, five times, 10 s apart. Stronger: first turn Driver Verifier on for the driver (`verifier /standard /driver cachyqvad.sys`, restart; turn it off afterwards with `verifier /reset` and a restart). | No blue screen, and no gap in the recording (`longest_silence` small, `largest_step` ≤ 0.07). | Tool output. After a blue screen, `C:\Windows\Minidump\*.dmp`. |
| **Capture read margin** (UNKNOWN 11) | The engine writes one period ahead of where Windows reads (the "lead"). **Run 1, the installed app (lead 1 period):** with the reference chain, record B1 for **10 minutes** with memory integrity on, while the PC does other work. In console 1 run `cachyq-vadctl play "CachyQ (System)" 620000`, and in console 2 run `cachyq-vadctl rec "CachyQ (Stream Mic)" 600000`. **Runs 2 to 4, smaller leads:** quit the installed app from the tray. In a Command Prompt, run `set CACHYQ_TEST_DRIVER=1`, then `set CACHYQ_TEST_CAPTURE_LEAD=0.5`, then start `C:\cachyq-debug\cachyq-audio-mixer.exe` from that prompt. Set up the reference chain if the layout differs, and repeat the same 10-minute recording. Then quit, and do it again with `0.25` and with `0`. Quit the debug app afterwards and go back to the installed one. | The log of each debug run must show `CACHYQ_TEST_CAPTURE_LEAD: capture endpoints are written N frames ahead of the position (a test switch)`, with N = 240 for 0.5, 120 for 0.25 and 0 for 0 at the usual 480-frame period. If it says `… is ignored: …` instead, that run doesn't count; note the reason. For each lead, the recording passes with `longest_silence` < 48 frames and `largest_step` ≤ 0.07; also look for `ran dry` lines in the log. **The smallest lead that passes** is the answer to UNKNOWN 11. A lead that fails isn't a failure of the gate: the shipped lead stays one period. | Tool output and the log of each run, saved as `margin\lead-1.txt`, `lead-0.5.txt`, `lead-0.25.txt` and `lead-0.txt`, each with its log. |

If the PC ever shows a blue screen: write down the stop code shown, then after
the restart copy `C:\Windows\Minidump\` and `C:\Windows\MEMORY.DMP` (if
there) to `C:\cachyq-evidence\crash\`.

---

## Part 4. The tier-X checks again on Windows (spec 90 §9.1)

Spec 90 §9.1 repeats on Windows the §8 checks that don't name a Linux tool or
desktop, with Sound settings in place of `pw-dump`. Since spec 0a8aebc, §9.1
lists these rows by name, says which don't apply, and gives X-04's Windows
form. The table follows it.

| X row | On Windows | What to look for | Evidence |
|---|---|---|---|
| X-01 | Done by WIN-05 (Quit, Ctrl-C, sign out). | As WIN-05 says. | WIN-05's. |
| X-02 | Done by WIN-19 step 5. Also check that Sound settings lists **one** set of CachyQ devices. | No duplicates. | Screenshot. |
| X-03 | Done by WIN-16 step 1. | | |
| X-04 | Turn takeover on. Play music in a browser into Music. Make two more profiles: one that keeps Music, one without it. Switch to the one that keeps Music, then to the one without it, then back to the first. Then send the browser back to `CachyQ (Music)` yourself, in Windows' Volume mixer (Settings → System → Sound → Volume mixer → the browser → output device). | **Windows form (spec 90 §9.1):** (1) The first switch keeps the strip, and the browser neither pauses nor moves. (2) In the second, the browser stops briefly (**≤ 1.5 s**), then plays on the default device, the System strip. The routing notice shows **once**, if it hasn't already shown in this launch. Open the second profile's file in `%APPDATA%\cachyq-audio-mixer\profiles\` in Notepad: its `held_routes` line holds the browser's key, and its app-route entry for the browser is unchanged. (3) Switching back brings Music back, but the browser does **not** return by itself. (4) Once you send it back in the Volume mixer, the hold is released: after a save, the key is no longer in `held_routes`. No crash, and no audio lost beyond the stop. | The log, a screen recording, and the profile file copied after steps 2 and 4. |
| X-05 | Rename a virtual strip a browser is playing into. | The browser's or Windows' device list shows `CachyQ (<new name>)`, and the browser keeps playing. | Screenshot. |
| X-06, X-08 | **Do not apply** (spec 90 §9.1). There's no per-app routing in the first release (the held-routes rows cover what Windows does instead), and there's no patchbay. | | |
| X-07 | Done by WIN-16 step 3. | | |
| X-09 | Turn takeover on in the app. Open Sound settings, then turn takeover off. | While it's on, `CachyQ (System)` is the default output; in the Sound control panel it is the default for both *Default Device* and *Default Communication Device*. Afterwards the previous speakers and headset defaults are back, each for its own role. The log has no `takeover unavailable` line. | Screenshots before, during and after, and the log. |
| X-10 | Leave the app in the tray for 10 minutes with audio playing. Reopen it. | In Task Manager, the app's CPU use while it's hidden is near zero. The meters show live levels at once, with no stale peak and no blank canvas. | Task Manager screenshot. |
| X-11 | Listen: a gate on a speaking voice, a compressor at 4:1 and −18 dB, a +6 dB presence lift, the limiter on the speakers. | No clicks on changes. The gate closes to a −24 dB floor, not to silence. The limiter holds peaks at −1 dB and doesn't raise quiet speech. (It needs the CLAP bundle; the log has no `CLAP bundle … missing` line.) | Notes, the log. |
| X-12 | Done by WIN-19 step 10. | | |
| X-13, X-14, X-16, X-20 | **Do not apply** (spec 90 §9.1). X-13 is the Flatpak. WIN-22's start without the driver (A2 and A3) replaces X-14, and WIN-19 replaces X-16 and X-20. | | |
| X-15 | Run X-15's layout steps in the Windows window: drag columns, minimise one, resize small and large, reach the smallest size, maximise and restore, open menus near the right and bottom edges, resize slowly inward and outward. | As X-15 says: nothing overflows; the smallest mixer is 637 × 274 (full layout) or 484 × 357 (Mini); menus show all their items; the zoom only shrinks while the window shrinks and glides between scales. | Screenshots of anything wrong. |
| X-17 | X-17's Mini-profile checks in the Windows window. | As X-17 says. | Same. |
| X-18 | X-18 with an empty settings folder: rename `%APPDATA%\cachyq-audio-mixer` away first, and put it back afterwards. | As X-18 says. | Same. |
| X-19 | The look at **150 %**, maximised, in the WebView2 window, compared with the design. | **The owner's call.** Note any differences. | Screenshots. |

---

## Part 5. Results

Fill this in as you go: **pass**, **fail** (with the evidence file), or
**waiting**.

| Row | Result | Times measured / notes | Evidence |
|---|---|---|---|
| WIN-22 part 1 (release-signed) | **waiting** (UNKNOWN 2) | | |
| WIN-22 part 2 (test-signed) | | | `WIN-22\` |
| WIN-03 (memory integrity on) | | first-run appear: ___ s; later appear: ___ s; removal: ___ s | `WIN-03\` |
| WIN-04 (memory integrity on) | | rename: ___ s | `WIN-04\` |
| WIN-05 (memory integrity on) | | Quit ___ ms, Ctrl-C ___, sign out —, /F ___, End task ___, crash ___ (exit code ___) | `WIN-05\` |
| WIN-07 (extra, debug build) | | longest silence ___ frames, free-running ___ | `WIN-07\` |
| WIN-28 (extra), soon after start / after 1 h | | back online in ___ s / ___ s; same ids; profile unchanged | `WIN-28\` |
| WIN-09 part 1 | | peak ___ | `WIN-09\` |
| WIN-09 part 2 | | baseline ___ ms; mixer ___ ms avg, ___ ms largest; added ___ ms; queued periods 2 × ___ frames | `WIN-09\` |
| WIN-32 (B1, B2) | | effects: ___; tone default/raw ___ / ___; impulse peak ___; arrival default − raw ___ ms (limit 48 frames = 1 ms) | `WIN-32\` |
| WIN-10 (24 h, Driver Verifier on; binding) | | stop line: yes / killed; largest step ___; longest silence ___; memory ±___ %; handles ±___ %; pool ___; blue screen: ___ | `WIN-10\` |
| WIN-16 | | | `WIN-16\` |
| Capture-start underrun | | ran dry: ___ of 10 starts, at ___ s | `capture-start\` |
| Sleep (device), Bluetooth open | | | `sleep\`, `bt\` |
| WIN-19 at 100 / 150 / 200 / 300 % | | | `WIN-19\` |
| WIN-21 (loaded modules) | | | `WIN-21\` |
| Driver: sleep, hibernate | | | |
| Driver: working set (optional) | | | |
| Driver: capture margin (UNKNOWN 11) | | lead 1: ___; 0.5: ___; 0.25: ___; 0: ___; smallest that passes: ___ | `margin\` |
| X rows of Part 4 | | | |

---

## Not placed: things this list cannot cover yet

- **WIN-09 part 1's engine-inside latency.** It is only measurable by a test
  build. The fake-driver test and W4's VM runs cover it.
- **WIN-21's import tables** are read on the build VM, not here.
