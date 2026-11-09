#!/usr/bin/env bash
# GATE-7, last clause: no shared library the binary loads, directly or through
# another library, may be GPL-only.
#
#   scripts/check-needed.sh [binary]                 host libraries (default: the release binary)
#   scripts/check-needed.sh --flatpak [build-dir]    libraries inside the Flatpak build tree
#                                                    (default build/flatpak/build)
#
# Prints the direct NEEDED entries and the full list ldd resolves, then fails
# when any soname matches the deny list below (libraries known to be GPL-only,
# or to pull in one). Everything else is listed for the human record in the
# notes: libdbus-1 is AFL-2.1 OR GPL-2.0-or-later (not GPL-only, allowed); the
# GTK, WebKitGTK, GLib, cairo, libsoup and glibc libraries are LGPL and are
# loaded dynamically from their own files, which 00-rules.md allows.
set -euo pipefail
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)

# Sonames that must never appear: the Ayatana/appindicator tray stack
# (libayatana-indicator is GPL-3.0-only), dbusmenu-gtk, readline (GPL-3.0+) and gdbm.
DENY='libayatana|libappindicator|libindicator|libdbusmenu|libreadline|libgdbm'

if [ "${1:-}" = "--flatpak" ]; then
    dir=${2:-$ROOT/build/flatpak/build}
    run() { flatpak-builder --run "$dir" "$ROOT/packaging/flatpak/io.github.LettuceVibe.CachyQ.yml" "$@"; }
    bin=/app/bin/cachyq-audio-mixer
    needed=$(run readelf -d "$bin" 2>/dev/null || readelf -d "$dir/files/bin/cachyq-audio-mixer")
    all=$(run ldd "$bin")
else
    bin=${1:-$ROOT/target/release/cachyq-audio-mixer}
    needed=$(readelf -d "$bin")
    all=$(ldd "$bin")
fi

echo "direct NEEDED:"
echo "$needed" | sed -n 's/.*Shared library: \[\(.*\)\]/  \1/p'
echo "all resolved libraries:"
echo "$all" | awk '{print "  " $1}' | sort -u

if echo "$needed
$all" | grep -Ei "$DENY" >/dev/null; then
    echo "GATE-7 NEEDED check: FAIL, a denied library is loaded:" >&2
    echo "$needed
$all" | grep -Ei "$DENY" | sort -u >&2
    exit 1
fi
echo "GATE-7 NEEDED check: ok (no denied library)"
