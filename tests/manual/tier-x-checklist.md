# Tier X: the owner's manual pass

This is the checklist for the checks no automated run can cover (chapter 90
§8), plus the items the earlier build steps could only prove on a real desktop.
Work through it on a real session with WirePlumber, at least one USB
microphone, two outputs (speakers and a headset) and, if you have one, a
Bluetooth device. Nobody has installed or run the app in the desktop's audio
session yet; you are the first.

Names: the app is `cachyq-audio-mixer`; nodes start with `cachyq.`; devices
other programs see start with `CachyQ ` ("CachyQ System"); configuration is
`~/.config/cachyq-audio-mixer/` (native) or
`~/.var/app/io.github.LettuceVibe.CachyQ/config/cachyq-audio-mixer/` (Flatpak).

## Before you start

**Two builds to try.** Run the native one for most items and the Flatpak for
X-13, X-02 (menu launch), the autostart items and anything marked *Flatpak*.

| Build | Where | Run |
|---|---|---|
| Native release binary | `target/release/cachyq-audio-mixer` (`make release`) | `target/release/cachyq-audio-mixer` |
| Flatpak bundle | `build/flatpak/cachyq-audio-mixer.flatpak` (`make flatpak-bundle`) | `flatpak install --user build/flatpak/cachyq-audio-mixer.flatpak`, then `flatpak run io.github.LettuceVibe.CachyQ` |

Install only one at a time for the "second launch" items, and remove the
Flatpak afterwards with `flatpak uninstall --user io.github.LettuceVibe.CachyQ`.
Back up `~/.config/cachyq-audio-mixer` first if you already have profiles there:
the app writes into it.

**Evidence helper.** At each step marked "evidence", run

```bash
tests/manual/evidence.sh <item-id>-<what>
```

It writes `evidence/<label>-<time>/` with the mixer's nodes from `pw-dump`
(`cachyq-nodes.txt` is empty when the session is clean), `pw-link -l`, one
`pw-top` batch, the mixer processes with CPU use, the profile files with their
times, and the desktop facts (session type, GPU, versions). It changes nothing.
Attach or note the folder in the Notes column.

**The "no node left" check**, used many times below:

```bash
pw-dump | python3 -c 'import json,sys; print([o["info"]["props"]["node.name"] for o in json.load(sys.stdin) if o.get("type","").endswith("Node") and o["info"]["props"].get("node.name","").startswith("cachyq.")])'
```

It must print `[]`. (The evidence helper does the same.)

Record each row in the table: date, desktop and build, pass or fail, note.

