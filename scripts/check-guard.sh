#!/usr/bin/env bash
# GATE-6 (chapter 90 §7.4): runs every guarded engine test *without* the
# private-daemon harness and checks that each one failed on the guard.
#
# As a second line of defence the tests get an empty runtime directory and a
# core name that does not exist, so even a test that forgot its guard could
# not reach the desktop's PipeWire.
set -uo pipefail
cd "$(dirname "$0")/.."

readonly GUARD_TEXT="CACHYQ_TEST_DAEMON is not 1"
TESTS=(--test audio --test whole_engine --test rack_order --test profile_rename)

empty="$(mktemp -d /tmp/cachyq-guard-check.XXXXXX)"
trap 'rmdir "$empty" 2>/dev/null || true' EXIT

out="$(env -u CACHYQ_TEST_DAEMON -u PIPEWIRE_CORE -u PIPEWIRE_RUNTIME_DIR \
  XDG_RUNTIME_DIR="$empty" PIPEWIRE_REMOTE=cachyq-guard-check-nowhere \
  cargo test -p cachyq-engine "${TESTS[@]}" --no-fail-fast -- --ignored --test-threads=1 2>&1)"

passed=0
failed=0
while read -r p f; do
  passed=$((passed + p))
  failed=$((failed + f))
done < <(sed -nE 's/^test result: [A-Z]+\. ([0-9]+) passed; ([0-9]+) failed.*/\1 \2/p' <<<"$out")
guarded=$(grep -c -- "$GUARD_TEXT" <<<"$out" || true)

echo "guarded tests run without the harness: $failed failed, $passed passed, $guarded stopped by the guard"
if [[ $failed -eq 0 ]]; then
  echo "GATE-6: FAILED (no guarded test ran; did the build fail?)" >&2
  tail -n 30 <<<"$out" >&2
  exit 1
fi
if [[ $passed -ne 0 || $guarded -ne $failed ]]; then
  echo "GATE-6: FAILED (a test ran past the guard or failed for another reason)" >&2
  grep -E "^(---- |thread .* panicked)" <<<"$out" >&2
  exit 1
fi
echo "GATE-6: ok"
