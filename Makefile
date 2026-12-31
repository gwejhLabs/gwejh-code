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
#                   different command names). On Linux
#                   x86-64 the TinyCC/musl payload is built
#                   and embedded into ./gwc by default, so
#                   the one file builds/runs with no system
#                   cc and nothing beside it; elsewhere (or
#                   with GW_NO_PAYLOAD set, or a payload
#                   build tool missing) the plain ./gwc is
#                   built with the reason named, and its
#                   build/run use a companion gwc-payload/
#                   beside it when present (make payload),
#                   else a system cc.
#   make seed-payload
#                   Like make seed, but the embed is forced
#                   (seed-build.sh --payload): fail rather
#                   than fall back to the plain gwc.
#   make seed-plain Like make seed, but the plain ./gwc is
#                   forced (seed-build.sh --no-payload):
#                   no embedded payload, so build/run use
#                   a companion gwc-payload/ or a system cc.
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
#                   as ./gwc-embedded (payload-embed.sh);
#                   rarely needed now that make seed embeds
#                   by default on Linux x86-64.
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

.PHONY: seed seed-payload seed-plain seed-no-cc seed-no-cc-check seed-check payload payload-embed payload-check build test portable bench
seed:
	sh selfhost/seed-build.sh ./gwc

seed-payload:
	sh selfhost/seed-build.sh ./gwc --payload

seed-plain:
	sh selfhost/seed-build.sh ./gwc --no-payload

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

# Fixed-point proof only: like `make seed`, but the built
# gwc goes to a temporary file and the payload embed is off
# (--no-payload), so CI checks that the seed still matches
# the .gw sources without touching ./gwc or building the
# payload twice; the default-embed path is proven by
# `make seed` plus payload-check.
seed-check:
	@out=$$(mktemp "$${TMPDIR:-/tmp}/gw-seed-check.XXXXXX"); \
	trap 'rm -f "$$out"' EXIT; \
	sh selfhost/seed-build.sh "$$out" --no-payload

build:
	cargo build --release --locked --offline

test:
	cargo test --locked --offline

portable:
	cargo build --release --locked --offline --target x86_64-unknown-linux-musl
	install -m 755 target/x86_64-unknown-linux-musl/release/gw ./gw

bench:
	python3 -B benchmark/bench.py --check all