| Id | Short | Date | Desktop and build | Result | Notes |
|---|---|---|---|---|---|
| X-01 | Quit paths leave nothing behind | 2026-11-09 | KDE Plasma 6.8.2 Wayland, Flatpak (17:55 build) | Pass | Tray Quit, SIGTERM, Ctrl-C and logout: no process and no cachyq nodes left (evidence x01-*). |
| X-02 | Second launch, menu and autostart | 2026-11-09 | KDE Plasma 6.8.2 Wayland, Flatpak (17:55 build) | Pass | Second launch from the menu and while minimised shows the one window, one process (x02-*). Step 4 (2026-11-10, Flatpak 5e5a0c8): ran the autostart entry's `Exec=flatpak run io.github.LettuceVibe.CachyQ --minimized` with the app running; exit 0, still one process (pid 304253), 24 cachyq nodes before and after, no duplicates. |
| X-03 | Mono mic reaches both channels of a B bus | 2026-11-09 | KDE Plasma 6.8.2 Wayland, Flatpak (17:55 build) | Skipped | Owner skipped it (no spare USB mic for the test). |
| X-04 | Profile switches and a playing browser | 2026-11-09 | KDE Plasma 6.8.2 Wayland, Flatpak (17:55 build) | Pass | Routing followed each profile; Brave pauses itself after the move (browser behaviour, not the app). |
| X-05 | Rename a strip a program plays into | 2026-11-09 | KDE Plasma 6.8.2 Wayland, Flatpak (17:55 build) | Pass | Rename recreates the device; Brave pauses itself as in X-04. E-51 shows a playing client follows the renamed strip. Names now "CachyQ …" (bd69df4). |
| X-06 | App assignment survives restarts | 2026-11-09 | KDE Plasma 6.8.2 Wayland, Flatpak bd69df4 | Pass | Brave assigned to strip 3; after restart and in a new tab, both streams land on strip 3. Flatpak profile is under ~/.var/app. |
| X-07 | Unplug and replug the headset | 2026-11-09 | KDE Plasma 6.8.2 Wayland, Flatpak bd69df4 | Pass | HyperX dongle pulled at 21:42:44, back at 21:42:53; owner saw the bus go offline and sound return unprompted; both A buses linked to the HyperX again. No unplugged snapshot taken. |
| X-08 | Patchbay cut is healed | 2026-11-09 | KDE Plasma 6.8.2 Wayland, Flatpak bd69df4 | Pass | Cut strip.3.out FL → bus.a1.in with `pw-link -d` (no patchbay installed); link recreated within about 11 ms (id 191 → 175), still there at 2 s. |
| X-09 | Default-output takeover | 2026-11-09 | KDE Plasma 6.8.2 Wayland, Flatpak 44aaf19 | Pass | Before: HyperX. On: default is cachyq.strip.2 ("CachyQ System"). Off: HyperX again. Default read with pactl (what Plasma shows), not by eye. |
| X-10 | Hidden in the tray for 10 minutes | 2026-11-09 | KDE Plasma 6.8.2 Wayland, Flatpak 44aaf19 | Pass | Hidden 23:17–23:27 with Brave playing. Webview 0.0 % CPU over 60 s; app 2.2 % = data-loop (DSP) 1.8 + engine 0.6, meter pump 0. On Show mixer: live meters, no blank canvas, holds at current levels (screenshot after-show.png). Mic clip lamp lit: a latch by design (ch 40), not a stale peak. |
| X-11 | Listening test of the DSP | 2026-11-10; gate 2026-11-13 | KDE Plasma 6.8.2 Wayland, Flatpak 44aaf19; gate: native release 130ff4a on a private PipeWire with WirePlumber (harness H4) | Pass (limiter: owner; gate: agent) | Limiter held peaks at exactly −1.00 dBFS (strip reached +10.2) and left quiet speech untouched; no clicks while turning COMP. Gate not shown: room noise after the strip (−32 dBFS) stayed above the −40 dB threshold. The Mic (hardware) strip reading 8–12 dB above the raw mic with all gains at unity was owner error, not an app fault (closed 2026-11-10). Evidence x11-take2-*. Gate half (agent, 2026-11-13): Chat strip gate on, threshold −30 dB (attack 20, hold 50, release 100 ms), a 440 Hz tone played into `cachyq.strip.3` with `pw-play` (−12 dBFS, then −50 dBFS for 2.5 s, twice, 5 ms ramps between levels), bus B1 recorded with `pw-record` (f32). Loud: −15 dB RMS (unity). Quiet: −53 dB RMS for about 150 ms, then −77 dB RMS for the rest: the gate closes to exactly 24 dB below the input, not to silence, and opens again at the next loud part. No clicks: the output's largest sample-to-sample second difference (0.00096) is at the level of a clean sine at that peak (0.00083) and below the test tone's own (0.0016). sox is not installed; analysed with numpy. Evidence evidence/agent-pass-20261113/x11. |
| X-12 | Knob with the pointer locked | 2026-11-10 | KDE Plasma 6.8.2 Wayland, Flatpak 9a2bd72 | Pass (Wayland, Flatpak) | Cursor hidden and still while turning, value follows movement to the knob ends, cursor back on release, Esc restores. Before 9a2bd72 the knob turned only after release (cancelled pointerdown suppressed the press's mouse events). Native build and X11 not tried. |
| X-13 | Flatpak tray, NVIDIA/Wayland and GNOME | 2026-11-17 | GNOME 51.0/51.1 Wayland, Fedora 45 Workstation in a KVM VM (virtio graphics, no 3D), Flatpak 9e90952 | GNOME: Pass (agent). NVIDIA: waiting on the tester's run of 9e90952 | Agent, 2026-11-17, VM `cachyq-gnome-test` on the owner's machine, input through QEMU's tablet, logs with `RUST_LOG=debug`. **Without the AppIndicator extension** (no StatusNotifierWatcher on the bus): the window opens; start-up carries on and logs one line, `tray: no status notifier host (…ServiceUnknown…); running without a tray icon until one appears`; the close button hides the window and the app keeps running; launching again from the desktop entry (`gtk-launch`, as the app grid does) shows the window, one process. Audio: a 440 Hz tone played into the System strip showed as the app "Pw-cat" on the strip, moved its meter and A1's, reached A1 at full level (peak 0.500, the tone's own) and nothing on B1 (System not routed there). **With the extension** (gnome-shell-extension-appindicator 66 on GNOME Shell 51.1; version 64, the one in the release repo, is "OUT OF DATE" on GNOME 51 and does nothing until updated): the palm icon shows in the top bar, grey (the stock MAIN APP colour), sharp at 1×, not blank; a left click and a right click both open "Show mixer" and "Quit"; close hides the window and "Show mixer" brings it back; "Quit" ends the app with no process and no `cachyq` node left. No "Error 71", protocol error or panic in either log; MESA warnings come from the VM's lack of 3D (WebKitGTK falls back to software). Noticed: without a tray the close button's tooltip still says "Close to the tray (the mixer keeps running)", and nothing on screen says how to get the window back (relaunch); for the owner to decide. Not seen: a tray host appearing while the app runs (the session restart for the extension update ended the app). Evidence evidence/agent-pass-20261117/x13-gnome (local). |
| X-14 | PipeWire stopped at launch | 2026-11-10 | KDE Plasma 6.8.2 Wayland, native 4872641 and Flatpak 9a2bd72 | Pass (native) | Native: retries every 15 s; PipeWire back at +20 s, mixer up at the next retry (+32 s). Flatpak, PipeWire never back: exits at 75.2 s. Flatpak cannot recover if PipeWire is down at launch: the sandbox only gets the socket if it exists at launch, so it retries until 75 s and exits. |
| X-15 | Layout in the packaged window | 2026-11-10 | KDE Plasma 6.8.2 Wayland, Flatpak 9a2bd72 | Pass (full layout) | Minimum (320 × 240), medium and maximised: everything scales, nothing overflows or is cut at the bottom. Chat dragged before New Music, minimised and restored. A mini virtual strip shows MAIN at the top with empty space below, as ch 50 §3.3 says. Whole-window Mini (row) layout not checked. |
| X-16 | Transparent margin, grips, top bar and maximise button; the window move with the pointer in motion | 2026-11-17 | KDE Plasma 6.8.3 Wayland, Flatpak 9e90952 | Pass (owner: steps 1–4, 8, 10, 11, 12, 14) | Owner, 2026-11-17, Flatpak 9e90952: steps 1–4 (6 px margin, the marked grips resize, outer pixels resize nothing, dead zone does nothing), 8 (tiled edges flush), 11 and 12 in the Flatpak (snapped edge flush, restore at the default size) and 14 (no resize band outside the grips) done. Earlier history: Owner: the top-bar move with the pointer already moving now works (shell-side `begin_move_drag` inside the press event). Earlier pass (2026-11-10, KDE Plasma 6.8.2 Wayland, Flatpak 0726d9a): Fail (top-bar move). Margin grips resize with inward-pointing arrows; pressing and dragging on the mixer up to its edge resizes nothing; double-click on the bar does nothing; maximise shows the restore icon and tooltip. Pressing the top bar to drag while the pointer is already moving did not grab the window, also with the retry of 46efa48. Not recorded then: snapped-window gaps, evidence recording. Step 10 passed on a326f03 (see above). Step 1 passed with the 4 px margin (owner, 2026-11-10, Flatpak 5e5a0c8). Step 8 passed (owner, 2026-11-10, Flatpak 11fc9bb): KWin reported the right edges for left, right, top and bottom halves and a quarter, all false after moving away. Steps 11 and 12 passed (owner, 2026-11-10, native test build of the change after spec 3fb3981): snapped edges flush, restore by button and by drag back at the default size, no re-maximise in the log. Step 13 passed (owner, 2026-11-10, Flatpak dd0a911, 2 px margin, default 800 × 420): resizing to within 15 px maximised on DP-2 (panel, learned 1707 × 938) and DP-3 (1920 × 1080), four times, each top-bar drag restored 800 × 420, no maximise/restore loop in the log. **Still to report: step 3 (no resize from the mixer's outermost pixel); steps 11 and 12 again in the Flatpak. Since spec 5965474 and e5b1d49 (2026-11-11) the margin is 6 px, the cursors are the standard ones and the shell starts the resize inside the press; the owner tried the whole-margin build 13992f7 and asked the same day for the zones marked in a screenshot (spec 5d723f0: 40 px corners, a 144 px piece at the middle of each side, the rest a dead zone). Steps 1, 2, 4, 8 and 14 are rewritten and wait for the owner on that build.** Agent pass (2026-11-13): steps 1, 2, 3, 4, 8, 11, 12 and 14 left for the owner: no desktop control in that session (computer use not enabled, no pointer-injection tool) and each needs a real pointer under KWin. |
| X-17 | Mini rows: row tabs, their buttons and alignment | 2026-11-10 | KDE Plasma 6.8.2 Wayland, Flatpak a326f03 | Pass (step 6) | Owner: the reset and minimise buttons on the row tab, after the name, work. Earlier pass (Flatpak 0726d9a): Pass; the owner had asked for those buttons there. |
| X-18 | New stock colours; DYN, EQ and COLOR swatches; M and S lit like the other buttons; RESET and USE ALL reset everything | 2026-11-10 | KDE Plasma 6.8.2 Wayland, Flatpak a326f03 | Pass (step 4) | Owner: RESET and USE ALL now reset every colour. Earlier pass (Flatpak 0726d9a): Pass, "perfect"; the owner had asked for that behaviour. |
| W-01 | WebKitGTK: chapter 50 §7 items 1–16 | 2026-11-17 | KDE Plasma 6.8.3 Wayland, Flatpak 9e90952 (owner); earlier native release 130ff4a (agent) | Pass: 1, 2, 3, 4, 6, 7, 10, 13, 16 (agent); 5, 8, 9, 12, 14, 15 (owner); 11 is NVIDIA (X-13) | Owner, 2026-11-17, Flatpak 9e90952: 5 (knob drag, cursor hidden and restored, normal speed), 8 and 9 (meters live and fit right after showing from the tray), 12 and 14 (title bar, grips and cursors, as in W-03 and X-16), 15 (double-click does not maximise) done. Agent pass: Window sized through a KWin script, no pointer. 1 and 4: at the smallest size KWin allows (637 × 274) no label overflows, GATE and COMP apart, EQ and DYN inside, M/S row inside the bottom edge. 2: the knob boxes shrink with the column (1500 vs 600 wide), label text the same size. 6: ten passes 1600 × 800 → smallest, then identical layout to the first (only the meters differ). 7: meters fill their box. 10: see D-03. 3, 13 and 16 were checked by rendering the built `dist/` in WebKitGTK 2.54.2 offscreen with the UI's browser data and scripted clicks, not in the app window: Mini layout at 1200 × 640 and 640 × 320 keeps the name, routing and M/S line clear of GATE/COMP; the app menus of Chat (at the VIRTUAL/BUSES edge) and B2 (at the window's right edge) open whole, above the next column, inside the window; label sizes sampled every 50 ms from 0.22 s to 4 s after load never change (only the font status goes loading → loaded). 5 (knob turn), 8 and 9 (tray), 12, 14 and 15 (title bar, grips, cursors, double-click) need a real pointer or the tray: left for the owner. Evidence evidence/agent-pass-20261113/w01. |
| W-02 | WebKitGTK: `:empty`, `color-mix()`, `cqi` | 2026-11-13 | KDE Plasma 6.8.2 Wayland; Flatpak runtime GNOME 50 WebKitGTK 2.54.1, host webkit2gtk-4.1 2.54.2; native release 130ff4a | Pass (agent) | Versions read with `webkit_get_*_version()` in each. `color-mix()`: in the native app window a lit routing button is (11, 37, 25) over a (4, 4, 4) panel, a soft green tint; unlit buttons stay (4, 4, 4). `cqi`: the knob row shrinks with the column at 1500 and 600 px wide, label text fixed. `:empty`: the column right-click menu, opened by a scripted `contextmenu` event on the built `dist/` in WebKitGTK offscreen, in both 2.54.1 (inside the Flatpak runtime) and 2.54.2: two separators, each 1 px tall, 148 px wide, with side margins, between the item groups (items 24 px tall); `CSS.supports` true for `color-mix()` and `cqi` in both. Not seen: the menu in the app window itself (no pointer) and the Flatpak app window (the owner's live mixer was left alone). Evidence evidence/agent-pass-20261113/w02. |
| W-03 | Window drag, grips and maximise, packaged | 2026-11-17 | KDE Plasma 6.8.3 Wayland, Flatpak 9e90952 | Pass (owner, Wayland, Flatpak) | Owner: top-bar drag, grips, maximise button and remembered size all work. X11 and the native build not reported. Earlier (2026-11-13): agent pass left it for the owner (no desktop control). |
| D-01 | Autostart on, then a real login | 2026-11-10 | KDE Plasma 6.8.2 Wayland, Flatpak 5e5a0c8 | Pass (steps 1–4) | Autostart on writes `~/.config/autostart/io.github.LettuceVibe.CachyQ.desktop` with `Exec=flatpak run io.github.LettuceVibe.CachyQ --minimized` and `X-Flatpak=io.github.LettuceVibe.CachyQ`. After log out and in the app was running hidden in the tray (`cachyq-audio-mixer --minimized`, pid 306620) and the owner confirmed it works as it should. Step 4 (turn off, file disappears) not yet seen: autostart was left on. | Step 4 (owner, 2026-11-17, Flatpak 9e90952): with autostart turned off, `~/.config/autostart/io.github.LettuceVibe.CachyQ.desktop` is gone (No such file or directory).
| D-02 | Native Wayland look and input | 2026-11-17 | KDE Plasma 6.8.3 Wayland, Flatpak 9e90952 (input injected through /dev/uinput); earlier native release 130ff4a | Pass (agent), touchpad scrolling not tried | Agent, 2026-11-17, on the owner's running Flatpak, real input from a uinput test device, pointer position and window geometry read through KWin scripts, screenshots with Spectacle. Pointer lock: pressing the Music GATE knob and dragging up 2,520 px kept the pointer at the press point the whole time (KWin cursorPos unchanged); the value rose to −2.5 dB and stopped at the knob's end (0.0 dB), not at a screen edge; Esc cancelled the turn back to −40.0 dB; the pointer was at the press point after release. Keyboard: Esc cancels a knob turn and closes a menu. Wheel: 3 notches on the Music fader −13.0 → −11.8 and back to −13.0; on the COMP knob −18.0 → −22.5 and back to −18.0 dB (wheel with hi-res events; a touchpad was not tried). Menu at the pointer: a right-click on the Chat column opened the INPUTS menu with its corner at the pointer. Column drag: Chat dragged before Music, then back; the order is as before. Sharp text: 150 % (DP-2) and 100 % (DP-3, the window moved there and back). Evidence evidence/agent-pass-20261117/d02 (local, not in git). The owner's Easy route has no keys bound, so no bound shortcut was tried. Earlier agent pass: Started with `WAYLAND_DISPLAY` and `DISPLAY` both set, no `GDK_BACKEND`: GDK chose Wayland. Not an X client: absent from every X window's `WM_CLASS`/`_NET_WM_PID` and from `_NET_CLIENT_LIST` (xlsclients is not installed). Text at 150 % is sharp (screenshot enlarged 2× with nearest-neighbour: clean glyph edges, no upscale blur). KWin frame 795.3 × 415.3 logical at first start, the default mixer size. Not checked: 100 % scale (would mean changing the owner's display settings), pointer lock, keyboard focus and shortcuts, menus at the pointer, wheel/touchpad scrolling, column drag (all need real input). Flatpak with `--nosocket=x11` not run (owner's live mixer). Evidence evidence/agent-pass-20261113/d02, evidence/agent-pass-20261113/d03. |
| D-03 | WebKitGTK cache (item 10) | 2026-11-13 | KDE Plasma 6.8.2 Wayland, native release 130ff4a | Pass (agent, native) | Both caches exist and hold nothing but `Version 17/salt` and an empty `Blobs` (native `~/.local/share/io.github.LettuceVibe.CachyQ/WebKitCache`, Flatpak `~/.var/app/…/data/io.github.LettuceVibe.CachyQ/WebKitCache`): no stale dev modules. Native packaged build run on a copy of its data folder: screenshot, quit, `rm -r` only that copy's `WebKitCache`, start again, screenshot: the two window shots match (0 of 776 251 pixels differ by more than 30). Flatpak half not run: it would mean restarting the owner's live mixer; its cache is just as empty. Evidence evidence/agent-pass-20261113/d03. |

---

## X-01 Quit paths leave nothing behind

Why: the engine must unload its modules whichever way the app ends, and write
the profile and `profile-backup.toml` (chapter 20 §15, chapter 30 §5.11, §7.9).

Do this four times. Each time: start the app, play audio through it (open a
browser or `pw-cat`-style player and send it to a virtual strip, or any strip
that is audible), check `pw-dump` shows `cachyq.` nodes, then end it:

1. **Tray.** Tray icon → Quit.
2. **`kill -TERM`.** `kill -TERM $(pidof cachyq-audio-mixer)`.
   (Not `pgrep -x`: it only sees the first 15 characters of a process name,
   so it never finds `cachyq-audio-mixer`.)
3. **Ctrl-C.** Run the binary from a terminal and press Ctrl-C there.
4. **Logout.** Log out of the session with the app running, log back in. (This
   one has never been tried. If autostart is not on, nothing is running after
   login; the evidence is what the session left, so check straight away.)

Look for: the window and tray icon vanish within about 2 s; the "no node left"
check prints `[]`; the profile file under `profiles/` and
`profile-backup.toml` have a modification time from the moment you quit.

Evidence: `tests/manual/evidence.sh x01-tray` (and `-term`, `-ctrlc`,
`-logout`), run after the quit. For the logout case also keep
`journalctl --user -b -g cachyq-audio-mixer --no-pager | tail -50`.
Fails if: any `cachyq.` node remains, the process lingers
(`pidof cachyq-audio-mixer` prints a number), or the backup is older than the quit.

## X-02 Second launch: menu and autostart

Why: a second process must never create a second set of devices (chapter 30
§7.8).

1. Start the app, then close the window with its close button (it goes to the
   tray; the devices stay).
2. Launch it again from the application menu (desktop entry "CachyQ Virtual
   Audio Mixer"). Expect: the existing window reappears; no new process.
3. Close the window again, then in a terminal run
   `cachyq-audio-mixer --minimized` (Flatpak:
   `flatpak run io.github.LettuceVibe.CachyQ --minimized`). Expect: nothing
   visible happens.
4. **Autostart-style second launch.** With the app running, run the exact
   `Exec=` line of the autostart entry (D-01 writes it) from a terminal.
   Expect the same as step 3.

Look for: one process (`pidof cachyq-audio-mixer | wc -w` prints `1`), and each
device name appears once in `pw-dump`.

Evidence: after steps 2 and 3, `tests/manual/evidence.sh x02-menu` and
`x02-minimized`; then compare
`grep -c . evidence/x02-*/cachyq-nodes.txt` (equal counts, no duplicates:
`sort evidence/x02-menu-*/cachyq-nodes.txt | cut -d' ' -f2 | uniq -d` prints
nothing).

## X-03 Mono USB microphone on a B bus

1. Put the mono USB microphone on a hardware strip and route the strip to B1.
2. In a terminal: `pw-record --target cachyq.bus.b1 out.wav`, speak for 10 s,
   stop with Ctrl-C.
3. Check the channels:
   `sox out.wav -n remix 1 stat 2>&1 | grep RMS` and the same with `remix 2`
   (or open it in Audacity).

Look for: voice in both channels with an equal level (within about 0.5 dB RMS).
Evidence: `out.wav` and the two RMS lines; `pw-link -l | grep -i bus.b1`.

## X-04 Profile switches with a playing browser

Needs two profiles: A has the virtual strip the browser plays into, B has no
such strip, and a third C that keeps it (or switch back to A).

1. Play music in a browser into the virtual strip.
2. Switch to a profile that keeps the strip. Look for: no pause, no jump to
   the speakers.
3. Switch to the profile that does not. Look for: the browser is parked for
   at most 1.5 s, then goes where the profile remembers or to the default
   device.
4. Switch back. Look for: the browser returns to the strip.

Evidence: after each step `pw-link -l | grep -i -A2 -B2 <browser name>` and
`tests/manual/evidence.sh x04-stepN`. Time step 3 with a phone video if in doubt.

## X-05 Rename a strip a program is playing into

1. Play something from a program into a virtual strip.
2. Rename the strip in the mixer.
3. Open the program's output-device list (or `pactl list short sinks`).

Look for: `CachyQ ` followed by the new name; the program keeps playing,
without a restart. Evidence: `pactl list sinks | grep -i "Description.*CachyQ"`
and `pw-dump | grep -i node.description | grep CachyQ`.

## X-06 App assignment survives restarts

1. Assign an app (all of its streams) to a strip.
2. Quit the app and restart it; check the streams land on the strip.
3. Start a new stream in it (a new tab or track). Look for: it arrives on the
   strip too, including streams started after the assignment.

Evidence: `pw-link -l` before and after each step, and the profile file's
app-route section (`grep -n -i route ~/.config/cachyq-audio-mixer/profiles/*.toml`).

## X-07 Unplug and replug the headset

1. Route something to an A bus that plays to the headset.
2. Unplug the headset. Look for: the bus shows offline.
3. Plug it back in. Look for: the bus comes back with sound, with no click
   from you.

Evidence: `tests/manual/evidence.sh x07-unplugged` and `x07-replugged`
(`pw-link -l` shows the bus linked again).

## X-08 Patchbay cut is healed

1. Open Helvum or qpwgraph; find one of the mixer's links.
2. Delete that link.

Look for: the mixer restores it within a second. Evidence: `pw-link -l`
before, right after the cut and 2 s after.

## X-09 Default-output takeover

1. Note the default output: `pactl get-default-sink` (or `wpctl status`).
2. Turn the takeover on. Look for: the System strip is now the default.
3. Open the desktop's sound settings and look at what it shows; then turn the
   takeover off.

Look for: the earlier hardware device is the default again.
Evidence: `pactl get-default-sink` at each step.

## X-10 Hidden in the tray for 10 minutes

Includes the item B3 left: CPU use while hidden, and fresh meters on return.

1. Start the app, play audio through a strip, close the window to the tray.
2. Measure for 60 s of the 10 minutes:
   `top -b -n 6 -d 10 -p $(pidof -s cachyq-audio-mixer)` and the webview's
   process: `ps -C WebKitWebProcess -o pid,pcpu,etimes,args`
   (Flatpak: run these on the host; the sandbox processes are visible there).
3. After 10 minutes click "Show mixer" in the tray menu.

Look for: the app's CPU near zero while hidden (a few tenths of a percent, no
steady webview activity); on return the meters show live levels immediately,
with no stale peak and no blank canvas (WebKitGTK may drop canvas contents
while unmapped; chapter 50 §7 item 8). Also check a steady silent meter
repaints.

Evidence: the `top` and `ps` output; `tests/manual/evidence.sh x10-hidden`;
a screenshot right after the window reappears.

## X-11 Listening test of the DSP

Gate on a speaking voice, compressor at 4:1 and −18 dB, a +6 dB presence lift
on the colour pad, limiter on the speakers. Look for: no clicks when you change
a parameter; the gate closes to a −24 dB floor rather than to silence; the
limiter holds peaks at its −1 dB threshold and does not lift quiet speech.
Evidence: record the strip and bus with `pw-record --target cachyq.bus.a1 a1.wav`
while speaking loudly then quietly; check peaks with
`sox a1.wav -n stat 2>&1 | grep -i "maximum amplitude"` (1 dB below full scale
is 0.891).

## X-12 Knob with the pointer locked

In the packaged window (native, then Flatpak), on Wayland and on X11 (log in to
each session; KDE on Wayland has been seen working, X11 is untried).

1. Press on a knob and drag. Look for: the cursor hides and does not move; the
   value follows the mouse and never stops at a screen edge, only at the knob's
   ends.
2. Release. Look for: the cursor reappears where you pressed.
3. Press, move, then press Esc. Look for: the turn is cancelled and the value
   returns.

Evidence: a screen recording, or the note of which session type and compositor
(`echo $XDG_SESSION_TYPE $XDG_CURRENT_DESKTOP`).

## X-13 Flatpak tray: NVIDIA/Wayland, then GNOME

The build machine is AMD/KDE, so neither case has been seen.

*On an NVIDIA machine under Wayland* (Flatpak build):

1. `flatpak run io.github.LettuceVibe.CachyQ`.
2. Look for: the window opens with no "Error 71 (Protocol error)" in the
   terminal (on NVIDIA the shell sets `WEBKIT_DISABLE_DMABUF_RENDERER=0`, `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1` and `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1` itself and logs a `NVIDIA GPU found:` line naming them; the window must not blank on hover;
   `flatpak run --command=sh io.github.LettuceVibe.CachyQ -c 'ls /proc/driver/nvidia/version'`
   shows whether the sandbox sees the NVIDIA driver).
3. The tray icon is visible and sharp (not blurred or blank); a left click and
   a right click both open the menu with "Show mixer" and "Quit".
4. Inside the sandbox: move a stream, turn on the takeover and assign an app
   (X-04, X-06 and X-09 steps all work).

*On GNOME with the AppIndicator extension* (enable
"AppIndicator and KStatusNotifierItem Support"): same checks. *On GNOME
without the extension*: start-up must carry on without an icon, log one line,
and launching the app again must still show the window.

Evidence: the terminal output of the run;
`flatpak run io.github.LettuceVibe.CachyQ 2>&1 | grep -i -E "tray|protocol|indicator"`;
a screenshot of the tray; `busctl --user tree org.kde.StatusNotifierWatcher`
(a watcher must be present); `tests/manual/evidence.sh x13-flatpak`.

## X-14 PipeWire stopped at launch

Run in a throw-away login session, or accept that sound stops for a while.

1. `systemctl --user stop pipewire.socket pipewire.service wireplumber.service
   pipewire-pulse.socket pipewire-pulse.service`.
2. Start the app from a terminal: `RUST_LOG=info target/release/cachyq-audio-mixer`.
   Look for: "connecting…" with a retry count (retries at 15, 30, 45 and 60 s).
3. 20 s after launch: `systemctl --user start pipewire.socket pipewire.service
   wireplumber.service pipewire-pulse.socket pipewire-pulse.service`.
   Look for: the mixer appears after the next retry.
4. Quit, stop PipeWire again, start the app and never start PipeWire. Look for:
   the app exits at 75 s and the tray icon goes with it.

Evidence: the terminal log with timestamps (`... 2>&1 | ts` if `moreutils` is
installed); `tests/manual/evidence.sh x14-up` after step 3; exit time from
`time` of step 4.

## X-15 Layout in the packaged window

In the packaged WebKitGTK window:

1. Drag a column by its name line (in a Mini profile, drag a row by its row
   tab).
2. In the full layout, press between a column's device menu and its faders,
   and in the card's padding beside the menu, and drag. Look for: no drag
   starts (since 2026-11-10 only the name line, above the device menu, picks
   a column up).
3. Minimise a column, and make the window small (the mixer down to 320 × 240,
   so the window to 324 × 244) and large; check the Mini layout too.
4. At the smallest window and at sizes where the width or the height binds
   the zoom, look at the mixer's bottom and right edges. Maximise, then
   restore.
5. Open a dropdown and a right-click menu near the mixer's right and bottom
   edges.

Look for: layout and text sizes as in chapter 50, and nothing overflows or is
cut at the bottom edge. Since 2026-11-10 the mixer is inset by a
transparent margin (6 px since spec 5965474, 2 px before): the columns end
inside the mixer (the bottom row of M and S buttons and the rightmost column
are whole, nothing is cut at the mixer's edge and nothing is drawn in the
margin), and after maximising and restoring the zoom matches the new mixer
area without a further resize. A dropdown or menu near the edge shows all of
its items; one placed right against an edge that has the margin loses its
outermost 2 px to the mixer's edge (accepted with the 6 px margin, chapter 50
§2). Evidence: screenshots at three sizes.

## X-16 Transparent margin, grips, top bar, maximise button and the window move

Why: on KDE Plasma under Wayland, grabbing just inside the window resized it
(the 3 px band at the window's edge still lay over the mixer's outermost
pixels). Since 2026-11-10 the window is transparent and the mixer is inset by
a margin, and no press on the mixer resizes. Since 2026-11-11 the margin is
6 px, the cursors are the standard double-headed ones and on Linux the shell
starts the resize inside the press (spec 5965474, e5b1d49; chapter 30 §7.20).
The grips are the zones the owner marked in a screenshot the same day (spec
5d723f0): each corner within 40 px of the window's corner, and a 144 px piece
centred on each side, the same length at every window size; the rest of the
margin is a dead zone. (For one build, 13992f7, the whole margin resized.)
The bar has no double-click maximise, and the maximise button shows the
window's state (chapter 50 §2, §4.1, §5.13).

Since 2026-11-10 (after the first try of this check) the top bar also moves
the window when the pointer is already moving as the button goes down: on
Linux the shell starts the move itself inside the press, when the page has
said beforehand that the pointer is over the bare bar (chapter 30 §7.15;
chapter 50 §5.13; item 19 of the platform table). Step 10 checks it. **Only a
person at the real desktop can: no test environment has the compositor that
decides.**

In the packaged window on KDE Plasma under Wayland (and on X11 where
available), not maximised:

1. Look at the window's edge. Look for: the desktop shows through a 6 px
   margin on every side of the mixer.
2. **The marked zones resize.** Run the app with
   `flatpak run --env=RUST_LOG=debug io.github.LettuceVibe.CachyQ` and keep
   its standard error in view. Hover, then drag, in the margin just outside
   the mixer at each of the four corners and at the middle of each side:
   first with the pointer at rest, then **with the pointer already moving as
   the button goes down** (sweep towards the edge and press without
   stopping), ten tries at each corner and each side. Look for: the theme's
   standard double-headed resize cursor (up-down at the top and bottom,
   left-right at the sides, diagonal at the corners; during the drag the
   desktop shows its own), and **the window resizes in every try**, at rest
   and in motion; each corner resizes from within 40 px of the window's
   corner along both sides, each side from a 144 px piece centred on it.
   Each try shows a debug line `window resize: press taken at X,Y in WxH
   (the <grip> grip), begin_resize_drag(<grip>, button 1, x …, y …, time …)`
   with a time that is not 0. Since spec 9989c3c every press line gives the
   press's position and zone, and one line `window resize: pointer in <zone>
   at X,Y in WxH` is written each time the pointer moves into another zone
   (a grip, the dead zone, the mixer) or leaves the window: a press that
   missed a grip reads `press passed on at X,Y in WxH (in the dead zone; …)`.
   If a try fails, save those lines with the pace and the grip, and report
   it to the owner; the step does not pass until all tries resize.
3. Press and drag on the mixer's outermost pixel row and column, at each
   corner, at the centre of each side and elsewhere along each edge, the top
   bar included. Look for: nothing resizes and no resize cursor appears over
   the mixer; on the top bar the window moves, elsewhere the press acts on
   what is under it.
4. **The dead zone.** Hover, then press and drag, in the margin between a
   corner's 40 px arm and the side's middle piece (at the default window that
   is 292 px along the top and bottom and 102 px along the sides), including
   beside the top bar, with the left and the right button; and press a grip
   with the right button. Look for: nothing happens: the cursor stays the
   default one, the window neither resizes nor moves, nothing in the mixer
   reacts, no menu opens.
5. Double-click the top bar. Look for: the window does not maximise.
6. Press the maximise button. Look for: the window maximises and the button
   shows two overlapping squares with the tooltip "Restore". Press it again:
   the window restores, the button shows the single square and "Maximize".
7. Maximise and restore with the desktop's own shortcut or window menu. Look
   for: the button's icon and tooltip follow. While maximised, by any means,
   there is no margin: the mixer fills the screen to its edges and no resize
   cursor appears anywhere; on restore the margin and the grips come back.
8. **Tiled edges are flush** (owner decision, 2026-11-10). Run the app with
   `flatpak run --env=RUST_LOG=debug io.github.LettuceVibe.CachyQ` and quick-tile
   it to the left half, the right half and a quarter (Meta+arrows, or drag to
   the screen edge or corner until the tile preview shows). Look for: on every
   tiled edge the mixer lies flush against the screen (no gap) and no resize
   cursor appears there; the other edges keep the 6 px margin and their grips,
   where they always are (for a left half: only the right side's middle
   piece; for a top-left quarter: the bottom and right sides' pieces and the
   bottom-right corner);
   un-tiling (drag away or Meta+arrow back) restores the margin on every edge.
   Note the `window tiled: top=… right=… bottom=… left=…` lines the terminal
   prints at each change (they show what KWin reports).
9. Shrink the mixer as far as it goes. Look for: 320 × 240 and no further.

11. **Snapped edges are flush** (owner decision, 2026-11-10; chapter 30
    §7.18). With the debug log on, drag the window by its top bar against the
    left, the right and the bottom screen edge until KWin's border snap
    aligns it. Look for: the mixer meets the screen edge with no gap; that
    edge cannot be resized (its grips are off-screen); the other edges keep
    their margin and grips. The log shows `window geometry margins: left=6
    right=6 top=6 bottom=6` (0 on tiled edges, 0 everywhere while maximised).
    Nothing new is drawn: the margin stays transparent.
12. **Restore comes back at the default size** (owner decision, 2026-11-10).
    Resize the window, maximise it with the button, press the button again;
    then maximise it and drag the top bar down. Look for: both times the
    window comes back at 808 × 428 (mixer 796 × 416; the window is 808 × 428
    since the 6 px margin of spec 5965474), not at the size it had before,
    and stays restored. The log shows one `window restored: set size 808x428`
    per restore and no `window as large as its monitor: maximising` after it.
13. **The app never maximises by itself** (owner decision, 2026-11-11: the
    rule that a mixer within 15 px of a monitor's size became maximised is
    withdrawn, with its settle timer and `work-areas.toml`). Resize the
    window to nearly the size of the screen and hold still for a second,
    with and without letting go. Look for: the app does not maximise it and
    the log has no `window as large as its monitor: maximising` line. (On
    the owner's desktop a KWin script maximises the window when a resize is
    released with all four edges snapped to the screen's usable area; that
    is the desktop's doing, not the app's.) Maximise with the button, then
    drag the top bar: it comes back at 808 × 428 (step 12).

10. **The window move with the pointer in motion.** Run the app from a
    terminal with `RUST_LOG=debug` (the Flatpak:
    `flatpak run --env=RUST_LOG=debug io.github.LettuceVibe.CachyQ`) and keep
    its standard error in view. Not maximised:
    a. With the pointer at rest on the bare top bar, press the left button and
       drag.
    b. Sweep the pointer along the bar at a slow, a medium and a fast pace, and
       press the left button without stopping the pointer, then keep moving:
       ten tries at each pace, starting from the mixer's body, from the
       margin, and from outside the window.
    c. Press while moving, and double-press while moving (two quick presses).
    d. While moving, press on the profile chip, on a window button and on a
       pop menu; and with a pop menu or the Colors panel open, press on the
       bare bar.

    Look for: the window follows the pointer in every try of a, b and c, at
    rest and in motion, at every pace; the first press of a double-press
    already moves it; it never maximises. Each try shows a debug line from the
    shell saying the press was **taken**, with button 1 and the position and
    time it passed to the move request (the time is not 0). In d the chip and
    the window button act as buttons and move nothing; with a menu or panel
    open the shell does not take the press (a debug line saying the flag was
    false); the press closes the menu and the page's own request still tries to
    move the window as before, which may fail while the pointer is moving (the
    known limit of that fallback; not a failure of this step).

    If a try fails, write down: the pace, where the pointer started, whether a
    debug line appeared and what it said (no line: the page had not set the
    flag in time; "taken" with no movement: the compositor refused the
    request), the desktop and its version (KDE Plasma and KWin), and the
    display server; then report it to the owner for the spec to revisit. The
    step does not pass until all tries move the window.

Evidence: a short screen recording with the cursor visible, the debug lines of
step 10 (a file with the terminal's output), and
`echo $XDG_SESSION_TYPE $XDG_CURRENT_DESKTOP`.
14. **No toolkit resize band** (owner decision, 2026-11-11; chapter 30
    §7.19). With the debug log on, not maximised, at 150 % scaling and once
    at 100 % where possible: along each side and at each corner, hover and
    press with the left button on the mixer within 10 px of the window's
    edge (its outer 4 px at 150 %; at 100 % the 5 px band lies inside the
    6 px margin). Look for: on the mixer nothing resizes and no resize cursor
    appears (in particular not the toolkit's outward arrow); a press acts on
    what is under it (the top bar moves the window). In the margin only the
    grips' own cursors appear, and none in the dead zone. The log shows `edge
    band: own handlers connected before tao` once at start, and three lines
    `web view band: disconnected Tauri's <signal> handler` (motion, press,
    touch; chapter 30 §7.21, spec f28cd80). A warn line `web view band: …
    Tauri's resize band is left in place` instead means the band is still
    there: the window then resizes from anywhere within 10 px of an edge (at
    150 %) whatever the grips are, which is what every build up to c25b1f7
    did. Report it to the owner.

## X-17 Mini rows: row tabs, their buttons and alignment

Why: since 2026-11-10 each Mini row carries its name on a small tab of its
own, which renames, opens the row's menu and is the only place the row is
dragged from (chapter 50 §3.4, §5.12). Since the owner's request of
2026-11-10 the row's reset and minimise buttons are on the tab too, right
after the name, no longer beside the device menu.

In the packaged window, with a Mini profile that has hardware, virtual and bus
rows:

1. Look at every unminimised row. Look for: a small tab with its name hanging
   from the card's top-left edge (a bus's tab starts with its id); on each
   section's first row it hangs just under the section's tab.
