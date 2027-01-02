#!/bin/sh
# Build the Android arm64 release asset: one static musl
# aarch64 file, the self-host `gw` (seed-built, no Rust),
# published as gwejh-code-<version>-android-arm64 and
# renamed to `gw` by the user (mv ... gw && chmod +x gw).
# A static musl binary needs no Android linker/libc, so the
# same file runs in Termux on an arm64 phone; `gw build` /
# `gw run` there still go through a system cc (Termux clang),
# like the plain Linux arm64 self-host archive.
#
# Usage: sh tools/build-android-arm64.sh OUTPUT [VERSION]
#   OUTPUT   path of the binary to write (parent must exist)
#   VERSION  when given, --version must print exactly
#            "Gwejh Code VERSION"
#
# Compiler: $GW_ANDROID_CC (a command prefix, word-split),
# else musl-gcc. The release workflow runs this on the
# ubuntu-24.04-arm runner with musl-tools installed, so
# musl-gcc is the native aarch64 musl compiler and the
# smoke below runs the binary directly. Off arm64, point
# GW_ANDROID_CC at a cross compiler that targets
# aarch64-linux-musl static (for example a wrapper running
# `zig cc -target aarch64-linux-musl -static`); the smoke
# then runs through qemu-aarch64-static / qemu-aarch64 when
# one is on PATH, and fails loudly when neither a native
# arm64 host nor qemu can execute the result -- an asset
# whose --version was never asserted is not published.
#
# The seed is the checked-in selfhost/seed/gwc-seed.c.gz;
# both SHA-256 sums are verified before compiling, the
# same gate seed-build.sh applies. This script does not
# re-prove the seed fixed point: the gwc-seed release legs
# already prove seed == emit(gwc.gw) on their runners, and
# this leg only recompiles that verified seed C for
# aarch64 musl and asserts the result identifies itself
# and checks the fixture.
set -eu
cd "$(dirname "$0")/.."

fail() { echo "build-android-arm64 FAIL: $*" >&2; exit 1; }

[ $# -ge 1 ] && [ $# -le 2 ] || fail \
    "usage: sh tools/build-android-arm64.sh OUTPUT [VERSION]"
out=$1
version=${2:-}
case $out in
    /*) ;;
    *) out=$(pwd)/$out ;;
esac
[ ! -d "$out" ] || fail "output '$out' is a directory"
[ -d "$(dirname "$out")" ] || \
    fail "output directory '$(dirname "$out")' does not exist"

cc=${GW_ANDROID_CC:-musl-gcc}
# First word must resolve; the rest is the prefix's flags.
cc_bin=$(printf '%s' "$cc" | awk '{print $1}')
command -v "$cc_bin" > /dev/null 2>&1 || fail \
    "compiler '$cc_bin' not found (install musl-tools on an arm64 host, or set GW_ANDROID_CC to an aarch64-linux-musl cross compiler)"

sha256_of() {
    if command -v sha256sum > /dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum > /dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        fail "no SHA-256 tool found (need sha256sum or shasum)"
    fi
}
verify_sum() {
    want=$(awk 'NR == 1 {print $1}' "$2")
    [ "$(sha256_of "$1")" = "$want" ] || \
        fail "SHA-256 mismatch for $1 (want $want)"
    echo "sha256 ok: $1 $want"
}

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-android.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

seed_gz=selfhost/seed/gwc-seed.c.gz
[ -f "$seed_gz" ] || fail "seed missing: $seed_gz"
verify_sum "$seed_gz" selfhost/seed/gwc-seed.c.gz.sha256
if command -v gzip > /dev/null 2>&1; then
    gzip -dc "$seed_gz" > "$work/gwc-seed.c"
elif command -v python3 > /dev/null 2>&1; then
    python3 -c \
        'import gzip, shutil, sys; shutil.copyfileobj(gzip.open(sys.argv[1], "rb"), open(sys.argv[2], "wb"))' \
        "$seed_gz" "$work/gwc-seed.c"
else
    fail "need gzip or python3 to decompress $seed_gz"
fi
verify_sum "$work/gwc-seed.c" selfhost/seed/gwc-seed.c.sha256

echo "== android-arm64: $cc -O2 -static builds the seed C"
# $cc is intentionally word-split (command prefix + flags).
# -w: generated C is warning-noisy by construction, same
# as seed-build.sh; -s strips at link time so no cross
# strip tool is needed.
# shellcheck disable=SC2086
$cc -O2 -w -static -s -o "$work/gw" \
    "$work/gwc-seed.c" -pthread -lm \
    || fail "compiler failed to build the seed C for aarch64 musl"
chmod 755 "$work/gw"

# Static aarch64 proof where readelf exists (it reads any
# ELF arch): machine must be AArch64 and there must be no
# PT_INTERP, or the file would need a loader Android does
# not provide at the musl path.
if command -v readelf > /dev/null 2>&1; then
    readelf -h "$work/gw" | grep -q 'Machine:.*AArch64' \
        || fail "built binary is not AArch64: $(readelf -h "$work/gw" | grep Machine)"
    if readelf -l "$work/gw" 2>/dev/null | grep -q INTERP; then
        fail "built binary has PT_INTERP; not static"
    fi
    echo "elf ok: AArch64, no PT_INTERP (static)"
fi
if command -v file > /dev/null 2>&1; then
    file "$work/gw"
fi

# Execute the exact bytes being published: natively on an
# arm64 host (the CI runner), through qemu user emulation
# elsewhere. No runner at all is a failure, not a skip.
case $(uname -m 2>/dev/null || echo unknown) in
    aarch64|arm64) runner="" ;;
    *)
        if command -v qemu-aarch64-static > /dev/null 2>&1; then
            runner=qemu-aarch64-static
        elif command -v qemu-aarch64 > /dev/null 2>&1; then
            runner=qemu-aarch64
        else
            fail "host is not arm64 and no qemu-aarch64(-static) on PATH; cannot assert --version"
        fi
        ;;
esac
echo "smoke runner: ${runner:-native}"
# $runner is intentionally word-split (empty, or one word).
# shellcheck disable=SC2086
got=$($runner "$work/gw" --version) \
    || fail "built gw --version exited non-zero"
echo "gw --version: $got"
if [ -n "$version" ]; then
    [ "$got" = "Gwejh Code $version" ] || \
        fail "gw --version printed '$got', want 'Gwejh Code $version'"
fi
# shellcheck disable=SC2086
$runner "$work/gw" check selfhost/fixture.gw \
    || fail "built gw rejects selfhost/fixture.gw"
echo "fixture ok: gw check selfhost/fixture.gw"

cp "$work/gw" "$out.tmp.$$"
chmod 755 "$out.tmp.$$"
mv "$out.tmp.$$" "$out"
echo "build-android-arm64 ok: $out ($(wc -c < "$out" | tr -d ' ') bytes, sha256 $(sha256_of "$out"))"
