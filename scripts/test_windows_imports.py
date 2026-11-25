#!/usr/bin/env python3
"""Tests for check_windows_imports.py on small DLLs made with clang and lld
(run: python3 -I scripts/test_windows_imports.py). Skipped without them."""
import importlib.util
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

spec = importlib.util.spec_from_file_location("chk", Path(__file__).with_name("check_windows_imports.py"))
c = importlib.util.module_from_spec(spec)
spec.loader.exec_module(c)

if not all(shutil.which(t) for t in ("clang", "lld-link", "llvm-dlltool")):
    print("skip: clang, lld-link and llvm-dlltool are needed")
    sys.exit(0)

work = Path(tempfile.mkdtemp())
fails = []

def check(name, ok):
    print(("ok   - " if ok else "FAIL - ") + name)
    if not ok:
        fails.append(name)

def dll(name, lib, sym):
    src = work / f"{name}.c"
    if lib:
        (work / f"{name}.def").write_text(f"LIBRARY {lib}\nEXPORTS\n{sym}\n")
        subprocess.run(["llvm-dlltool", "-m", "i386:x86-64", "-d", str(work / f"{name}.def"),
                        "-l", str(work / f"{name}-imp.lib")], check=True)
        src.write_text(f"void* {sym}(void);\n__declspec(dllexport) void* entry(void){{return {sym}();}}\n")
        libs = [str(work / f"{name}-imp.lib")]
    else:
        src.write_text("__declspec(dllexport) int entry(void){return 1;}\n")
        libs = []
    subprocess.run(["clang", "--target=x86_64-pc-windows-msvc", "-nostdlib", "-c", str(src),
                    "-o", str(work / f"{name}.o")], check=True)
    subprocess.run(["lld-link", "/dll", "/noentry", "/nodefaultlib", f"/out:{work / name}.dll",
                    str(work / f"{name}.o"), *libs], check=True, capture_output=True)
    return str(work / f"{name}.dll")

plain = dll("plain", None, None)
sysimp = dll("sys", "KERNEL32.dll", "GetTickCount64")
apiset = dll("api", "api-ms-win-core-synch-l1-2-0.dll", "WaitOnAddress")
cxx = dll("cxx", "libstdc++-6.dll", "_Znwm")
wp = dll("wp", "libwinpthread-1.dll", "pthread_create")

check("no imports at all is clean", c.check_imports([plain]) == [])
check("a Windows system import is clean", c.check_imports([sysimp]) == [])
check("an API-set import is clean", c.check_imports([apiset]) == [])
p = c.check_imports([cxx])
check("a C++ runtime import is refused and named", len(p) == 1 and "libstdc++-6.dll" in p[0])
p = c.check_imports([wp])
check("libwinpthread is refused (not a Windows DLL)", len(p) == 1 and "libwinpthread" in p[0])
(work / "x.txt").write_text("text")
check("a file that is not PE is refused", c.check_imports([str(work / "x.txt")]) != [])

inst = r"C:\Program Files\CachyQ Virtual Audio Mixer"
ok_list = work / "ok.txt"
ok_list.write_text("\n".join([
    r"C:\WINDOWS\System32\kernel32.dll", r"C:\Windows\SYSTEM32\ucrtbase.dll",
    r"C:\Windows\WinSxS\amd64_microsoft.windows.common-controls_x\comctl32.dll",
    inst + r"\cachyq-audio-mixer.exe", inst + r"\clap\lsp-plugins.clap",
    r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\1.2\EmbeddedBrowserWebView.dll",
    "", r"C:\Windows\System32\notamodule.txt",
]))
check("loaded: Windows, WebView2 and install-folder modules are clean", c.check_loaded(str(ok_list), inst) == [])
bad_list = work / "bad.txt"
bad_list.write_text(r"C:\Users\x\AppData\Local\Temp\libwinpthread-1.dll" + "\n" + r"C:\Other\thing.dll" + "\n" + r"C:\Program Files\CachyQ Virtual Audio Mixer-evil\x.dll")
check("loaded: DLLs from elsewhere (even a look-alike folder) are refused", len(c.check_loaded(str(bad_list), inst)) == 3)

shutil.rmtree(work, ignore_errors=True)
print("ok" if not fails else f"{len(fails)} failing")
sys.exit(1 if fails else 0)
