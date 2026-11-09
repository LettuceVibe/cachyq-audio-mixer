#!/usr/bin/env bash
# Runs a command against a private, throwaway PipeWire daemon (chapter 20 §17,
# chapter 90 §7). Nothing here talks to the desktop's own PipeWire session.
#
#   scripts/pw-test-daemon.sh [--variant H0|H1|H2|H3|H4] [--] command [args…]
#
# Variants (chapter 90 §7.3):
#   H0  null stereo sink, no session manager (default)
#   H1  H0 plus a `default` metadata object
#   H2  H1 plus a mono null source
#   H3  H1 without the null sink
#   H4  H0 plus a private WirePlumber
#
# The command gets XDG_RUNTIME_DIR, XDG_CONFIG_HOME and PIPEWIRE_REMOTE
# pointing at the private daemon, CACHYQ_TEST_DAEMON=1, CACHYQ_TEST_VARIANT,
# CACHYQ_TEST_SINK and CACHYQ_TEST_SOURCE. Its exit status is the script's.
set -euo pipefail

variant=H0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --variant) variant="${2:?--variant needs a value}"; shift 2 ;;
    --variant=*) variant="${1#--variant=}"; shift ;;
    --) shift; break ;;
    -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
    *) break ;;
  esac
done
[[ $# -gt 0 ]] || { echo "usage: $0 [--variant H0..H4] [--] command [args…]" >&2; exit 2; }
case "$variant" in H0|H1|H2|H3|H4) ;; *) echo "unknown variant $variant" >&2; exit 2 ;; esac

for tool in pipewire pw-cli; do
  command -v "$tool" >/dev/null || { echo "harness: $tool not found" >&2; exit 2; }
done
if [[ $variant == H4 ]]; then
  command -v wireplumber >/dev/null || { echo "harness: wireplumber not found (needed for H4)" >&2; exit 2; }
fi

readonly MARKER="cachyq-audio-mixer-test."
readonly CORE="cachyq-test"
readonly SINK="alsa_output.cachyq_test"
readonly SOURCE="alsa_input.cachyq_test"

# A short root on purpose: socket paths must fit in 108 bytes, so an inherited
# long TMPDIR is not used.
dir="$(mktemp -d "/tmp/${MARKER}XXXXXX")"
run="$dir/run"
conf="$dir/config"
state="$dir/state"
log="$dir/daemon.log"
wplog="$dir/wireplumber.log"
mkdir -p "$run" "$conf/pipewire/pipewire.conf.d" "$conf/pipewire/client.conf.d" \
  "$conf/pipewire/client-rt.conf.d" "$state"
chmod 700 "$run"

daemon_pid=""
wp_pid=""
show_log=0

stop_pid() {
  local pid="$1"
  [[ -n $pid ]] || return 0
  kill -TERM "$pid" 2>/dev/null || return 0
  for _ in $(seq 40); do
    kill -0 "$pid" 2>/dev/null || { wait "$pid" 2>/dev/null || true; return 0; }
    sleep 0.05
  done
  kill -KILL "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
}

cleanup() {
  local status=$?
  trap - EXIT INT TERM HUP
  if [[ $show_log == 1 ]]; then
    echo "---- end of the private daemon's log ($variant) ----" >&2
    tail -n 40 "$log" >&2 2>/dev/null || true
    if [[ -s $wplog ]]; then
      echo "---- end of the private WirePlumber's log ----" >&2
      tail -n 20 "$wplog" >&2 || true
    fi
  fi
  stop_pid "$wp_pid"
  stop_pid "$daemon_pid"
  # A daemon a test started again after killing ours (E-09).
  [[ -f $dir/restarted.pid ]] && stop_pid "$(cat "$dir/restarted.pid")"
  case "$dir" in
    /tmp/${MARKER}*) rm -rf -- "$dir" ;;
  esac
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

