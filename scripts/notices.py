#!/usr/bin/env python3
"""Licence check and third-party notices (GATE-7).

    scripts/notices.py generate   write THIRD-PARTY-NOTICES.md
    scripts/notices.py check      fail if a shipped dependency has a licence
                                  outside the allow-list, or if the committed
                                  THIRD-PARTY-NOTICES.md is out of date

What counts as shipped: the crates the desktop shell package links on Linux
(normal dependencies, transitively; build-only tools are listed but not
limited) and every production npm package of the interface. The output is
deterministic: no dates, no absolute paths, sorted.

Needs cargo and pnpm on PATH, plus a populated cargo registry and node_modules
(run `cargo fetch` / `pnpm install --frozen-lockfile` first). Standard library
only; run with `python3 -I`.
"""
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD-PARTY-NOTICES.md"
SHELL_PACKAGE = "cachyq-audio-mixer"
TARGET = "x86_64-unknown-linux-gnu"

# SPDX ids 00-rules.md lets into the binary or the interface.
ALLOWED = {
    "MIT", "MIT-0", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib",
    "0BSD", "Unlicense", "CC0-1.0", "BSL-1.0", "Unicode-3.0",
    "Unicode-DFS-2016", "MPL-2.0",
}
# Exceptions to a licence that do not change whether it is allowed.
ALLOWED_EXCEPTIONS = {"LLVM-exception"}

LICENCE_FILE = re.compile(
    r"^(licen[cs]e|copying|unlicense|notice|copyright)([-_.].*)?$", re.I
)

# Bundled fonts: (name, files, licence, licence file as the font project
# publishes it, note). The copyright lines head each licence file.
FONTS = [
    ("Inter 4.001", "InterVariable.woff2", "OFL-1.1",
     "licenses/fonts/Inter-OFL.txt", ""),
    ("JetBrains Mono 2.304", "JetBrainsMono-Regular.woff2, -Medium.woff2, -Bold.woff2",
     "OFL-1.1", "licenses/fonts/JetBrainsMono-OFL.txt",
     "A modified version, as the licence allows: the Nerd Fonts patched build "
     "(\"JetBrainsMono NFM\", Nerd Fonts 3.4.0), reduced to the characters the "
     "interface uses. No icon glyphs remain, so no icon-set licence applies."),
]


def run(*cmd, cwd=ROOT):
    return subprocess.run(
        cmd, cwd=cwd, check=True, capture_output=True, text=True
    ).stdout


# ---- SPDX expressions ------------------------------------------------------

def tokenize(expr):
    expr = expr.replace("/", " OR ")
    return re.findall(r"\(|\)|[^\s()]+", expr)


def allowed_expr(expr):
    """True when the expression offers at least one allowed way to comply."""
    toks = tokenize(expr)
    if not toks:
        return False
    pos = 0

    def peek():
        return toks[pos] if pos < len(toks) else None

    def take():
        nonlocal pos
        pos += 1
        return toks[pos - 1]

    def atom():
        t = take()
        if t == "(":
            v = parse_or()
            take()  # ")"
            return v
        ok = t.rstrip("+") in ALLOWED or t in ALLOWED
        if peek() == "WITH":
            take()
            ok = ok and take() in ALLOWED_EXCEPTIONS
        return ok

    def parse_and():
        v = atom()
        while peek() == "AND":
            take()
            v = atom() and v
        return v

    def parse_or():
        v = parse_and()
        while peek() == "OR":
            take()
            v = parse_and() or v
        return v

    return parse_or()


# ---- Rust ------------------------------------------------------------------

def rust_packages():
    """Shipped crates and build-only crates, as cargo resolves them for the
    release build of the shell (its real feature set, Linux target)."""
    meta = json.loads(
        run("cargo", "metadata", "--format-version", "1", "--locked",
            "--filter-platform", TARGET)
    )
    by_key = {(p["name"], p["version"]): p for p in meta["packages"] if p["source"]}

    def tree(edges):
        text = run(
            "cargo", "tree", "--locked", "-p", SHELL_PACKAGE,
            "--features", "tauri/custom-protocol", "--target", TARGET,
            "-e", edges, "--prefix", "none", "--format", "{p}",
        )
        keys = set()
        for line in text.splitlines():
            m = re.match(r"(\S+) v(\S+)", line)
            if m and (m.group(1), m.group(2)) in by_key:
                keys.add((m.group(1), m.group(2)))
        return keys

    shipped = tree("normal")
    build = tree("normal,build") - shipped
    pick = lambda keys: [by_key[k] for k in sorted(keys)]
    return pick(shipped), pick(build)


def licence_files(directory):
    out = []
    for f in sorted(Path(directory).iterdir()):
        if f.is_file() and LICENCE_FILE.match(f.name):
            out.append(f)
    return out


def read_text(path):
    return path.read_text(encoding="utf-8", errors="replace").strip("\n") + "\n"


# ---- npm -------------------------------------------------------------------

