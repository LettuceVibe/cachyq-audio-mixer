#!/usr/bin/env bash
# Checks driver-version.sh (any machine): format, rising order across dates
# including month/year turns and the old packages' versions, the override, and
# that package.cmd stamps the INF with it.
set -euo pipefail
cd "$(dirname "$0")"
fail=0
ok() { echo "ok   $1"; }
bad() { echo "FAIL $1"; fail=1; }
v() { CACHYQ_DRIVER_VERSION_NOW="$1" ./driver-version.sh; }
# strictly rising as a tuple
lt() { local IFS=.; read -ra a <<< "$1"; read -ra b <<< "$2"; for i in 0 1 2 3; do [ "${a[i]}" -lt "${b[i]}" ] && return 0; [ "${a[i]}" -gt "${b[i]}" ] && return 1; done; return 1; }
prev="0.47.55.176"   # c0e97f3's package, the highest one in the field
for t in "2026-11-28 03:00" "2026-11-28 03:01" "2026-11-28 15:30" "2026-11-29 00:00" "2026-12-01 00:00" "2027-01-01 00:00" "2030-06-15 23:59"; do
  n="$(v "$t")"
  [[ "$n" =~ ^[0-9]+(\.[0-9]+){3}$ ]] || { bad "format of $n"; continue; }
  lt "$prev" "$n" && ok "$t -> $n above $prev" || bad "$t -> $n not above $prev"
  prev="$n"
done
[ "$(v '2026-11-28 15:30')" = "26.1128.1530.0" ] && ok "example value" || bad "example value: $(v '2026-11-28 15:30')"
[ "$(v '2026-01-02 00:05')" = "26.102.5.0" ] && ok "no leading zeros" || bad "leading zeros: $(v '2026-01-02 00:05')"
[ "$(CACHYQ_DRIVER_VERSION=1.2.3.4 ./driver-version.sh)" = "1.2.3.4" ] && ok "override" || bad override
CACHYQ_DRIVER_VERSION=1.2.3 ./driver-version.sh >/dev/null 2>&1 && bad "bad override accepted" || ok "bad override refused"
CACHYQ_DRIVER_VERSION=1.2.3.70000 ./driver-version.sh >/dev/null 2>&1 && bad "field over 65535 accepted" || ok "field over 65535 refused"
grep -q 'stampinf' package.cmd && grep -q 'CACHYQ_DRIVER_VERSION' package.cmd && ok "package.cmd stamps the INF" || bad "package.cmd does not stamp"
grep -A1 'stampinf.exe' package.cmd | grep -q 'errorlevel 1' && ok "package.cmd checks stampinf's exit code" || bad "stampinf exit code unchecked"
exit $fail
