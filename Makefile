# Two ways to build a compiler from this tree:
#
#   make seed       Rust-free bootstrap: build ./gwc from the
#                   checked-in C seed (selfhost/seed/) with
#                   a system cc (gzip optional; python3 or
#                   perl decompress the seed without it).
#                   This is the release path for the
#                   seed-built gwc artifact; see
#                   selfhost/seed/README.md. gwc is not the
#                   Rust gw (subset checker/emitter,
#                   different command names); the plain
#                   seed-built ./gwc carries no embedded
#                   payload, so its build/run use a companion
#                   gwc-payload/ beside it when present (make
#                   payload), else a system cc.
#   make seed-payload
#                   Like make seed, but the TinyCC/musl
#                   payload is built and embedded into ./gwc
#                   itself (seed-build.sh --payload), so the
#                   one file builds/runs with no system cc
#                   and nothing beside it.
#   make seed-no-cc Bootstrap with no system cc at all: the
#                   payload TinyCC compiles the seed and
#                   gwc self-builds through it, then that
#                   payload is embedded into ./gwc. Needs a
#                   prebuilt payload at $(GW_SEED_PAYLOAD)
#                   (default ./gwc-payload, make payload
#                   builds one once with a cc; or extract
#                   one from a release gwc with
#                   selfhost/payload-extract.sh). Linux
#                   x86-64. seed-build.sh --from-gwc GWC is
#                   the same route without a payload dir.
#   make seed-no-cc-check
#                   Proof: the --no-cc bootstrap in a PATH
#                   with no cc/gzip/tar/make/Rust at all
#                   (selfhost/check-seed-no-cc.sh).
#   make payload    Build ./gwc-payload (TinyCC + musl from
#                   vendor/, offline) beside ./gwc, so gwc
#                   build/run need no system cc. Linux
#                   x86-64; needs cc/make/tar once.
#   make payload-embed
#                   Embed ./gwc-payload into a copy of ./gwc
#                   as ./gwc-embedded (payload-embed.sh).
#   make build      The Rust gw (target/release/gw), with the
#                   embedded TinyCC/musl payload on Linux
#                   x86-64. Needs Cargo; use the lab's existing
#                   Rust toolchain if present and Cargo isn't
#                   already on PATH.
ifeq ($(shell command -v cargo),)
ifneq ($(wildcard ../tools/cargo/bin/cargo),)
export CARGO_HOME := $(abspath ../tools/cargo)
export RUSTUP_HOME := $(abspath ../tools/rustup)
export PATH := $(CARGO_HOME)/bin:$(PATH)
endif
endif

GW_SEED_PAYLOAD ?= ./gwc-payload

.PHONY: seed seed-payload seed-no-cc seed-no-cc-check seed-check payload payload-embed payload-check build test portable bench
seed:
	sh selfhost/seed-build.sh ./gwc

seed-payload:
	sh selfhost/seed-build.sh ./gwc --payload

seed-no-cc:
	sh selfhost/seed-build.sh ./gwc --no-cc --payload-dir "$(GW_SEED_PAYLOAD)" --payload

seed-no-cc-check:
	sh selfhost/check-seed-no-cc.sh

payload:
	sh selfhost/payload-build.sh ./gwc-payload

payload-embed:
	sh selfhost/payload-embed.sh ./gwc ./gwc-payload ./gwc-embedded

# Proof: one embedded gwc file alone, plus companion and
# cc fallbacks, cc shims failing (see
# selfhost/check-payload.sh). Needs ./gwc (make seed).
payload-check:
	sh selfhost/check-payload.sh ./gwc

# Same proof as `make seed`, but the built gwc goes to a
# temporary file: for CI and for checking that the seed still
# matches the .gw sources without touching ./gwc.
seed-check:
	@out=$$(mktemp "$${TMPDIR:-/tmp}/gw-seed-check.XXXXXX"); \
	trap 'rm -f "$$out"' EXIT; \
	sh selfhost/seed-build.sh "$$out"

build:
	cargo build --release --locked --offline

test:
	cargo test --locked --offline

portable:
	cargo build --release --locked --offline --target x86_64-unknown-linux-musl
	install -m 755 target/x86_64-unknown-linux-musl/release/gw ./gw

bench:
	python3 -B benchmark/bench.py --check all
