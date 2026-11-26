#!/usr/bin/env bash
# Runs the installer's driver step (installer-driver-step.nsh) in a small
# installer against stand-ins for cachyq-drvsetup.exe, silently (/S), and
# checks the installer's exit code. Windows only (MSYS2 shell); touches no
# driver. makensis comes from MAKENSIS, or Tauri's cache after one
# `cargo tauri build`.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
nsis="${MAKENSIS:-$(cygpath -u "$LOCALAPPDATA")/tauri/NSIS/makensis.exe}"
[ -x "$nsis" ] || { echo "makensis not found: set MAKENSIS" >&2; exit 2; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
win() { cygpath -w "$1"; }

fail=0
check() { # NAME EXPECTED_EXIT EXPECT_REACHED EXPECT_REBOOT STUB
  local name=$1 want=$2 reached=$3 reboot=$4 stub=$5
  rm -f reached.txt reboot.txt shortcut1.lnk shortcut2.lnk
  "$nsis" -V1 "-DSTUB=$stub" "-DOUT=$(win "$work/driver-step-test.exe")" "$(win "$here/test/driver-step-test.nsi")" >/dev/null || { echo "FAIL $name: could not build the test installer"; fail=1; return; }
  ./driver-step-test.exe /S
  local got=$?
  local r=no b=no
  [ -f reached.txt ] && r=yes
  [ -f reboot.txt ] && b=yes
  # The template's shortcuts stay when the step passes and go when it fails.
  local l=no
  [ -f shortcut1.lnk ] && [ -f shortcut2.lnk ] && l=yes
  local wantl=no
  [ "$reached" = yes ] && wantl=yes
  if [ "$got" = "$want" ] && [ "$r" = "$reached" ] && [ "$b" = "$reboot" ] && [ "$l" = "$wantl" ]; then
    echo "ok   $name: exit $got, reached $r, reboot $b, shortcuts kept $l"
  else
    echo "FAIL $name: exit $got (want $want), reached $r (want $reached), reboot $b (want $reboot), shortcuts kept $l (want $wantl)"
    fail=1
  fi
}

for code in 0 3010 1 5; do
  "$nsis" -V1 "-DCODE=$code" "-DOUT=$(win "$work/stub-$code.exe")" "$(win "$here/test/stub.nsi")" >/dev/null || { echo "could not build stub $code" >&2; exit 2; }
done
check "helper ends 0"          0 yes no  stub-0.exe
check "helper ends 3010"       0 yes yes stub-3010.exe
check "helper ends 1"          3 no  no  stub-1.exe
check "helper ends 5"          3 no  no  stub-5.exe
check "helper missing"         3 no  no  no-such-helper.exe
exit $fail
