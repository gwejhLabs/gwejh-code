# Rebuild the compiler, not individual .gw programs. Use the lab's existing
# Rust toolchain if present and Cargo isn't already on PATH.
ifeq ($(shell command -v cargo),)
ifneq ($(wildcard ../tools/cargo/bin/cargo),)
export CARGO_HOME := $(abspath ../tools/cargo)
export RUSTUP_HOME := $(abspath ../tools/rustup)
export PATH := $(CARGO_HOME)/bin:$(PATH)
endif
endif

.PHONY: build test portable bench
build:
	cargo build --release --locked --offline

test:
	cargo test --locked --offline

portable:
	cargo build --release --locked --offline --target x86_64-unknown-linux-musl
	install -m 755 target/x86_64-unknown-linux-musl/release/gw ./gw

bench:
	python3 -B benchmark/bench.py --check all
