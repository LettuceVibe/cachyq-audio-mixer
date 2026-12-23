# Developer entry points. Everything runs in order, never in parallel: the
# private-daemon runs must not overlap.
.NOTPARALLEL:
.PHONY: all build ui check test test-rust test-native test-clap test-lsp-clap test-driver-step test-driver-version lsp-clap-windows driver installer installer-cables handover-windows test-ui test-audio test-guard test-windows \
        release notices check-licences notices-windows check-licences-windows check-imports-windows flatpak flatpak-install flatpak-bundle clean

HARNESS := scripts/pw-test-daemon.sh
# Rows that wait on an open spec item carry `open_item` in their name and are
# skipped here; the guard check still runs them (they fail on the guard).
AUDIO_ARGS := -- --ignored --test-threads=1 --skip open_item
# Each whole-engine test sits in a module named after the variant it needs
# (h0 … h4 in crates/cachyq-engine/tests/whole_engine.rs).
VARIANTS := H0 H1 H2 H3 H4

all: build

node_modules: package.json pnpm-lock.yaml
	pnpm install --frozen-lockfile
	@touch node_modules

ui: node_modules
	pnpm build

build: ui
	cargo build --workspace

# Type checks: the Rust workspace with every target, then svelte-check.
check: node_modules
	cargo check --workspace --all-targets
	pnpm check

# The unit tests (tier U): the Rust workspace, shell crate included, then
# vitest. Both halves run even when the first one fails.
test: node_modules
	@status=0; \
	cargo test --workspace --no-fail-fast || status=1; \
	pnpm test || status=1; \
	exit $$status

test-rust:
	@status=0; \
	cargo test --workspace --no-fail-fast || status=1; \
	$(MAKE) --no-print-directory test-native || status=1; \
	exit $$status

# The native (Windows) backend's control thread against its fakes, on any
# platform (chapter 70 §2.9): WIN-01, WIN-02, WIN-13 tier U, WIN-18, WIN-23.
test-native:
	cargo test -p cachyq-engine --features native --no-fail-fast

# Chapter 40's processing vectors (A-04 to A-13) and WIN-14's read-back
# through the native engine with LSP's own CLAP plug-ins, on the fakes.
# Needs the bundle: CLAP_BUNDLE, by default LSP's Linux package's file.
CLAP_BUNDLE ?= /usr/lib/clap/lsp-plugins.clap
test-clap:
	CACHYQ_TEST_CLAP_BUNDLE=$(CLAP_BUNDLE) cargo test -p cachyq-engine --features native --no-fail-fast \
		--test native_lsp -- --ignored --nocapture

# The LSP bundle's build for Windows (W6 step 1). The checks run anywhere;
# the build itself runs only in an MSYS2/Git Bash shell on Windows with
# MinGW-W64, GNU Make and PHP. Its result is build/windows/lsp/.
test-lsp-clap:
	packaging/windows/test-lsp-clap.sh

# The installer's driver step against stand-in helpers, run silently (Windows,
# MSYS2 shell, after one cargo tauri build for makensis). Installs no driver.
test-driver-version:
	driver/vm/test-driver-version.sh

test-driver-step:
	packaging/windows/test-driver-step.sh

lsp-clap-windows:
	packaging/windows/build-lsp-clap.sh --out build/windows/lsp --work build/windows/lsp-work

# The driver package, test-signed (chapter 70 §5.3), and the Windows installer
# around it (§5.1). Both run on Windows only, in the test VM, from an MSYS2
# shell: the driver needs the WDK, the installer Tauri's CLI (cargo install
# tauri-cli) and a built interface in dist/ (pnpm build, on any machine).
# Release signing is not decided (chapter 70 UNKNOWN 2): nothing here uses it.
driver:
	@test "$$OS" = Windows_NT || { echo "make driver runs on Windows (the test VM) only"; exit 2; }
	cmd //c driver\\vm\\build.cmd
	CACHYQ_DRIVER_VERSION="$${CACHYQ_DRIVER_VERSION:-$$(driver/vm/driver-version.sh)}" cmd //c driver\\vm\\package.cmd

installer: driver lsp-clap-windows
	@test "$$OS" = Windows_NT || { echo "make installer runs on Windows (the test VM) only"; exit 2; }
	@test -f dist/index.html || { echo "dist/ is missing: run pnpm build first"; exit 2; }
	cargo build --release -p cachyq-policy-helper -p cachyq-drvsetup
	cargo tauri build --bundles nsis --config src-tauri/tauri.installer.conf.json

# The cable-mode installer (chapter 70 §2.10): no driver inside; the mixer
# runs on virtual cables the user installed. Windows only, like installer.
installer-cables: lsp-clap-windows
	@test "$$OS" = Windows_NT || { echo "make installer-cables runs on Windows (the test VM) only"; exit 2; }
	@test -f dist/index.html || { echo "dist/ is missing: run pnpm build first"; exit 2; }
	cargo build --release -p cachyq-policy-helper
	cargo tauri build --bundles nsis --config src-tauri/tauri.installer.cables.conf.json

