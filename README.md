# CachyQ Virtual Audio Mixer

A virtual audio mixer for Linux on PipeWire. Route microphones and running apps
through channel strips (gate, compressor, parametric EQ, voice colour) into
hardware outputs and virtual microphones that Discord, OBS or any recorder can
pick.

- Hardware and virtual input strips, each with its own effects
- A buses (hardware outputs) and B buses (virtual microphones), each with a limiter
- A routing matrix, mute and solo, peak and RMS meters
- Per-app routing: send a running app to a strip or bus, remembered per profile
- Easy route: one button per strip and a floating routing window, with key binds
- Profiles, a compact Mini layout, a tray icon with close-to-tray, start at login

Everything CachyQ creates lives on your PipeWire server and disappears when the
app quits.

## Requirements

- Linux with **PipeWire** and **WirePlumber** running (every current desktop
  distro has both)
- For the tray icon: a StatusNotifierItem tray. KDE Plasma has one; on GNOME
  install the AppIndicator extension
- Wayland or X11

## Install (Flatpak)

Download `cachyq-audio-mixer.flatpak` from the releases page, then:

```sh
flatpak install --user cachyq-audio-mixer.flatpak
flatpak run io.github.LettuceVibe.CachyQ
```

The runtime it needs (GNOME) comes from Flathub, which most distros enable by
default. Settings and profiles are kept in
`~/.var/app/io.github.LettuceVibe.CachyQ/config/cachyq-audio-mixer/`.

To start it hidden in the tray: `flatpak run io.github.LettuceVibe.CachyQ --minimized`.

## Build from source

Needs Rust (stable), Node.js with pnpm, and the development files of PipeWire,
GTK 3 and WebKitGTK 4.1. For the strips' effects the LSP plugins (LV2) must be
installed on the host (Arch/CachyOS: `lsp-plugins-lv2`).

```sh
pnpm install
make release          # -> target/release/cachyq-audio-mixer
make test             # unit tests (Rust and interface)
make flatpak-bundle   # -> build/flatpak/cachyq-audio-mixer.flatpak
```

See [packaging/flatpak/README.md](packaging/flatpak/README.md) for the Flatpak
build, the sandbox permissions and what differs inside it. A native build keeps
its settings in `~/.config/cachyq-audio-mixer/`.

## Troubleshooting

Run it with a debug log and include the output in a bug report:

```sh
flatpak run --env=RUST_LOG=debug io.github.LettuceVibe.CachyQ
```

## Licence

[PolyForm Noncommercial 1.0.0](LICENSE): free for any noncommercial use.
Third-party components and their licences are listed in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
