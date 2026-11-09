#!/usr/bin/env bash
# Build the cachyq-audio-mixer Flatpak.
#
#   packaging/flatpak/build.sh             build into build/flatpak/repo
#   packaging/flatpak/build.sh --install   ... and install it for this user
#   packaging/flatpak/build.sh --bundle    ... and write build/flatpak/cachyq-audio-mixer.flatpak
#
# The two flags combine. The .flatpak bundle is one file you can hand to someone
# else (`flatpak install cachyq-audio-mixer.flatpak`); they fetch the GNOME runtime
# from Flathub on first install.
#
# Needs flatpak, flatpak-builder, pnpm and python3. The first build downloads
# the GNOME SDK, Rust and LLVM extensions from Flathub (a few GB) and compiles
# PipeWire, the LSP plugins and the app: expect it to take a while.
set -euo pipefail

APP_ID=io.github.LettuceVibe.CachyQ
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
OUT="$ROOT/build/flatpak"
FLATHUB_REPO=https://dl.flathub.org/repo/flathub.flatpakrepo

install=0
bundle=0
for arg in "$@"; do
    case "$arg" in
        --install) install=1 ;;
        --bundle) bundle=1 ;;
        -h | --help) sed -n '2,13p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "build.sh: unknown option '$arg' (try --help)" >&2; exit 2 ;;
    esac
done

need() {
    command -v "$1" >/dev/null 2>&1 || { echo "build.sh: '$1' is not installed. $2" >&2; exit 127; }
}
need flatpak "Arch/CachyOS: sudo pacman -S flatpak flatpak-builder"
need flatpak-builder "Arch/CachyOS: sudo pacman -S flatpak-builder"
need pnpm "Install Node.js and pnpm."
need python3 "Install Python 3.11 or newer."

# 1. The frontend. The sandboxed build has no network for npm, so it is built
#    here and the manifest takes the finished dist/ as a source.
echo "==> frontend"
(cd "$ROOT" && pnpm install --frozen-lockfile && pnpm build)

# 2. Vendored crate sources, straight from Cargo.lock (so they cannot drift).
echo "==> cargo sources"
python3 -I "$HERE/generate-cargo-sources.py" "$ROOT/Cargo.lock" > "$HERE/cargo-sources.json"

# 3. Runtimes come from Flathub; add it for this user if it is not configured.
flatpak remote-add --user --if-not-exists flathub "$FLATHUB_REPO"

# 4. Build.
echo "==> flatpak-builder"
mkdir -p "$OUT"
builder_args=(--user --force-clean --install-deps-from=flathub --state-dir="$OUT/state" --repo="$OUT/repo")
[ "$install" = 1 ] && builder_args+=(--install)
flatpak-builder "${builder_args[@]}" "$OUT/build" "$HERE/$APP_ID.yml"

# 5. Optionally a single-file bundle for other machines.
if [ "$bundle" = 1 ]; then
    echo "==> bundle"
    flatpak build-bundle "$OUT/repo" "$OUT/cachyq-audio-mixer.flatpak" "$APP_ID" --runtime-repo="$FLATHUB_REPO"
    echo "bundle: $OUT/cachyq-audio-mixer.flatpak"
fi

[ "$install" = 1 ] && echo "installed. Run it with: flatpak run $APP_ID"
exit 0
