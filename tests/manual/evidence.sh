#!/usr/bin/env bash
# Collect evidence for a tier-X check into evidence/<label>-<time>/ (git-ignored).
#
#   tests/manual/evidence.sh <label>
#
# Saves: the mixer's nodes from pw-dump, all links (pw-link -l), one pw-top
# batch, the mixer processes with CPU use, the profile files' names and times,
# and the desktop facts a result needs. Read-only: it changes nothing.
set -uo pipefail
label=${1:?usage: evidence.sh <label>}
dir="evidence/$label-$(date +%Y%m%d-%H%M%S)"
mkdir -p "$dir"
{
  echo "date:      $(date -Is)"
  echo "desktop:   ${XDG_CURRENT_DESKTOP:-?}  session: ${XDG_SESSION_TYPE:-?}"
  echo "kernel:    $(uname -sr)"
  echo "gpu:       $(lspci 2>/dev/null | grep -Ei 'vga|3d' | head -2 | tr '\n' ';')"
  echo "pipewire:  $(pipewire --version 2>/dev/null | tr '\n' ' ')"
  echo "wireplumber: $(wireplumber --version 2>/dev/null | head -1)"
} > "$dir/desktop.txt"
if command -v pw-dump >/dev/null; then
  pw-dump > "$dir/pw-dump.json" 2>"$dir/pw-dump.err"
  # Names of every node whose name starts with the app's prefix (empty = clean).
  python3 -I - "$dir/pw-dump.json" > "$dir/cachyq-nodes.txt" <<'PY'
import json, sys
for o in json.load(open(sys.argv[1])):
    p = (o.get("info") or {}).get("props") or {}
    n = p.get("node.name", "")
    if o.get("type", "").endswith("Node") and n.startswith("cachyq."):
        print(o["id"], n, "|", p.get("node.description", ""))
PY
fi
command -v pw-link >/dev/null && pw-link -l > "$dir/pw-link.txt" 2>&1
command -v pw-top  >/dev/null && timeout 4 pw-top -b -n 2 > "$dir/pw-top.txt" 2>&1
ps -C cachyq-audio-mixer -o pid,etimes,pcpu,rss,stat,args > "$dir/process.txt" 2>&1
for d in "${XDG_CONFIG_HOME:-$HOME/.config}/cachyq-audio-mixer" \
         "$HOME/.var/app/io.github.LettuceVibe.CachyQ/config/cachyq-audio-mixer"; do
  [ -d "$d" ] && { echo "== $d"; ls -l --time-style=full-iso "$d" "$d/profiles" 2>&1; } >> "$dir/files.txt"
done
echo "nodes starting with cachyq.: $(wc -l < "$dir/cachyq-nodes.txt" 2>/dev/null || echo '?')"
echo "evidence in $dir"
