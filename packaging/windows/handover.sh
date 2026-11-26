#!/usr/bin/env bash
# Collects what the owner takes to the real Windows PC (docs/windows-manual-
# checklist.md, section 1.3) into one folder: the installer, the test
# certificate, the release cachyq-vadctl.exe, a debug build of the app (cachyq-debug/,
# for the test-only switches), the checklist and a short README. Runs in the
# MSYS2 shell on the build VM, after `make installer`, `cargo build --release
# -p cachyq-vadctl` and `cargo build -p cachyq-audio-mixer --features
# tauri/custom-protocol` (make handover-windows does all three).
# Usage: handover.sh [OUT_DIR]   (default build/windows/handover)
set -euo pipefail
cd "$(dirname "$0")/../.."
out="${1:-build/windows/handover}"

shopt -s nullglob
installers=(target/release/bundle/nsis/*-setup.exe)
[ "${#installers[@]}" -eq 1 ] || {
  echo "handover: expected one installer in target/release/bundle/nsis/, found ${#installers[@]}; run make installer" >&2
  exit 2
}
for f in driver/cachyq-test.cer target/release/cachyq-vadctl.exe target/debug/cachyq-audio-mixer.exe target/release/cachyq-audio-mixer-policy.exe build/windows/lsp/clap/lsp-plugins.clap docs/windows-manual-checklist.md; do
  [ -f "$f" ] || { echo "handover: $f is missing" >&2; exit 2; }
done

rm -rf "$out"
mkdir -p "$out"
cp "${installers[0]}" "$out/"
cp driver/cachyq-test.cer target/release/cachyq-vadctl.exe docs/windows-manual-checklist.md "$out/"
mkdir -p "$out/cachyq-debug/clap"
cp target/debug/cachyq-audio-mixer.exe target/release/cachyq-audio-mixer-policy.exe "$out/cachyq-debug/"
cp build/windows/lsp/clap/lsp-plugins.clap "$out/cachyq-debug/clap/"

name="$(basename "${installers[0]}")"
cat > "$out/README.txt" <<README
CachyQ on a real Windows PC: what is on this stick
===================================================

  $name
      the installer (test-signed driver inside)
  cachyq-test.cer
      the test certificate the driver is signed with; Windows must trust it
      before the install (checklist section 1.6, step 2)
  cachyq-vadctl.exe
      the driver test tool; copy it to C:\\cachyq-tools\\ (section 1.5). It is
      not part of the installer.
  cachyq-debug\\
      a DEBUG build of the app (cachyq-audio-mixer.exe, with the takeover helper
      and clap\\lsp-plugins.clap beside it), for the test-only switches and
      nothing else: CACHYQ_TEST_ABORT_AFTER_MS (WIN-05's crash),
      CACHYQ_TEST_STALL_AFTER_MS (WIN-07's stall) and CACHYQ_TEST_CAPTURE_LEAD
      (Part 3's capture lead). They work in debug builds only, with
      CACHYQ_TEST_DRIVER=1 set. Copy the folder to C:\\cachyq-debug\\ and run
      it only where the checklist says so; the installed app is the one to test
      otherwise.
  windows-manual-checklist.md
      the checklist. Start at Part 1, section 1.1: use the second PC, and read
      section 1.2 (test signing, Secure Boot, BitLocker) before you change
      anything.

Follow the checklist in order. Bring the evidence folder back (section 1.4).
This is a test-signed build: it is for a test PC, not a release.

SHA-256:
$(cd "$out" && sha256sum "$name" cachyq-test.cer cachyq-vadctl.exe cachyq-debug/cachyq-audio-mixer.exe)
README
echo "handover folder: $out"
ls -l "$out"