for name in "$CORE" "$CORE-manager"; do
  path="$run/$name"
  if (( ${#path} + 1 > 108 )); then
    echo "harness: socket path $path is too long for a Unix socket" >&2
    exit 1
  fi
done

ports='{ mode = dsp monitor = false control = false position = preserve }'

# A null-audio-sink only has input ports unless its monitor is on, so the
# mono "source" needs monitor ports to have anything to link from.
source_ports='{ mode = dsp monitor = true control = false position = preserve }'

null_node() { # name class channels positions [port config]
  cat <<NODE
  { factory = adapter
    args = {
      factory.name = support.null-audio-sink
      node.name = "$1"
      node.description = "Test $2"
      media.class = $2
      audio.channels = $3
      audio.position = [ $4 ]
      object.linger = true
      adapter.auto-port-config = ${5:-$ports}
    }
  }
NODE
}

{
  cat <<CONF
# Written by the test harness; removed with its directory.
context.properties = {
  default.clock.rate = 48000
  default.clock.allowed-rates = [ 48000 ]
  default.clock.quantum = 1024
  default.clock.min-quantum = 1024
  default.clock.max-quantum = 1024
}
context.objects = [
CONF
  [[ $variant == H3 ]] || null_node "$SINK" Audio/Sink 2 "FL FR"
  [[ $variant == H2 ]] && null_node "$SOURCE" Audio/Source 1 "MONO" "$source_ports"
  case "$variant" in
    H1|H2|H3) echo "  { factory = metadata args = { metadata.name = default } }" ;;
  esac
  echo "]"
} >"$conf/pipewire/pipewire.conf.d/50-cachyq-test.conf"

for d in client.conf.d client-rt.conf.d; do
  [[ $variant == H4 ]] && continue
  cat >"$conf/pipewire/$d/50-cachyq-test.conf" <<CONF
# Without a session manager nothing configures ports: every stream and filter
# configures its own.
stream.properties = {
  adapter.auto-port-config = $ports
}
filter.properties = {
  adapter.auto-port-config = $ports
}
CONF
done

if [[ $variant == H4 ]]; then
  mkdir -p "$conf/wireplumber/wireplumber.conf.d"
  cat >"$conf/wireplumber/wireplumber.conf.d/50-cachyq-test.conf" <<'CONF'
# A session manager for the private daemon only: no D-Bus, so no device
# reservation and no reach into the desktop session.
wireplumber.profiles = {
  cachyq-test = {
    inherits = [ policy, mixin.systemwide-session ]
    support.dbus = disabled
  }
}
CONF
fi

# Nothing inherited may point a client at the desktop's daemon.
unset PIPEWIRE_REMOTE PIPEWIRE_CORE PIPEWIRE_RUNTIME_DIR PIPEWIRE_CONFIG_DIR \
  PIPEWIRE_CONFIG_NAME PIPEWIRE_CONFIG_PREFIX WIREPLUMBER_CONFIG_DIR PULSE_SERVER
export XDG_RUNTIME_DIR="$run"
export XDG_CONFIG_HOME="$conf"

env -u DBUS_SESSION_BUS_ADDRESS PIPEWIRE_CORE="$CORE" pipewire >"$log" 2>&1 &
daemon_pid=$!

started=0
for _ in $(seq 100); do # 5 s
  if [[ -S $run/$CORE ]]; then started=1; break; fi
  kill -0 "$daemon_pid" 2>/dev/null || break
  sleep 0.05
done
if [[ $started != 1 ]]; then
  echo "harness: the private PipeWire daemon did not create its socket within 5 s" >&2
  show_log=1
  exit 1
fi

export PIPEWIRE_REMOTE="$CORE"

if [[ $variant == H4 ]]; then
  env -u DBUS_SESSION_BUS_ADDRESS XDG_STATE_HOME="$state" \
    wireplumber --profile cachyq-test >"$wplog" 2>&1 &
  wp_pid=$!
  sleep 1.5
  if ! kill -0 "$wp_pid" 2>/dev/null; then
    echo "harness: the private WirePlumber exited during start-up" >&2
    show_log=1
    exit 1
  fi
  # Its profile has no hardware monitors; refuse to go on if it found devices.
  if PIPEWIRE_REMOTE="$CORE" pw-cli ls Device 2>/dev/null | grep -q "device.name"; then
    echo "harness: the private WirePlumber opened hardware devices; stopping" >&2
    exit 1
  fi
fi

export CACHYQ_TEST_DAEMON=1
export CACHYQ_TEST_VARIANT="$variant"
export CACHYQ_TEST_SINK="$SINK"
export CACHYQ_TEST_SOURCE="$SOURCE"
# For tests that stop and restart the daemon itself (E-09): its pid, the
# throwaway directory (a restarted daemon's pid goes in restarted.pid there)
# and the core name.
export CACHYQ_TEST_DAEMON_PID="$daemon_pid"
export CACHYQ_TEST_DIR="$dir"
export CACHYQ_TEST_CORE="$CORE"

set +e
"$@"
status=$?
set -e
if [[ $status != 0 ]]; then
  echo "harness: the command failed with status $status" >&2
  show_log=1
fi

# GATE-5: nothing of ours may be left in the graph once the command is done.
leftover="$(pw-cli ls Node 2>/dev/null | grep -E 'node\.name = "cachyq\.' || true)"
if [[ -n $leftover ]]; then
  echo "harness: nodes of ours are still in the graph after the run:" >&2
  echo "$leftover" >&2
  [[ $status != 0 ]] || status=1
fi
exit "$status"
