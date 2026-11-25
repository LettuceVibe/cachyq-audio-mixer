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
# The Windows build's notices (chapter 70 §6): the same rules and the same
# Rust list, for the crates the Windows install ships. The installer copies
# this file to the install folder as THIRD-PARTY-NOTICES.md.
OUT_WINDOWS = ROOT / "THIRD-PARTY-NOTICES.windows.md"
SHELL_PACKAGE = "cachyq-audio-mixer"
TARGET = "x86_64-unknown-linux-gnu"
TARGET_WINDOWS = "x86_64-pc-windows-msvc"
# The packages whose trees make up each Windows executable. The helper is its
# own crate (W4): only it may link com-policy-config (WIN-21).
WINDOWS_ROOTS = ["cachyq-audio-mixer", "cachyq-policy-helper", "cachyq-drvsetup"]
POLICY_CRATE = "com-policy-config"
POLICY_HELPER = "cachyq-policy-helper"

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

def rust_packages(target=TARGET):
    """Shipped crates and build-only crates, as cargo resolves them for the
    release build of the shell (its real feature set, for `target`)."""
    meta = json.loads(
        run("cargo", "metadata", "--format-version", "1", "--locked",
            "--filter-platform", target)
    )
    by_key = {(p["name"], p["version"]): p for p in meta["packages"] if p["source"]}

    def tree(edges, roots=(SHELL_PACKAGE,)):
        keys = set()
        for root in roots:
            # The app's real feature set; the helper and drvsetup have no tauri.
            feats = ["--features", "tauri/custom-protocol"] if root == SHELL_PACKAGE else []
            text = run(
                "cargo", "tree", "--locked", "-p", root, *feats, "--target", target,
                "-e", edges, "--prefix", "none", "--format", "{p}",
            )
            for line in text.splitlines():
                m = re.match(r"(\S+) v(\S+)", line)
                if m and (m.group(1), m.group(2)) in by_key:
                    keys.add((m.group(1), m.group(2)))
        return keys

    if target == TARGET_WINDOWS:
        names = {p["name"] for p in meta["packages"]}
        roots = [r for r in WINDOWS_ROOTS if r in names]
        shipped = tree("normal", roots)
        build = tree("normal,build", roots) - shipped
    else:
        shipped = tree("normal")
        build = tree("normal,build") - shipped
    pick = lambda keys: [by_key[k] for k in sorted(keys)]
    return pick(shipped), pick(build)


def policy_check(target=TARGET_WINDOWS):
    """WIN-21: com-policy-config is linked only by the takeover helper. Returns
    (problems, note). Nothing to check until the helper crate exists."""
    names = {p["name"] for p in json.loads(
        run("cargo", "metadata", "--format-version", "1", "--locked",
            "--filter-platform", target))["packages"]}
    if POLICY_HELPER not in names:
        return [], f"{POLICY_HELPER} is not in the workspace yet: the policy check waits for it"
    if POLICY_CRATE not in names:
        return [f"{POLICY_HELPER} does not depend on {POLICY_CRATE}"], ""
    problems = []
    for root in WINDOWS_ROOTS:
        if root not in names:
            continue
        try:
            text = run("cargo", "tree", "--locked", "-p", root, "--target", target,
                       "-i", POLICY_CRATE, "--prefix", "none", "--format", "{p}")
        except subprocess.CalledProcessError:
            text = ""  # not in this root's tree
        users = {m.group(1) for m in (re.match(r"(\S+) v", l) for l in text.splitlines()) if m}
        linked = root in users
        if root == POLICY_HELPER and not linked:
            problems.append(f"{POLICY_HELPER} does not link {POLICY_CRATE}")
        if root != POLICY_HELPER and linked:
            problems.append(f"{root} links {POLICY_CRATE} (WIN-21: only the helper may)")
    return problems, ""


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

def build(windows=False):
    problems = []
    rust, rust_build = rust_packages(TARGET_WINDOWS if windows else TARGET)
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
    if windows:
        w("## Components the Windows install adds\n")
        w("Each is shipped as a separate file, loaded from the install folder "
          "or run by the installer; none is linked into the app's executable "
          "except where a row says so.\n")
        w("| Component | Licence | How it ships |\n|---|---|---|")
        w("| LSP plug-ins, CLAP bundle (`clap\\lsp-plugins.clap`), built unmodified from lsp-plugins 1.2.37 | LGPL-3.0-or-later | its own file, loaded by full path; the LGPL texts and a written source offer sit beside it |")
        w("| CachyQ audio driver (`driver\\cachyqvad.*`) | PolyForm-Noncommercial-1.0.0 (the app's own) | its own package, installed by `cachyq-drvsetup`; written from Microsoft's documentation alone, no sample code |")
        w("| WDK headers and libraries (linked into the driver) | Microsoft's WDK licence | build tool; the driver package carries no other Microsoft code |")
        w("| WebView2 Evergreen bootstrapper | Microsoft's runtime terms | run by the installer; not part of the app |")
        w("| NSIS installer stub | zlib/libpng | the installer's own code |")
        w("")
        w(f"`{POLICY_CRATE}` (MIT) is linked only into `{POLICY_HELPER}`, the takeover helper (its own executable, `cachyq-audio-mixer-policy.exe`); the app's executable does not link it (WIN-21).\n")
    else:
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
    args = sys.argv[1:]
    windows = "--windows" in args
    args = [a for a in args if a != "--windows"]
    if len(args) != 1 or args[0] not in ("generate", "check"):
        print(__doc__)
        return 2
    out = OUT_WINDOWS if windows else OUT
    name = out.name
    text, problems = build(windows)
    if windows:
        # WIN-21's policy rule; the note says when it cannot run yet.
        p, note = policy_check()
        problems += p
        if note:
            print("note:", note)
    if args[0] == "generate":
        if problems:
            print("licence problems (file not written):", *problems, sep="\n  ")
            return 1
        out.write_text(text, encoding="utf-8")
        print(f"wrote {name}")
        return 0
    status = 0
    if problems:
        print("GATE-7: licences outside the allow-list:", *problems, sep="\n  ")
        status = 1
    current = out.read_text(encoding="utf-8") if out.exists() else ""
    if current != text:
        print(f"GATE-7: {name} is out of date; run `make notices`" +
              (" (Windows: `make notices-windows`)" if windows else ""))
        status = 1
    if status == 0:
        print(f"GATE-7 licences: ok, {name} is current")
    return status


if __name__ == "__main__":
    sys.exit(main())
