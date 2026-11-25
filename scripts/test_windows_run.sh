#!/usr/bin/env bash
# Tests for windows-test-run.sh on any machine: uname, tasklist, cygpath and
# cargo are stand-ins on the PATH, so the checks before the run, the
# environment the tests get, the order of the runs and the clean-up are
# checked without Windows. The guarded tests themselves run only on the
# test machine (`make test-windows`).
set -u
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail=0
pass() { echo "ok   - $1"; }
bad()  { echo "FAIL - $1"; fail=1; }

stubs=$work/bin
mkdir -p "$stubs" "$work/temp"
cat > "$stubs/uname" <<'EOF'
#!/bin/sh
echo "${FAKE_UNAME:-MINGW64_NT-10.0-26100}"
EOF
# tasklist: answers from FAKE_EXPLORER_SESSION (empty: not running) and
# FAKE_APP_RUNNING; records its arguments to see they reached it unmangled.
cat > "$stubs/tasklist" <<'EOF'
#!/bin/sh
echo "$*" >> "$FAKE_LOG.tasklist"
case "$*" in
  *"eq explorer.exe"*)
    [ -n "${FAKE_EXPLORER_SESSION:-}" ] && echo "\"explorer.exe\",\"4242\",\"$FAKE_EXPLORER_SESSION\",\"1\",\"98,000 K\"" ;;
  *"eq cachyq-audio-mixer.exe"*)
    [ "${FAKE_APP_RUNNING:-0}" = 1 ] && echo '"cachyq-audio-mixer.exe","777","Console","1","50,000 K"' ;;
esac
EOF
cat > "$stubs/cygpath" <<'EOF'
#!/bin/sh
echo "C:\\fake$2"
EOF
# cargo: records each call with the guard variables and whether the test
# folder exists while it runs; FAKE_CARGO_FAIL fails the call whose
# arguments contain it.
cat > "$stubs/cargo" <<'EOF'
#!/bin/sh
dir=${CACHYQ_CONFIG_DIR#C:\\fake}
[ -d "$dir" ] && there=yes || there=no
echo "args=$* daemon=${CACHYQ_TEST_DAEMON:-} driver=${CACHYQ_TEST_DRIVER:-} dir=$CACHYQ_CONFIG_DIR exists=$there" >> "$FAKE_LOG.cargo"
echo "$dir" > "$FAKE_LOG.dir"
case "$*" in *"${FAKE_CARGO_FAIL:-no such run}"*) exit 101 ;; esac
exit 0
EOF
chmod +x "$stubs"/*
mkdir -p "$work/other"
{ echo '#!/bin/sh'; echo 'echo mine >> "$FAKE_LOG.mine"'; } > "$work/other/my-cargo"
chmod +x "$work/other/my-cargo"

run() { # name, env assignments...
  local name=$1; shift
  rm -f "$work/$name".*
  env PATH="$stubs:$PATH" TEMP="$work/temp" FAKE_LOG="$work/$name" "$@" \
    bash "$here/windows-test-run.sh" > "$work/$name.out" 2>&1
}

run linux FAKE_UNAME=Linux FAKE_EXPLORER_SESSION=Console
code=$?
if [ $code = 2 ] && grep -q "Windows only" "$work/linux.out" && [ ! -e "$work/linux.cargo" ]; then
  pass "anywhere but Windows it stops before running anything"
else bad "Linux: exit $code, $(cat "$work/linux.out")"; fi

run nobody FAKE_EXPLORER_SESSION=
code=$?
if [ $code = 2 ] && grep -q "nobody is logged on" "$work/nobody.out" && [ ! -e "$work/nobody.cargo" ]; then
  pass "with nobody logged on at the desktop it refuses"
else bad "nobody logged on: exit $code, $(cat "$work/nobody.out")"; fi

run remote FAKE_EXPLORER_SESSION=RDP-Tcp#0
code=$?
if [ $code = 2 ] && [ ! -e "$work/remote.cargo" ]; then
  pass "an explorer outside the Console session does not count"
else bad "RDP session: exit $code"; fi

run app FAKE_EXPLORER_SESSION=Console FAKE_APP_RUNNING=1
code=$?
if [ $code = 2 ] && grep -q "is running" "$work/app.out" && [ ! -e "$work/app.cargo" ]; then
  pass "with the app running it refuses (the control handle opens once)"
else bad "app running: exit $code, $(cat "$work/app.out")"; fi

run good FAKE_EXPLORER_SESSION=Console
code=$?
calls=$(wc -l < "$work/good.cargo" 2>/dev/null || echo 0)
dir=$(cat "$work/good.dir" 2>/dev/null)
if [ $code = 0 ] && [ "$calls" = 2 ]; then pass "it runs both guarded runs and passes"
else bad "good run: exit $code, $calls cargo calls"; cat "$work/good.out"; fi
if [ "$(grep -c 'daemon=1 driver=1' "$work/good.cargo")" = 2 ]; then
  pass "every run gets CACHYQ_TEST_DAEMON=1 and CACHYQ_TEST_DRIVER=1"
else bad "guard variables: $(cat "$work/good.cargo")"; fi
case "$dir" in
  "$work/temp/cachyq-audio-mixer-test."*) pass "the configuration folder is under TEMP and has the marker" ;;
  *) bad "configuration folder $dir" ;;
esac
if grep -q 'dir=C:\\fake' "$work/good.cargo" && [ "$(grep -c 'exists=yes' "$work/good.cargo")" = 2 ]; then
  pass "CACHYQ_CONFIG_DIR is the Windows form of a folder that exists during the run"
else bad "config dir: $(cat "$work/good.cargo")"; fi
if [ -n "$dir" ] && [ ! -e "$dir" ]; then pass "the folder is removed afterwards"
else bad "the folder $dir is left behind"; fi
first=$(sed -n 1p "$work/good.cargo"); second=$(sed -n 2p "$work/good.cargo")
if [[ $first == *"-p cachyq-vadctl --test win_driver"* && $second == *"-p cachyq-engine --test rack_order --test profile_rename"* ]] &&
   [[ $first == *"-- --ignored --test-threads=1"* && $second == *"-- --ignored --test-threads=1"* ]]; then
  pass "the driver's tests, then the two kept whole-engine tests, ignored ones only, one at a time"
else bad "runs: $first / $second"; fi
if grep -q '^/fi imagename eq explorer.exe /fo csv /nh$' "$work/good.tasklist"; then
  pass "tasklist gets its switches as written"
else bad "tasklist args: $(cat "$work/good.tasklist")"; fi

run failing FAKE_EXPLORER_SESSION=Console FAKE_CARGO_FAIL=cachyq-vadctl
code=$?
calls=$(wc -l < "$work/failing.cargo" 2>/dev/null || echo 0)
if [ $code = 1 ] && [ "$calls" = 2 ]; then pass "a failing run fails the whole, and the next still runs"
else bad "failing run: exit $code, $calls cargo calls"; fi

run cargo_var FAKE_EXPLORER_SESSION=Console CARGO="$work/other/my-cargo"
if [ "$(wc -l < "$work/cargo_var.mine" 2>/dev/null || echo 0)" = 2 ] && [ ! -e "$work/cargo_var.cargo" ]; then pass "CARGO picks the cargo binary"
else bad "CARGO not used"; fi

exit $fail