def npm_packages():
    data = json.loads(run("pnpm", "licenses", "list", "--prod", "--json"))
    out = []
    for lic, entries in data.items():
        for e in entries:
            for version, path in zip(e["versions"], e["paths"]):
                out.append(
                    {"name": e["name"], "version": version, "license": lic,
                     "path": path}
                )
    return sorted(out, key=lambda p: (p["name"], p["version"]))


# ---- the document ----------------------------------------------------------

def build():
    problems = []
    rust, rust_build = rust_packages()
    npm = npm_packages()

    items = []  # (ecosystem, name, version, licence, [texts])
    for p in rust:
        lic = p["license"]
        if not lic:
            problems.append(f"crate {p['name']} {p['version']}: no licence field")
            lic = "UNKNOWN"
        elif not allowed_expr(lic):
            problems.append(f"crate {p['name']} {p['version']}: {lic}")
        files = licence_files(Path(p["manifest_path"]).parent)
        items.append(("crate", p["name"], p["version"], lic,
                      [read_text(f) for f in files]))
    for p in npm:
        if not allowed_expr(p["license"]):
            problems.append(f"npm {p['name']} {p['version']}: {p['license']}")
        files = licence_files(p["path"])
        items.append(("npm", p["name"], p["version"], p["license"],
                      [read_text(f) for f in files]))
    for p in rust_build:
        if not p["license"] or not allowed_expr(p["license"]):
            print(f"note: build-only crate {p['name']} {p['version']}: "
                  f"{p['license']} (not limited)", file=sys.stderr)

    # Group identical licence texts so each is printed once.
    groups = {}
    nofile = []
    for eco, name, ver, lic, texts in items:
        if not texts:
            nofile.append((eco, name, ver, lic))
            continue
        for t in texts:
            h = hashlib.sha256(t.encode()).hexdigest()
            groups.setdefault(h, {"text": t, "who": []})["who"].append(
                f"{name} {ver}")
    ordered = sorted(groups.values(), key=lambda g: (-len(g["who"]), g["who"][0]))

    L = []
    w = L.append
    w("# Third-party notices\n")
    w("CachyQ Virtual Audio Mixer includes the software below. Each component "
      "is under the licence named next to it; the full licence texts follow "
      "the list. This file is generated by `make notices` from `Cargo.lock` "
      "and the interface's production dependencies. Do not edit it by hand.\n")
    w("## Rust crates\n")
    w("| Crate | Version | Licence |\n|---|---|---|")
    for eco, name, ver, lic, _ in items:
        if eco == "crate":
            w(f"| {name} | {ver} | {lic} |")
    w("\n## Interface packages (npm)\n")
    w("| Package | Version | Licence |\n|---|---|---|")
    for eco, name, ver, lic, _ in items:
        if eco == "npm":
            w(f"| {name} | {ver} | {lic} |")
    w("\n## Fonts\n")
    w("| Font | Files | Licence |\n|---|---|---|")
    for name, files, lic, _, _ in FONTS:
        w(f"| {name} | {files} | {lic} |")
    w("")
    for name, _, lic, path, note in FONTS:
        w(f"### {name} ({lic})\n")
        if note:
            w(f"{note}\n")
        w("```text")
        w(read_text(ROOT / path).rstrip("\n"))
        w("```\n")
    w("## Libraries and plug-ins the Flatpak adds\n")
    w("The Flatpak build also contains PipeWire's client library and modules "
      "(MIT), lilv, serd, sord, sratom and zix (ISC), the LV2 headers (ISC), "
      "the LSP plug-ins (LGPL-3.0-or-later, loaded from their own files) and "
      "the GNOME runtime (GTK, WebKitGTK and others, LGPL and similar, loaded "
      "as shared libraries). flatpak-builder installs each module's own "
      "licence files under `/app/share/licenses/`.\n")
    if nofile:
        w("## Components that ship no licence file\n")
        w("These packages declare their licence in their metadata but include "
          "no licence file in the published archive.\n")
        w("| Component | Version | Declared licence |\n|---|---|---|")
        for eco, name, ver, lic in nofile:
            w(f"| {name} | {ver} | {lic} |")
        w("")
    w("## Licence texts\n")
    for g in ordered:
        who = ", ".join(g["who"])
        w(f"### Used by: {who}\n")
        w("```text")
        w(g["text"].rstrip("\n"))
        w("```\n")
    return "\n".join(L), problems


def main():
    if len(sys.argv) != 2 or sys.argv[1] not in ("generate", "check"):
        print(__doc__)
        return 2
    text, problems = build()
    if sys.argv[1] == "generate":
        if problems:
            print("licence problems (file not written):", *problems, sep="\n  ")
            return 1
        OUT.write_text(text, encoding="utf-8")
        print(f"wrote {OUT.name}")
        return 0
    status = 0
    if problems:
        print("GATE-7: licences outside the allow-list:", *problems, sep="\n  ")
        status = 1
    current = OUT.read_text(encoding="utf-8") if OUT.exists() else ""
    if current != text:
        print("GATE-7: THIRD-PARTY-NOTICES.md is out of date; run `make notices`")
        status = 1
    if status == 0:
        print("GATE-7 licences: ok, THIRD-PARTY-NOTICES.md is current")
    return status


if __name__ == "__main__":
    sys.exit(main())
