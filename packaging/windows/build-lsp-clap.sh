#!/usr/bin/env bash
# Builds LSP's CLAP bundle for Windows, unmodified, from the public source
# archive, and lays out what ships beside it (spec 70 §2.5, §5.2, §6).
#
# Run it in an MSYS2 or Git Bash shell with MinGW-W64 (>= 7.0), GNU Make
# (>= 4.2) and PHP (>= 5.5.14) on PATH: the toolchain LSP's own README
# documents for Windows. Nothing is patched; the archive is the one the Linux
# package builds from, checked against its SHA-256 first.
#
#   build-lsp-clap.sh [--out DIR] [--work DIR] [--ship-source]
#
#   --out DIR       where the result goes (default: ./out/lsp)
#   --work DIR      scratch folder for the unpacked sources (default: ./work/lsp)
#   --ship-source   also put the exact source archive in DIR/source/
#
# LSP_SOURCE_ARCHIVE=<file> uses a local copy of the archive instead of
# downloading it. Only the paid prebuilt Windows builds are off limits; this
# script never fetches them.
set -eu

version=1.2.37
sha256=ae7f22b249b41a37db965229ae2ab7237330f83279369f9961277d8bf10d2df4
url=https://github.com/lsp-plugins/lsp-plugins/releases/download/$version/lsp-plugins-src-$version.tar.gz

here=$(cd "$(dirname "$0")" && pwd)
out=$PWD/out/lsp
work=$PWD/work/lsp
ship_source=0
while [ $# -gt 0 ]; do
  case $1 in
    --out) out=$2; shift 2 ;;
    --work) work=$2; shift 2 ;;
    --ship-source) ship_source=1; shift ;;
    -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
    *) echo "build-lsp-clap: unknown argument $1" >&2; exit 2 ;;
  esac
done
case $out in /*|?:*) ;; *) out=$PWD/$out ;; esac
case $work in /*|?:*) ;; *) work=$PWD/$work ;; esac

die() { echo "build-lsp-clap: $*" >&2; exit 1; }

# --- the source archive -----------------------------------------------------
mkdir -p "$work"
archive=${LSP_SOURCE_ARCHIVE:-$work/lsp-plugins-src-$version.tar.gz}
if [ ! -f "$archive" ]; then
  command -v curl >/dev/null || die "curl is needed to download $url"
  echo "downloading $url"
  curl -fsSL -o "$archive.part" "$url" && mv "$archive.part" "$archive"
fi
actual=$(sha256sum "$archive" | cut -d' ' -f1)
[ "$actual" = "$sha256" ] || die "checksum of $archive is $actual, expected $sha256; refusing to build it"

# --- the toolchain ----------------------------------------------------------
case $(uname -s) in
  MINGW64_NT*) ;;
  *) die "this builds the Windows bundle and runs in an MSYS2/Git Bash shell on Windows (uname says $(uname -s))" ;;
esac
for tool in gcc g++ make php tar objdump; do
  command -v "$tool" >/dev/null || die "$tool is not on PATH (needs MinGW-W64, GNU Make and PHP, as LSP's README says)"
done
case $(gcc -dumpmachine) in
  x86_64-*mingw*) ;;
  *) die "gcc targets $(gcc -dumpmachine); a 64-bit MinGW-W64 compiler (x86_64-w64-mingw32) is needed" ;;
esac

# --- build ------------------------------------------------------------------
src=$work/lsp-plugins
prefix=$work/install
rm -rf "$src" "$prefix"
tar -xzf "$archive" -C "$work"
[ -f "$src/Makefile" ] || die "the archive did not unpack to $src"

jobs=${JOBS:-$(nproc 2>/dev/null || echo 4)}
cd "$src"
# LSP's makefiles already link libgcc and libstdc++ statically, but not
# libwinpthread; the bundle would then import libwinpthread-1.dll, which
# Windows does not ship and which the install folder does not hold. A static
# link of the whole DLL (-static) takes it in as well, with no source change.
export CXX="${CXX:-g++} -static"
# CLAP only, no UI: the mixer draws its own, and the UI would pull in the
# graphics libraries for nothing.
make config FEATURES='clap' PREFIX="$prefix"
make -j"$jobs"
make install

bundle=$prefix/lib/clap/lsp-plugins.clap
[ -f "$bundle" ] || die "the build left no lsp-plugins.clap under $prefix/lib/clap"
"$here/verify-clap-bundle.sh" "$bundle"

# --- lay out what ships -----------------------------------------------------
rm -rf "$out"
mkdir -p "$out/clap"
cp "$bundle" "$out/clap/lsp-plugins.clap"
cp "$src/COPYING.LESSER" "$out/LSP-PLUGINS-COPYING.LESSER.txt"
cp "$src/COPYING" "$out/LSP-PLUGINS-COPYING.txt"
sed -e "s/@VERSION@/$version/g" -e "s|@URL@|$url|g" -e "s/@SHA256@/$sha256/g" \
  "$here/LSP-PLUGINS-SOURCE-OFFER.txt.in" > "$out/LSP-PLUGINS-SOURCE-OFFER.txt"
if [ $ship_source -eq 1 ]; then
  mkdir -p "$out/source"
  cp "$archive" "$out/source/lsp-plugins-src-$version.tar.gz"
fi
{
  echo "LSP plug-ins $version, CLAP bundle for Windows (x86_64)"
  echo "source archive sha256: $sha256"
  echo "compiler: $(gcc --version | head -n1)"
  echo "configure: CXX='${CXX}' make config FEATURES='clap'"
  echo "bundle sha256: $(sha256sum "$out/clap/lsp-plugins.clap" | cut -d' ' -f1)"
} > "$out/LSP-PLUGINS-BUILD.txt"

echo "done: $out"