# What the owner takes to the real PC (docs/windows-manual-checklist.md, 1.3):
# the installer, the test certificate and a release cachyq-vadctl.exe, with a
# README, in build/windows/handover/, plus a debug app in cachyq-debug/ for the
# test-only switches (they exist in debug builds only). Windows only, like
# make installer.
handover-windows: installer
	@test "$$OS" = Windows_NT || { echo "make handover-windows runs on Windows (the test VM) only"; exit 2; }
	cargo build --release -p cachyq-vadctl
	cargo build -p cachyq-audio-mixer --features tauri/custom-protocol
	CARGO_TARGET_DIR=target/soak CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true cargo build --release -p cachyq-audio-mixer --features tauri/custom-protocol
	CARGO_TARGET_DIR=target/soak CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true cargo build --release -p cachyq-policy-helper
	packaging/windows/handover.sh build/windows/handover

test-ui: node_modules
	pnpm test

# Tiers A and E against the private daemon, one variant at a time, single-
# threaded. H4 needs WirePlumber; without it its tests are reported skipped.
test-audio:
	cargo test -p cachyq-engine --tests --no-run
	@status=0; \
	echo "== H0: building blocks (tier A) and the kept whole-engine tests"; \
	$(HARNESS) --variant H0 -- cargo test -p cachyq-engine --no-fail-fast --test audio --test rack_order --test profile_rename $(AUDIO_ARGS) || status=1; \
	for v in $(VARIANTS); do \
	  m=$$(echo $$v | tr A-Z a-z); \
	  if [ $$v = H4 ] && ! command -v wireplumber >/dev/null; then \
	    echo "== H4: SKIPPED, WirePlumber is not installed"; continue; \
	  fi; \
	  echo "== $$v: whole-engine tests (tier E)"; \
	  $(HARNESS) --variant $$v -- cargo test -p cachyq-engine --no-fail-fast --test whole_engine $(AUDIO_ARGS) $$m:: || status=1; \
	done; \
	exit $$status

# GATE-6: without the harness every guarded test fails at once on the guard.
# Then the Windows harness's own checks, on stand-ins (any machine).
test-guard:
	@status=0; \
	scripts/check-guard.sh || status=1; \
	scripts/test_windows_run.sh || status=1; \
	driver/vm/test-driver-version.sh >/dev/null || status=1; \
	exit $$status

# Tier V on the test machine with the driver installed (chapter 90 §9,
# chapter 70 §2.9), from an MSYS2 or Git Bash shell with someone logged on at
# the desktop and the app not running: the driver's tests and the two kept
# whole-engine tests, one at a time, with CACHYQ_TEST_DAEMON=1,
# CACHYQ_TEST_DRIVER=1 and CACHYQ_CONFIG_DIR on a fresh test folder.
# CARGO=/c/Users/<you>/.cargo/bin/cargo.exe when cargo is not on the PATH.
test-windows:
	scripts/windows-test-run.sh

# The release binary, as the Flatpak builds it: target/release/cachyq-audio-mixer.
release: ui
	cargo build --release --locked -p cachyq-audio-mixer --features tauri/custom-protocol

# THIRD-PARTY-NOTICES.md, regenerated from Cargo.lock and the interface's
# production dependencies. Fails (writing nothing) on a disallowed licence.
notices: node_modules
	cargo fetch --locked
	python3 -I scripts/notices.py generate

# GATE-7: licence allow-list, notices current, no GPL-only library loaded by
# the release binary (build it first with `make release`). Add
# `scripts/check-needed.sh --flatpak` after `make flatpak` for the sandbox's libraries.
check-licences: node_modules
	cargo fetch --locked
	python3 -I scripts/test_notices.py
	python3 -I scripts/notices.py check
	scripts/check-needed.sh

# The Windows build's notices (chapter 70 §6), THIRD-PARTY-NOTICES.windows.md,
# and WIN-21's import checks. The notices need the Windows crates in Cargo.lock
# (cargo fetch fetches them for every target); the import checks need a built
# Windows tree (make installer, or the files named in IMPORTS).
notices-windows: node_modules
	python3 -I scripts/notices.py generate --windows

check-licences-windows: node_modules
	cargo fetch --locked
	python3 -I scripts/test_notices.py
	python3 -I scripts/test_windows_imports.py
	python3 -I scripts/notices.py check --windows

# WIN-21 on shipped Windows files: make check-imports-windows IMPORTS="a.exe b.dll"
check-imports-windows:
	python3 -I scripts/check_windows_imports.py imports $(IMPORTS)

flatpak:
	bash packaging/flatpak/build.sh

flatpak-install:
	bash packaging/flatpak/build.sh --install

flatpak-bundle:
	bash packaging/flatpak/build.sh --bundle

clean:
	cargo clean
