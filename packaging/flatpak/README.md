# cachyq-audio-mixer as a Flatpak

One Flatpak serves every distro that has Flatpak and PipeWire — Bazzite, CachyOS,
Fedora, Arch, Ubuntu, … It carries everything the mixer needs (GNOME runtime for
the WebKitGTK UI, a PipeWire client library built with LV2 support, the LSP
plugins, the tray-icon libraries); the only thing it takes from the host is the
running PipeWire daemon, over its socket. So there is no separate CachyOS build:
the native Arch package (`packaging/PKGBUILD`) and this Flatpak are the two ways
to install it, and the Flatpak is the same file everywhere.

## Build

```sh
sudo pacman -S flatpak flatpak-builder     # CachyOS/Arch; Fedora: dnf install flatpak-builder
make flatpak-bundle                        # -> build/flatpak/cachyq-audio-mixer.flatpak
make flatpak-install                       # build and install it for this user
```

`packaging/flatpak/build.sh` does the work: it builds the frontend (`pnpm build`),
regenerates `cargo-sources.json` from `Cargo.lock`, adds Flathub for your user if
needed, and runs `flatpak-builder`. The first run downloads the GNOME SDK plus the
Rust and LLVM extensions (a few GB) and compiles PipeWire, the LSP plugins and the
app, so it takes a while; later runs reuse `build/flatpak/state`.

## Install on another machine (e.g. Bazzite)

Copy `cachyq-audio-mixer.flatpak` over and, there:

```sh
flatpak install --user cachyq-audio-mixer.flatpak
flatpak run io.github.LettuceVibe.CachyQ
```

Bazzite ships Flathub enabled, so the GNOME runtime the bundle needs is fetched
automatically on first install. It also needs PipeWire + WirePlumber on the host,
which Bazzite (and every current desktop distro) has.

## What the sandbox is given, and why

| Permission | Why |
|---|---|
| `--filesystem=xdg-run/pipewire-0` | The mixer builds its virtual devices over PipeWire's native protocol. |
| `--system-talk-name=org.freedesktop.RealtimeKit1` | Realtime scheduling for the audio threads that run inside the app. |
| `--talk-name=org.kde.StatusNotifierWatcher` | The tray icon (close-to-tray, "Show mixer"). GNOME needs its AppIndicator extension, as for any tray app. |
| `--filesystem=xdg-config/autostart:create` | "Start at login": the entry has to land where the desktop session reads it. |
| `--socket=wayland` / `fallback-x11`, `--device=dri`, `--share=ipc` | The window. |

Nothing else: no network, no home directory, no PulseAudio socket.

## Things that differ inside the sandbox

- **Config and profiles** live in `~/.var/app/io.github.LettuceVibe.CachyQ/config/cachyq-audio-mixer/`,
  not `~/.config/cachyq-audio-mixer/`. To bring a native install's profiles along:
  `cp -r ~/.config/cachyq-audio-mixer ~/.var/app/io.github.LettuceVibe.CachyQ/config/`.
- **Start at login** writes `~/.config/autostart/io.github.LettuceVibe.CachyQ.desktop`
  with `Exec=flatpak run io.github.LettuceVibe.CachyQ --minimized`.
- **The tray icon file** is written under `$XDG_RUNTIME_DIR/app/io.github.LettuceVibe.CachyQ/`
  instead of `/tmp`: the tray host reads it by path from outside the sandbox, and
  that is the one directory both sides share (`src-tauri/src/main.rs`).
- **Single instance**: launching it again surfaces the running window. The D-Bus
  name the plugin owns is `<app id>.SingleInstance`, inside the namespace a
  sandboxed app may own — keep the Flatpak app id equal to `identifier` in
  `src-tauri/tauri.conf.json`, or add an explicit `--own-name`.
- Don't run the native build and the Flatpak at the same time: both create the
  same `cachyq.*` devices.

## Troubleshooting

- **NVIDIA**: WebKitGTK's DMA-BUF renderer crashes the window on open under Wayland
  ("Error 71 (Protocol error) dispatching to Wayland display"). The app detects an NVIDIA
  GPU at startup and sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` itself (unless already set).
  If a window still won't open, try `--env=WEBKIT_DISABLE_COMPOSITING_MODE=1`, then
  `--env=GDK_BACKEND=x11`, via `flatpak override --user ... io.github.LettuceVibe.CachyQ`.
- **No tray icon**: the desktop needs a StatusNotifierItem host (KDE has one; on
  GNOME install the *AppIndicator and KStatusNotifierItem Support* extension).
  Without one, relaunching the app from the launcher brings the window back.
- **See what the engine is doing**:
  `flatpak run --env=RUST_LOG=debug io.github.LettuceVibe.CachyQ`
- **Check the cleanliness invariant**: `pw-dump | grep -c '"lm\.'` is `0` after quitting.

## Maintaining it

- `cargo-sources.json` is generated from `Cargo.lock` on every build; commit it when
  the lockfile changes so a plain `flatpak-builder` run works too.
- PipeWire (1.6.10) and the LSP plugins (1.2.37) are pinned to the versions the app was
  developed against. Bump the `tag`/`commit` or `url`/`sha256` in the manifest together.
- The runtime is `org.gnome.Platform//50` (freedesktop 25.08, which the Rust and LLVM
  extension branches must match). GNOME 51 is on freedesktop 26.08.
- Publishing to Flathub would first need an app id on a domain you control; the one
  here is the upstream project's, chosen to equal the Tauri `identifier`.