2. Look down the rack. Look for: the device menus, the button lines, the
   faders and the knob columns line up from row to row. Each row's device
   menu fills the whole of its part of the title line and is the same width
   in every row, input rows and bus rows alike; the routing, M and S buttons
   still start at the same place in every row.
3. Drag a row by its tab (by the name, or the bare part of the tab), then try
   to drag it by its title line, by the space beside the tab and by the gap
   above the tab on a section's first row. Look for: only the tab's own
   surface moves it.
4. Double-click a tab's name. Look for: the name becomes a field inside the
   tab (the tab's buttons are hidden meanwhile); Enter renames the row and the
   buttons come back. Right-click a tab's name. Look for: the row's menu
   (Rename…, Minimize, …).
5. Minimise a row and drag it from anywhere on it. Look for: it moves.
6. **The buttons on the tab** (owner request, 2026-11-10). Look at an input
   row's tab: the name, then ↺ (reset) and a minimise button, a little
   smaller than the full layout's, right after the name; a bus row's tab has
   its id, its name and the minimise button only. The title line holds no
   reset and no minimise. Then:
   a. Press each button and drag a few pixels. Look for: the row does not
      lift; the pointer over a button is the ordinary pointer, not the hand
      that grabs.
   b. Double-click each button. Look for: no rename field opens.
   c. Right-click each button. Look for: no menu opens (neither the row's nor
      the section's "add" menu).
   d. Click ↺ once. Look for: it reads "SURE?" in the lit plate look and the
      tab grows to the right; nothing else in the row moves. Click again
      within 2.5 s: the strip resets. Click once and wait 3 s: it goes back to
      ↺.
   e. Click the minimise button. Look for: the row folds. Put it back.
   f. Give a row a very long name. Look for: the tab stops at 180 px, the name
      is cut with an ellipsis, and the buttons stay whole; with ↺ armed the
      name still shows at least about 110 px.
   g. Switch to the full layout. Look for: the columns still have reset and
      minimise at the right end of their name row.

Evidence: a screenshot of the whole Mini rack, a close-up of an input row's
and a bus row's tab, and a short recording of steps 3 to 6.

## X-18 New stock colours, the DYN, EQ and COLOR swatches, and the resets

Why: the owner's saved colours became the stock look on 2026-11-10, and the
DYN, EQ and COLOR buttons got lit colours of their own, and M and S now light
like every other button instead of filling solid (chapter 10 §9.5, chapter 30
§5.6, chapter 50 §1.5, §1.7, §4.8, §6.5). Since the owner's request of
2026-11-10 the Colors panel's RESET and USE ALL reset every colour, not just
the open tab (chapter 50 §6.5, chapter 60 §7.8).

1. Quit the app and move your configuration directory out of the way (do not
   delete it): `mv ~/.config/cachyq-audio-mixer ~/.config/cachyq-audio-mixer.bak`
   (Flatpak: the same under `~/.var/app/io.github.LettuceVibe.CachyQ/config/`).
   Start the app. Look for: knob rings and every lit button (A, B, M, S, EQ,
   DYN, COLOR) green `#00BA69`, knob pointers grey, the meters blending from
   green at the bottom to purple at the top; focus, selection, the switches
   and the EQ panel's ON plate still amber. Turn each of EQ, DYN and COLOR on
   and look at them: a soft tint of the green with green text and border.
   Turn M and S on, in the full layout and in a Mini profile (a bus's M too):
   they look the same as a lit A1, mostly dark with a green trim and green
   letter, not filled solid green with dark text.
2. Settings → Colors…, BUTTONS tab. Look for: seven swatches ending DYN, EQ,
   COLOR, all `#00BA69`; the demo grid shows A1 B1 / A2 B2 / M S / DYN EQ /
   COLOR, the demo M and S lit like the demo A1. Change DYN app-wide, then EQ
   for one column only. Look for: exactly those buttons recolour; restart and
   they are still changed. RESET returns them to green.
3. Quit, put the old configuration directory back and start again. Look for:
   your own colours are exactly as before; what you had left at stock is the
   new stock; DYN, EQ and COLOR are green.

4. **RESET and USE ALL reset everything** (owner request, 2026-11-10). With
   "All sliders" chosen, change a button colour, a knob colour and a meter
   colour (paint the meters with a pattern, for example RAINBOW), and give
   one column colours of its own on each tab. Open the KNOBS tab and press
   RESET. Look for: all three tabs are back to stock at once (buttons and
   rings green, pointers grey, meters green to purple, the BOTTOM and TOP
   brushes `#00BA69` and `#8D00B8`); the tab, the selected swatch and the
   chosen column did not change; the column keeps its own colours and its
   dot. Repeat from the BUTTONS tab and from the METERS tab. Hover over RESET:
   the tooltip reads "Reset all colors on every tab (buttons, knobs and
   meters) to the defaults". Now choose the column that has colours on all
   three tabs and press USE ALL on any one tab. Look for: it follows the
   app-wide colours on all three tabs (its swatches read ALL, its dot has left
   the column menu), other columns and the app-wide colours are unchanged. The
   tooltip reads "Clear every color of this column and use the All sliders
   colors again". No confirmation appears in either case.

Evidence: a screenshot of the mixer and of the BUTTONS tab after step 1 and
after step 2, and of the three tabs before and after step 4.

---

## W-01 WebKitGTK: chapter 50 §7, every item

The interface has only been checked in an ordinary browser against the mock.
Run the packaged app and for each row look for the *right* behaviour, then
resize the window while you look.

| # | Do | Look for |
|---|---|---|
| 1 | Shrink the window to its smallest | No label overflows its box; GATE and COMP do not touch; EQ and DYN stay inside their buttons |
| 2 | Look at the knob row at a normal and a small size | Label text is not about 40 % larger than the rest; GATE and COMP are separate |
| 3 | Switch a strip to Mini | The name + routing + M/S line does not run into the GATE/COMP column |
| 4 | Zoom out by shrinking the window | The M/S row stays inside the window's bottom edge |
| 5 | Turn a knob (X-12) | It moves at the normal speed, not twice as fast and not stuck |
| 6 | Resize the window ten times, large to small | No column grows taller on every pass |
| 7 | Look at every meter | Meters fill their box, not stuck 150 px tall |
| 8 | Hide to the tray, wait, show again | Meters are not blank (X-10) |
| 9 | Show the window from the tray | The fit is right straight away |
| 10 | See D-03 | |
| 11 | NVIDIA/Wayland only (X-13) | No protocol error |
| 12 | Use the title bar and grips | They work (W-03) |
| 13 | Open a dropdown near a group's edge | It is not clipped and not under the next column |
| 14 | Move the pointer along the window's edges | The standard double-headed resize cursors appear only in the transparent 6 px margin outside the mixer, at the corners (within 40 px of the window's corner) and over the 144 px piece at the middle of each side, never over the mixer or in the rest of the margin, and do not fight the title bar (X-16) |
| 15 | Double-click the title bar | Nothing special: each press just starts a move, and the window does not maximise (the maximise button does) |
| 16 | Start the app cold | Label widths and heights do not change a moment after the window appears |

Evidence: screenshots; developer-tools-free checks are fine. If anything is
off, note the item number and window size.

## W-02 `:empty`, `color-mix()` and `cqi` in WebKitGTK

These three CSS features are used and have only been seen in Chromium.

- **`:empty`** (separator lines in the right-click menu, `ContextMenu.svelte`:
  an inert item without text is drawn as a thin line): right-click a column
  and look at the menu. Between groups of items there must be a 1 px line with
  small side margins, not a full-height blank row, a greyed empty button or
  nothing at all.
- **`color-mix()`** (a lit routing button, `InputStrip.svelte`, and the
  colours panel): switch a routing button on. Its background must be a soft
  tint of the button's colour (14 % of it over the panel), not transparent and
  not black. If the engine did not understand `color-mix`, the lit button
  would look the same as the unlit one.
- **`cqi` units** (the knob row, `KnobRow.svelte`): the knob-row boxes must
  scale with the column width (resize the window and see them shrink), with
  the label text staying a fixed size (W-01 item 2).

Check the engine versions, which decide the answer:
`flatpak run --command=sh io.github.LettuceVibe.CachyQ -c 'ls /usr/lib/x86_64-linux-gnu | grep webkit'`
(the native version: `pacman -Q webkit2gtk-4.1` or `webkit2gtk`).
Evidence: three screenshots and the WebKitGTK version.

## W-03 Window drag, resize grips and maximise, packaged

Under both X11 and Wayland, native and Flatpak:

1. Drag the top bar's empty surface: the window moves (the compositor moves
   it). Then press the bar while the pointer is already moving (sweep the
   pointer across the bar and press without stopping), and drag: the window
   must be grabbed every time, not only when the pointer was still.
