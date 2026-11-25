#!/usr/bin/env python3
"""WIN-21's import and loaded-module checks for the Windows build.

    check_windows_imports.py imports FILE...        every import table
    check_windows_imports.py loaded LISTING         the modules a running app loaded

Imports: each shipped PE file may import only DLLs that Windows itself
provides, and no GPL-only library; a MinGW runtime import means the build was
not linked statically, and the file would not load from the install folder.
Loaded modules: the listing (one module path per line, as a process's module
list prints them) may name only files under the Windows directory, the
WebView2 runtime's folder, and the install folder (INSTALL_DIR).

Uses GNU objdump or llvm-objdump (OBJDUMP overrides). Exit 0 when clean.
"""
import os
import re
import subprocess
import sys
from pathlib import Path

# Windows 11 system DLLs (the only supported system, chapter 70 decision 1).
SYSTEM = {
    "kernel32.dll", "kernelbase.dll", "ntdll.dll", "user32.dll", "gdi32.dll",
    "advapi32.dll", "shell32.dll", "shlwapi.dll", "ole32.dll", "oleaut32.dll",
    "rpcrt4.dll", "winmm.dll", "msacm32.dll", "mpr.dll", "d2d1.dll", "dwrite.dll",
    "windowscodecs.dll", "opengl32.dll", "ws2_32.dll", "bcrypt.dll", "version.dll",
    "comdlg32.dll", "comctl32.dll", "imm32.dll", "secur32.dll", "crypt32.dll",
    "dwmapi.dll", "shcore.dll", "setupapi.dll", "msvcrt.dll", "ucrtbase.dll",
    "uxtheme.dll", "wintrust.dll", "cfgmgr32.dll", "devobj.dll", "newdev.dll",
    "powrprof.dll", "psapi.dll", "userenv.dll", "iphlpapi.dll", "netapi32.dll",
    "wininet.dll", "winhttp.dll", "urlmon.dll", "shlwapi.dll", "mmdevapi.dll",
    "avrt.dll", "dbghelp.dll", "tzres.dll", "propsys.dll", "wtsapi32.dll",
    "dxgi.dll", "d3d11.dll", "d3d12.dll", "dcomp.dll", "gdiplus.dll",
    "winspool.drv", "combase.dll", "sechost.dll", "bcryptprimitives.dll",
    "wldp.dll", "ncrypt.dll", "clbcatq.dll", "normaliz.dll", "cabinet.dll",
    "webservices.dll", "hid.dll", "wsock32.dll", "credui.dll",
}
# Name prefixes Windows uses for its API sets (api-ms-win-*, ext-ms-win-*).
SYSTEM_PREFIXES = ("api-ms-win-", "ext-ms-win-", "api-ms-")
# Libraries a GPL-only build would bring in; never allowed.
FORBIDDEN = ("libgcc_s", "libstdc++", "libwinpthread", "libgomp", "libquadmath")


def objdump_tool():
    tool = os.environ.get("OBJDUMP")
    if tool:
        return tool
    for c in ("objdump", "llvm-objdump"):
        if subprocess.run(["sh", "-c", f"command -v {c}"], capture_output=True).returncode == 0:
            return c
    raise SystemExit("check_windows_imports: needs objdump or llvm-objdump")


def imports(path):
    """The DLL names a PE file imports (lower case)."""
    data = Path(path).read_bytes()[:2]
    if data != b"MZ":
        raise ValueError(f"{path} is not a Windows executable image")
    out = subprocess.run([objdump_tool(), "-p", str(path)], capture_output=True, text=True)
    if out.returncode != 0:
        raise ValueError(f"{path}: cannot read the import table")
    names = re.findall(r"^\s*DLL Name:\s*(\S+)", out.stdout, re.M)
    return sorted({n.strip().lower() for n in names})


def is_system(dll):
    return dll.lower() in SYSTEM or dll.lower().startswith(SYSTEM_PREFIXES)


def check_imports(paths):
    problems = []
    for path in paths:
        try:
            names = imports(path)
        except (ValueError, OSError) as e:
            problems.append(str(e))
            continue
        print(f"imports of {Path(path).name}: {', '.join(names) or 'none'}")
        for dll in names:
            stem = dll.rsplit(".", 1)[0]
            if any(stem.startswith(f) for f in FORBIDDEN):
                problems.append(f"{Path(path).name} imports {dll}: a GPL-only or MinGW runtime library")
            elif not is_system(dll):
                problems.append(f"{Path(path).name} imports {dll}, which Windows does not provide")
    return problems


def norm(path):
    """A Windows path in one comparable form, on any host."""
    return path.strip().strip('"').replace("/", "\\").lower()


# Where modules that are not ours may legitimately come from: Windows itself,
# and the WebView2 runtime the app loads from the system (chapter 70 §6: not
# linked into the app, run from the machine's own copy).
SYSTEM_DIRS = ("c:\\windows\\",)
WEBVIEW2_DIRS = (
    "c:\\program files (x86)\\microsoft\\edgewebview\\",
    "c:\\program files\\microsoft\\edgewebview\\",
)


def check_loaded(listing, install_dir):
    """Modules a running app loaded: each must come from Windows, from the
    WebView2 runtime or from the install folder."""
    problems = []
    install = norm(install_dir).rstrip("\\") + "\\" if install_dir else None
    for line in Path(listing).read_text(encoding="utf-8", errors="replace").splitlines():
        entry = norm(line)
        if not entry or not re.search(r"\.(dll|exe|clap|node|pyd)$", entry):
            continue
        if entry.startswith(SYSTEM_DIRS) or entry.startswith(WEBVIEW2_DIRS):
            continue
        if install and entry.startswith(install):
            continue
        if "\\" not in entry and is_system(entry):
            continue  # a bare module name, as some listings give
        problems.append(f"loaded {line.strip()}: not from Windows, the WebView2 runtime or the install folder")
    return problems


def main(argv):
    if len(argv) >= 2 and argv[1] == "imports":
        problems = check_imports(argv[2:])
    elif len(argv) == 3 and argv[1] == "loaded":
        problems = check_loaded(argv[2], os.environ.get("INSTALL_DIR"))
    else:
        print(__doc__)
        return 2
    for p in problems:
        print("WIN-21:", p)
    if not problems:
        print("WIN-21 imports and loaded modules: ok")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
