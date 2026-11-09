# Tier X: manual checks

These are the rows of chapter 90 §8 that no automated run can cover. A person
works through them on a real desktop session with WirePlumber, at least one USB
microphone, two outputs (speakers and a headset), and a Bluetooth device if one
is available. Build step B5 expands each row into steps and evidence commands.

Node names start with `cachyq.`; devices other programs see end in ` CachyQ`.

For each row, record the date, the desktop (KDE/GNOME, Wayland/X11, GPU), the
build (native or Flatpak), the result (pass/fail) and a note or the evidence.

| Id | What to do | It passes when | Date | Desktop and build | Result | Notes |
|---|---|---|---|---|---|---|
| X-01 | Start the app and play audio through it, then quit from the tray. Repeat, ending it with `kill -TERM`, with Ctrl-C in a terminal, and by logging out. | After each ending, `pw-dump` shows no node whose name starts with `cachyq.`, and both the profile and `profile-backup.toml` were written. | | | | |
| X-02 | Close the window, then launch the app again from the menu. Then launch it with `--minimized`. | `pw-dump` shows only one set of the mixer's devices. The menu launch shows the window; the `--minimized` launch does nothing. | | | | |
| X-03 | Put a mono USB microphone on a hardware strip routed to a B bus, and record that bus: `pw-record --target cachyq.bus.b1 out.wav`. | The voice is in both channels of `out.wav`, at the same level. | | | | |
| X-04 | Play music from a browser into a virtual strip. Switch to a profile that keeps that strip, then to one that does not, then back. | First switch: no pause and no jump to the speakers. Second: a short park (1.5 s at most), then the remembered place or the default. Switching back returns it to the strip. | | | | |
| X-05 | Rename a virtual strip that a program is playing into. | The program's device list shows the new name with ` CachyQ`, and the program carries on playing into it. | | | | |
| X-06 | Assign an app (all its streams) to a strip. Quit and restart the app, then start a new stream in it. | Every time, its streams land on the strip, including ones started after the assignment. | | | | |
| X-07 | Unplug the headset that an A bus plays to, then plug it back in. | The bus goes offline, then returns with sound on its own. | | | | |
| X-08 | Cut one of the mixer's routes with a patchbay (Helvum or qpwgraph). | The mixer reconnects it straight away. | | | | |
| X-09 | Turn on the default-output takeover, open the desktop's sound settings, then turn it off. | While on, the System strip is the default device; afterwards the earlier hardware device is the default again. | | | | |
| X-10 | Leave the app in the tray for 10 minutes with audio playing, then open the window. | While hidden the window costs next to no CPU. On opening, the meters show live levels at once: no stale peak, no blank canvas. | | | | |
| X-11 | Listen with: the gate on a speaking voice, the compressor at 4:1 and −18 dB, a +6 dB presence lift on the colour pad, the limiter on the speakers. | Parameter changes do not click. The gate closes to a −24 dB floor, not to silence. The limiter holds peaks at its −1 dB threshold and does not raise quiet speech. | | | | |
| X-12 | In the packaged window, turn a knob with the pointer locked, on Wayland and on X11. | The cursor hides and does not move; the turn follows the mouse and only stops at the knob's end, never at a screen edge; the cursor comes back where it was pressed; Esc cancels. (KDE on Wayland has been seen working; X11 is untried.) | | | | |
| X-13 | Run the Flatpak build on a desktop with a tray host, on NVIDIA under Wayland, then on GNOME with the AppIndicator extension. | The tray icon shows sharply and both clicks open its menu; the window opens without a protocol error; stream moves, the takeover and app assignment all work inside the sandbox. | | | | |
| X-14 | Start the app while PipeWire is stopped and start PipeWire 20 s later. Then try again and never start PipeWire. | "connecting…" with a retry count, then the mixer after the next retry. With no PipeWire at all, the app quits at 75 s. | | | | |
| X-15 | In the packaged WebKitGTK window, drag a column, minimise one, and make the window small and then large. | Layout and text sizes follow chapter 50, and nothing overflows. | | | | |

The session-manager scenarios (E-50 to E-57) run automatically under harness
variant H4 where WirePlumber 0.5 or later is installed; X-04, X-06 and X-09
remain the check on a real desktop.
