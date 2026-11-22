#!/usr/bin/env bash
# Checks a built LSP CLAP bundle (a 64-bit Windows DLL):
#   * it is a PE file that exports `clap_entry`;
#   * every DLL it imports is one Windows itself provides. A MinGW runtime
#     (libstdc++, libgcc, libwinpthread) in the list means the build was not
#     linked statically, and the bundle would not load from the install
#     folder: that is a failure, not something to ship around.
# Works with GNU objdump (MSYS2) or llvm-objdump. Prints the imports it saw.
set -u
file=${1:-}
[ -n "$file" ] && [ -f "$file" ] || { echo "verify: no such file: ${file:-<none>}" >&2; exit 2; }

objdump=${OBJDUMP:-}
if [ -z "$objdump" ]; then
  for c in objdump llvm-objdump; do command -v "$c" >/dev/null && { objdump=$c; break; }; done
fi
[ -n "$objdump" ] || { echo "verify: needs objdump or llvm-objdump" >&2; exit 2; }

# MZ header, then a dump the tool can read.
[ "$(head -c 2 "$file")" = "MZ" ] || { echo "verify: $file is not a Windows executable image" >&2; exit 1; }
dump=$("$objdump" -p "$file" 2>/dev/null) || { echo "verify: $objdump cannot read $file" >&2; exit 1; }

if ! printf '%s\n' "$dump" | grep -Eq '(^|[[:space:]])clap_entry([[:space:]]|$)'; then
  echo "verify: $file does not export clap_entry" >&2; exit 1
fi

imports=$(printf '%s\n' "$dump" | sed -n 's/^[[:space:]]*DLL Name:[[:space:]]*//p' | tr -d '\r' | sort -u)

# DLLs that ship with Windows 11 (the only supported system, spec 70 decision 1).
is_system() {
  case $(printf '%s' "$1" | tr 'A-Z' 'a-z') in
    kernel32.dll|kernelbase.dll|ntdll.dll|user32.dll|gdi32.dll|advapi32.dll|shell32.dll|shlwapi.dll|\
    ole32.dll|oleaut32.dll|rpcrt4.dll|winmm.dll|msacm32.dll|mpr.dll|d2d1.dll|dwrite.dll|\
    windowscodecs.dll|opengl32.dll|ws2_32.dll|bcrypt.dll|version.dll|comdlg32.dll|comctl32.dll|\
    imm32.dll|secur32.dll|crypt32.dll|dwmapi.dll|shcore.dll|setupapi.dll|msvcrt.dll|ucrtbase.dll|\
    api-ms-win-*.dll) return 0 ;;
  esac
  return 1
}

bad=0
echo "imports of $(basename "$file"):"
while IFS= read -r dll; do
  [ -n "$dll" ] || continue
  if is_system "$dll"; then echo "  $dll"
  else echo "  $dll   <-- not a Windows system DLL" >&2; bad=1; fi
done <<< "$imports"

if [ $bad -ne 0 ]; then
  echo "verify: $file needs libraries that are not part of Windows; link them statically." >&2
  exit 1
fi
echo "verify: $(basename "$file") exports clap_entry and imports only Windows DLLs."
