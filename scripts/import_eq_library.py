#!/usr/bin/env python3
"""Rebuilds src/lib/data/eqLibrary.json, the EQ panel's built-in preset library.

    python3 -I scripts/import_eq_library.py "<folder of exported presets>"

The folder holds four sub-folders of .json presets (Chat, Games & Media,
Microphone, Music), each a parametric EQ of up to ten filters. Each preset is
rebuilt as this app's own panel bands:

  slot 0  the first low shelf, else the panel's default low shelf at 0 dB
  slot 1  the lowest bell,     else the default
  slot 2  the next bell,       else the default
  slot 3  the first high shelf, else the panel's default high shelf at 0 dB
  then    every other bell, lowest first (at most eight)

A further shelf of a kind already placed is kept as a bell at the same
frequency, gain and Q. High-pass, low-pass and notch filters have no
counterpart in the app's equaliser and are left out; the preset is marked
"partial". Filters that are switched off are ignored. Nothing but the name and
the bands is taken from a file.
"""
import json
import pathlib
import re
import sys

FOLDERS = {"chat": "Chat", "games": "Games & Media", "mic": "Microphone", "music": "Music"}
DEFAULTS = [
    {"kind": "low_shelf", "freqHz": 100, "gainDb": 0, "q": 0.7},
    {"kind": "peak", "freqHz": 400, "gainDb": 0, "q": 1},
    {"kind": "peak", "freqHz": 2500, "gainDb": 0, "q": 1},
    {"kind": "high_shelf", "freqHz": 8000, "gainDb": 0, "q": 0.7},
]
KINDS = {"peakingEQ": "peak", "lowShelving": "low_shelf", "highShelving": "high_shelf"}
MAX_BANDS = 12


def clamp(v, lo, hi):
    return max(lo, min(hi, v))


def band(f):
    return {
        "kind": KINDS[f["type"]],
        "freqHz": round(clamp(float(f["frequency"]), 20, 20000), 1),
        "gainDb": round(clamp(float(f["gain"]), -12, 12), 2),
        "q": round(clamp(float(f["qFactor"]), 0.1, 10), 3),
    }


def name_of(path, data):
    name = data.get("name") if isinstance(data.get("name"), str) else path.stem
    name = re.sub(r"\s*\[(Game|Chat|Mic)\]\s*$", "", name)
    name = re.sub(r"^Music - ", "", name)
    return name.replace("_ ", ": ").strip()[:48]


def convert(path):
    data = json.loads(path.read_text())
    eq = (data.get("data") or data).get("parametricEQ") or {}
    filters = [eq[k] for k in sorted((k for k in eq if k.startswith("filter")), key=lambda k: int(k[6:]))]
    on = [f for f in filters if f.get("enabled")]
    kept = [band(f) for f in on if f["type"] in KINDS]
    partial = len(kept) != len(on)
    slots = [dict(b) for b in DEFAULTS]
    bells = []
    seen = set()
    for b in kept:
        if b["kind"] != "peak" and b["kind"] not in seen:
            seen.add(b["kind"])
            slots[0 if b["kind"] == "low_shelf" else 3] = b
        else:
            bells.append({**b, "kind": "peak"})
    bells.sort(key=lambda b: b["freqHz"])
    for i, b in zip((1, 2), bells):
        slots[i] = b
    bands = slots + bells[2 : 2 + MAX_BANDS - 4]
    out = {"name": name_of(path, data), "bands": bands}
    if partial:
        out["partial"] = True
    return out


def main():
    root = pathlib.Path(sys.argv[1])
    library = {}
    for key, folder in FOLDERS.items():
        presets = [convert(p) for p in sorted((root / folder).glob("*.json"))]
        presets.sort(key=lambda p: p["name"].lower())
        library[key] = presets
    out = pathlib.Path(__file__).resolve().parent.parent / "src/lib/data/eqLibrary.json"
    out.write_text(json.dumps(library, separators=(",", ":"), ensure_ascii=False) + "\n")
    print({k: len(v) for k, v in library.items()}, "partial:", sum(p.get("partial", False) for v in library.values() for p in v), out.stat().st_size, "bytes")


if __name__ == "__main__":
    main()
