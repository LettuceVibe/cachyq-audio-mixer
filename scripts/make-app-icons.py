#!/usr/bin/env python3
"""The application icon: the owner's neon palm (palm-neon pack, 2026-11-11).

Reads src-tauri/icons/palm/palm-neon-base.png (the artwork as drawn, in its
own pink; never modified) and writes

  src-tauri/icons/palm/NxN.png   the artwork at each size, still pink, its
                                 black plate made transparent: the
                                 sources the shell recolours at run time
                                 (src-tauri/src/app_icon.rs)
  src-tauri/icons/NxN.png        the installed icons (tauri.conf.json, the
  src-tauri/icons/icon.png       Flatpak manifest), in the stock MAIN APP
                                 colour (512 px); icon.ico is the Windows
                                 executable's icon, the same artwork

The neon follows the MAIN APP colour by the pack's own rule. The artwork's
channels are three exposures of one light: red is the whole glow, blue its
brighter half, green only the white-hot cores. Each output channel is a blend
of them chosen by how strong that channel is in the colour, so the tubes take
the colour, the cores stay white and black stays black. Only the colour's hue
and saturation count: it is scaled so that its strongest channel is full.

The arithmetic is the same as app_icon.rs, step for step in double precision,
so the shell's recolouring of the pink 32 px source with the stock colour is
byte for byte the installed 32x32.png (a test there checks it). Run it again
whenever the stock MAIN APP colour changes (MAIN_DEFAULT in
src/lib/utils/mainColor.ts and app_icon.rs). Needs Pillow.

  python3 scripts/make-app-icons.py
"""
import os
import sys

from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ICONS = os.path.join(ROOT, "src-tauri", "icons")
BASE = os.path.join(ICONS, "palm", "palm-neon-base.png")

#: The stock MAIN APP colour (mainColor.ts MAIN_DEFAULT, app_icon.rs MAIN_DEFAULT).
STOCK = "#3B3D3C"
#: The pink sources the shell keeps (20 px is the Windows tray's 125 % size).
SOURCES = [16, 20, 24, 32, 48, 64, 128, 256]
#: The installed icons, as NxN.png; icon.png is 512.
INSTALLED = [16, 24, 32, 48, 64, 128, 256]
#: Blue's strength next to red in the artwork's own pink #FF008C.
KNOT = 140 / 255


def matrix(hex_colour):
    """Rows: output R, G, B; columns: the weights of the artwork's R, G, B."""
    c = [int(hex_colour[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    top = max(c)
    if top == 0:
        # Black has no hue: like any grey, a white neon.
        c, top = [1.0, 1.0, 1.0], 1.0
    rows = []
    for x in c:
        v = x / top
        if v <= KNOT:
            u = v / KNOT
            rows.append((0.0, 1 - u, u))
        else:
            w = (v - KNOT) / (1 - KNOT)
            rows.append((w, 0.0, 1 - w))
    return rows


def recolour(img, hex_colour):
    m = matrix(hex_colour)
    data = bytearray(img.tobytes())
    for i in range(0, len(data), 4):
        r, g, b = data[i], data[i + 1], data[i + 2]
        for k, row in enumerate(m):
            data[i + k] = min(255, max(0, int(row[0] * r + row[1] * g + row[2] * b + 0.5)))
    return Image.frombytes("RGBA", img.size, bytes(data))


#: Light below this (of 255) is the plate's own haze, not glow: fully clear.
FLOOR = 10


def knock_out(img):
    """The black plate made transparent (owner request, 2026-11-11: "remove
    the background for the icon so only the neon palm tree and border shows").
    Neon on black is light added to nothing, so a pixel's opacity is how
    bright it is (its strongest channel, less the plate's haze) and its
    colour is scaled back up to full: over a dark surface it looks as it did
    on the plate, and the glow fades out instead of ending at a black edge."""
    data = bytearray(img.tobytes())
    for i in range(0, len(data), 4):
        top = max(data[i], data[i + 1], data[i + 2])
        a = max(0.0, (top - FLOOR) / (255 - FLOOR)) * data[i + 3] / 255
        if a <= 0:
            data[i:i + 4] = b"\0\0\0\0"
            continue
        for k in range(3):
            data[i + k] = min(255, int(data[i + k] * 255 / top + 0.5))
        data[i + 3] = int(a * 255 + 0.5)
    return Image.frombytes("RGBA", img.size, bytes(data))


def main():
    base = knock_out(Image.open(BASE).convert("RGBA"))
    sized = {n: base.resize((n, n), Image.LANCZOS) for n in sorted(set(SOURCES + INSTALLED + [512]))}
    for n in SOURCES:
        sized[n].save(os.path.join(ICONS, "palm", f"{n}x{n}.png"))
    for n in INSTALLED:
        recolour(sized[n], STOCK).save(os.path.join(ICONS, f"{n}x{n}.png"))
    recolour(sized[512], STOCK).save(os.path.join(ICONS, "icon.png"))
    # The Windows build embeds an .ico in the executable (tauri-build needs
    # it): the stock-colour icons at each size, 256 px last.
    ico_sizes = [16, 24, 32, 48, 64, 128, 256]
    frames = [recolour(sized[n], STOCK) for n in ico_sizes]
    frames[-1].save(os.path.join(ICONS, "icon.ico"), format="ICO", sizes=[(n, n) for n in ico_sizes], append_images=frames[:-1])
    print(f"palm sources {SOURCES} and installed icons {INSTALLED} + 512 in {STOCK}", file=sys.stderr)


if __name__ == "__main__":
    main()
