# Developer entry points. Everything runs in order, never in parallel: the
# private-daemon runs must not overlap.
.NOTPARALLEL:
.PHONY: all build ui check test test-rust test-ui test-audio test-guard \
        flatpak flatpak-install flatpak-bundle clean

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
	cargo test --workspace --no-fail-fast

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
test-guard:
	scripts/check-guard.sh

flatpak:
	packaging/flatpak/build.sh

flatpak-install:
	packaging/flatpak/build.sh --install

flatpak-bundle:
	packaging/flatpak/build.sh --bundle

clean:
	cargo clean