2. Press on a button, an input or a menu inside the bar: the window does not
   move.
3. Double-click the bar: the window does not maximise (each press starts a
   move). The maximise button maximises, then shows "Restore" with two
   overlapping squares; pressing it again restores.
4. Move the pointer to each of the four corners and to the middle of each
   side, in the transparent 6 px margin just outside the mixer: the standard
   double-headed resize cursor appears; drag resizes, also when the pointer
   is already moving as the button goes down. On the mixer's own outermost
   pixels, and along the margin between a corner's 40 px arm and a side's
   144 px middle piece, nothing resizes. The margin and the grips are gone
   while maximised.
5. Window buttons (minimise, maximise, close) work; close goes to the tray.
6. Resize, wait half a second, quit and start again: the size is remembered
   (not when maximised).

Evidence: a short screen recording, the session type, any error from the
terminal (a missing capability fails silently: if the bar does nothing, check
`src-tauri/capabilities/default.json`).

## D-01 Autostart on, then a real login

1. In the Settings menu turn "Autostart" on. Check the file:
   native `cat ~/.config/autostart/cachyq-audio-mixer.desktop`; Flatpak
   `cat ~/.config/autostart/io.github.LettuceVibe.CachyQ.desktop`.
   Expected: `Exec=` is the binary's absolute path (Flatpak:
   `flatpak run io.github.LettuceVibe.CachyQ`) followed by ` --minimized`; the
   Flatpak file also has `X-Flatpak=io.github.LettuceVibe.CachyQ`.
