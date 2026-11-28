#!/usr/bin/env bash
# Prints the version the test-signed driver package is stamped with, A.B.C.D,
# made from the build time (UTC): YY.MMDD.HHMM.0, e.g. 26.1128.1530.0. It only
# ever rises from one build to the next (a later build has a later time), so a
# plain install over an older package rebinds the device. The WDK's own "*"
# stamp is not monotonic (c0e97f3 got 0.47.55.176, ec74169 got 0.2.9.810), and a
# commit hash is no order at all. Each field is below 65536 (INF rule).
# CACHYQ_DRIVER_VERSION overrides it (A.B.C.D, checked); CACHYQ_DRIVER_VERSION_NOW
# (a `date -u -d` string) fixes the clock for tests.
set -euo pipefail
if [ -n "${CACHYQ_DRIVER_VERSION:-}" ]; then
  v="$CACHYQ_DRIVER_VERSION"
else
  v="$(date -u -d "${CACHYQ_DRIVER_VERSION_NOW:-now}" +%y.%m%d.%H%M).0"
  v="$(echo "$v" | sed -E 's/^0*([0-9])/\1/; s/\.0+([0-9])/.\1/g')"
fi
[[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "driver-version: bad version '$v'" >&2; exit 2; }
IFS=. read -ra f <<< "$v"
for n in "${f[@]}"; do [ "$n" -le 65535 ] || { echo "driver-version: field $n over 65535" >&2; exit 2; }; done
echo "$v"
