#!/usr/bin/env bash
# Tests for the pieces of the LSP bundle build that run on any machine:
# the bundle check (verify-clap-bundle.sh) against small Windows DLLs made
# here, and the source archive's checksum guard in build-lsp-clap.sh.
# The compile itself (MinGW-W64) only runs on Windows; WIN-20/WIN-21 on the
# VM cover it.
set -u
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail=0
pass() { echo "ok   - $1"; }
bad()  { echo "FAIL - $1"; fail=1; }

for tool in clang lld-link llvm-dlltool; do
  command -v "$tool" >/dev/null || { echo "skip: $tool is needed to make test DLLs"; exit 0; }
done

mk_dll() { # name, import-dll (or empty), import-symbol, exports clap_entry? (1/0)
  local name=$1 imp=$2 sym=$3 exp=$4 src=$work/$1.c libs=()
  if [ -n "$imp" ]; then
    printf 'LIBRARY %s\nEXPORTS\n%s\n' "$imp" "$sym" > "$work/$name.def"
    llvm-dlltool -m i386:x86-64 -d "$work/$name.def" -l "$work/$name-imp.lib" || return 1
    libs=("$work/$name-imp.lib")
    printf 'void* %s(void);\n' "$sym" > "$src"
    if [ "$exp" = 1 ]; then printf '__declspec(dllexport) void* clap_entry(void){return %s();}\n' "$sym" >> "$src"
    else printf '__declspec(dllexport) void* other(void){return %s();}\n' "$sym" >> "$src"; fi
  else
    if [ "$exp" = 1 ]; then echo '__declspec(dllexport) const int clap_entry[4]={1,2,3,4};' > "$src"
    else echo '__declspec(dllexport) const int other[4]={1,2,3,4};' > "$src"; fi
  fi
  clang --target=x86_64-pc-windows-msvc -nostdlib -c "$src" -o "$work/$name.o" &&
  lld-link /dll /noentry /nodefaultlib /out:"$work/$name.dll" "$work/$name.o" "${libs[@]}" >/dev/null
}

mk_dll plain  ""             ""       1 || { echo "cannot make fixtures"; exit 1; }
mk_dll sys    "KERNEL32.dll" GetTickCount64 1 || { echo "cannot make fixtures"; exit 1; }
mk_dll cxx    "libstdc++-6.dll" _Znwm 1 || { echo "cannot make fixtures"; exit 1; }
mk_dll noexp  ""             ""       0 || { echo "cannot make fixtures"; exit 1; }
echo 'not a pe file' > "$work/text.dll"

v="$here/verify-clap-bundle.sh"
"$v" "$work/plain.dll" >/dev/null 2>&1 && pass "export of clap_entry, no imports, accepted" || bad "plain bundle refused"
"$v" "$work/sys.dll"   >/dev/null 2>&1 && pass "Windows system import accepted (any letter case)" || bad "system import refused"
out=$("$v" "$work/cxx.dll" 2>&1) && bad "C++ runtime import accepted" || {
  case $out in *libstdc++-6.dll*) pass "C++ runtime import refused, named";; *) bad "refusal did not name the DLL: $out";; esac; }
"$v" "$work/noexp.dll" >/dev/null 2>&1 && bad "bundle without clap_entry accepted" || pass "missing clap_entry refused"
"$v" "$work/text.dll"  >/dev/null 2>&1 && bad "non-PE file accepted" || pass "non-PE file refused"
"$v" "$work/missing.dll" >/dev/null 2>&1 && bad "missing file accepted" || pass "missing file refused"

# The build script refuses a source archive with the wrong checksum, before
# it runs any build tool.
echo junk > "$work/src.tar.gz"
out=$(LSP_SOURCE_ARCHIVE="$work/src.tar.gz" "$here/build-lsp-clap.sh" --out "$work/out" --work "$work/w" 2>&1) \
  && bad "wrong checksum accepted" || {
  case $out in *checksum*) pass "wrong source checksum refused";; *) bad "no checksum message: $out";; esac; }

exit $fail
