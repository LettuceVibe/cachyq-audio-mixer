#!/usr/bin/env bash
# The guarded Windows run (tier V, chapter 90 §9; chapter 70 §2.9): the tests
# that open the real driver and create real endpoints, one at a time, on the
# test machine. Runs in an MSYS2 or Git Bash shell on Windows (`make
# test-windows`); anywhere else it stops at once.
#
# Before running anything it checks:
#   - someone is logged on at the desktop (explorer.exe in the Console
#     session): without that, Windows passes only silence through streams;
#   - the app is not running: the driver's control handle opens once.
# Then it makes a fresh configuration folder under the temporary folder
# whose name has the test marker, exports CACHYQ_TEST_DAEMON=1 (the kept
# helper's guard), CACHYQ_TEST_DRIVER=1 and CACHYQ_CONFIG_DIR, runs every
# guarded test single-threaded, and removes the folder.
#
# CARGO overrides the cargo binary (over ssh it is not on the PATH).
set -uo pipefail
cd "$(dirname "$0")/.."

readonly MARKER="cachyq-audio-mixer-test."
readonly APP_EXE="cachyq-audio-mixer.exe"
cargo=${CARGO:-cargo}

# Each run: a crate and its guarded test targets. They run in this order,
# each single-threaded, all of them even when one fails.
RUNS=(
  "-p cachyq-vadctl --test win_driver"
  "-p cachyq-engine --test rack_order --test profile_rename"
)

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) ;;
  *) echo "test-windows: Windows only (an MSYS2 or Git Bash shell on the test machine)" >&2; exit 2 ;;
esac

# MSYS2 rewrites arguments that look like paths (/fi, /nh); these are
# tasklist's own switches.
tasks() { MSYS2_ARG_CONV_EXCL='*' tasklist /fi "imagename eq $1" /fo csv /nh 2>/dev/null; }

# CSV columns: image, PID, session name, session number, memory.
if ! tasks explorer.exe | grep -qi '^"explorer.exe","[0-9]*","Console"'; then
  echo "test-windows: nobody is logged on at the desktop (no explorer.exe in the Console session)." >&2
  echo "  Streams opened without a desktop session pass only silence. Log on at the machine, then run again." >&2
  exit 2
fi
if tasks "$APP_EXE" | grep -qi "^\"$APP_EXE\""; then
  echo "test-windows: $APP_EXE is running; it holds the driver's control handle. Quit it first." >&2
  exit 2
fi

temp=${TEMP:-${TMP:-/tmp}}
dir=$(mktemp -d "$temp/${MARKER}XXXXXX") || { echo "test-windows: cannot make the test folder" >&2; exit 1; }
cleanup() { case "$dir" in *"$MARKER"*) rm -rf "$dir" ;; esac; }
trap cleanup EXIT
if command -v cygpath >/dev/null; then
  win_dir=$(cygpath -w "$dir")
else
  win_dir=$dir
fi

export CACHYQ_TEST_DAEMON=1 CACHYQ_TEST_DRIVER=1 CACHYQ_CONFIG_DIR="$win_dir"
echo "test-windows: configuration folder $win_dir"

status=0
for run in "${RUNS[@]}"; do
  echo "== cargo test $run"
  # shellcheck disable=SC2086 # each run is a list of words
  "$cargo" test $run --no-fail-fast -- --ignored --test-threads=1 || status=1
done
exit $status