2. Quit the app, log out and log in.
3. Look for: the app is running, with no window shown and a tray icon;
   devices in `pw-dump`; opening the window from the tray shows live meters.
4. Turn the setting off: the file disappears.

Evidence: the `.desktop` file contents, `pgrep -a cachyq`, and
`tests/manual/evidence.sh d01-login` straight after login.

## D-02 Native Wayland look and input

Everything so far was seen under Xwayland. Run natively under Wayland:
`GDK_BACKEND=wayland target/release/cachyq-audio-mixer` (Flatpak:
`flatpak run --socket=wayland --nosocket=x11 --nosocket=fallback-x11
io.github.LettuceVibe.CachyQ`). Look for: sharp text at your display scale
(try 100 % and 150 %), correct window size, pointer lock (X-12), keyboard
focus and shortcuts, menus placed at the pointer, wheel and touchpad scrolling
over faders and knobs, drag of columns.
Evidence: `echo $XDG_SESSION_TYPE`; `xlsclients` should not list the app;
screenshots at both scales.

## D-03 WebKitGTK cache (item 10)

This matters only when a development server is used: WebKitGTK keeps the
dev server's modules on disk, so after restarting it the interface can
appear unstyled. The packaged builds serve embedded files and are not affected.
If it happens, delete only the app's own cache:

```bash
rm -r ~/.local/share/io.github.LettuceVibe.CachyQ/WebKitCache
```

(Flatpak: `~/.var/app/io.github.LettuceVibe.CachyQ/data/io.github.LettuceVibe.CachyQ/WebKitCache`.)
Check the path exists before running; nothing else is touched. Pass when the
packaged build looks the same before and after, and a stale dev cache never
shows up in it. No make target was added because nothing in this list needs one.

---

The session-manager scenarios (E-50 to E-57) run automatically under harness
variant H4 where WirePlumber 0.5 or later is installed; X-04, X-06 and X-09
remain the real-desktop check.
