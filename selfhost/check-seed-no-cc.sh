#!/bin/sh
# Seed bootstrap with no system cc and no gzip on PATH.
#
# Usage: sh selfhost/check-seed-no-cc.sh [PAYLOAD_DIR]
#        GW_SEED_PAYLOAD=/path/to/gwc-payload \
#            sh selfhost/check-seed-no-cc.sh
#
# The proof phase runs seed-build.sh --no-cc --payload in
# a restricted PATH: a symlink farm holding only the tools
# the bootstrap is allowed (sh, coreutils, sha256sum,
# python3, nice, timeout), with cc, gcc, clang, gzip, tar,
# make, and the Rust names absent -- verified absent, not
# shimmed, before the run. The seed is therefore
# decompressed by python3, compiled by the payload's
# TinyCC against its musl, self-built through that payload
# (failing cc shims inside seed-build.sh guard that step
# too), fixed-point-checked, fixture-checked, and finally
# embedded with the same payload archived by python3,
# since the farm has no tar/gzip either. seed-build.sh's
# own lone-copy proof then runs inside the same farm.
# Afterwards, still in the farm: the built gwc alone in an
# empty directory runs and --static-builds the fixture,
# payload-extract.sh turns its embedded archive back into
# a payload directory whose tcc hashes identically to the
# input payload's and compiles a hello program, and the
# cheap refusals fire (--no-cc with a missing payload
# directory, --no-cc under GW_NO_PAYLOAD=1).
#
# Setup is the honest exception: a payload must exist
# before any of this. Pass PAYLOAD_DIR (or set
# GW_SEED_PAYLOAD) to use a prebuilt one -- from
# payload-build.sh on a machine with a cc, or extracted
# from a release gwc with payload-extract.sh -- and the
# whole script then needs no cc at all. Without one, the
# script builds the payload from vendor/ first, on the
# normal PATH, which needs cc/make/tar once; that setup
# phase is labelled in the output and is not part of the
# proof. Linux x86-64 only, like the payload.
#
# What this does not re-prove: a full second bootstrap
# through the extracted payload (--from-gwc). The
# extraction is proven byte-for-byte against the payload
# that just bootstrapped, and --from-gwc feeds that same
# directory into the same --no-cc path, so the composed
# route is covered piecewise without doubling a
# multi-minute proof.
#
# Bounds: timeout + nice per command; GW_SEED_TIMEOUT_S
# (default 900) bounds each seed-build step, as there.
set -eu
cd "$(dirname "$0")/.."

fail() { echo "check-seed-no-cc FAIL: $*" >&2; exit 1; }

[ $# -le 1 ] || {
    echo "usage: sh selfhost/check-seed-no-cc.sh [PAYLOAD_DIR]" >&2
    exit 2
}
payload=${1:-${GW_SEED_PAYLOAD:-}}
if [ -n "$payload" ]; then
    case $payload in
        /*) ;;
        *) payload=$(pwd)/$payload ;;
    esac
    [ -d "$payload" ] || fail "payload '$payload' is not a directory"
fi

timeout_s=${GW_SEED_TIMEOUT_S:-900}
case $timeout_s in
    ''|*[!0-9]*) fail "GW_SEED_TIMEOUT_S must be a positive integer, got '$timeout_s'" ;;
esac
[ "$timeout_s" -gt 0 ] || fail "GW_SEED_TIMEOUT_S must be positive"
command -v timeout > /dev/null 2>&1 \
    || fail "timeout not found on PATH (the harness bounds" \
        "every command with it)"
run_bounded() { timeout -k 5 "$timeout_s" nice -n 10 "$@"; }

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-seed-no-cc.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM
mkdir -p "$work/home" "$work/tmp"

if [ -z "$payload" ]; then
    echo "== setup (not the proof): build the payload from"
    echo "   vendor/ once; this phase may use a system cc."
    echo "   Pass a prebuilt PAYLOAD_DIR to skip it entirely."
    run_bounded sh selfhost/payload-build.sh \
        "$work/gwc-payload" > "$work/payload-build.log" 2>&1 \
        || { cat "$work/payload-build.log" >&2; \
             fail "payload-build.sh failed (setup phase)"; }
    cat "$work/payload-build.log"
    payload="$work/gwc-payload"
else
    echo "== setup: using prebuilt payload $payload"
fi
[ -x "$payload/bin/tcc" ] \
    || fail "payload '$payload' has no executable bin/tcc"

# The restricted PATH farm. Only these tools may exist
# for the proof phase; everything the bootstrap scripts
# and the built gwc legitimately spawn is listed, and the
# forbidden names are asserted absent below. readlink is
# there because gwc's companion-payload lookup uses it;
# the embedded pathway does not need it.
echo "== farm: restricted PATH with no cc, gzip, tar, or Rust"
mkdir -p "$work/farm"
for tool in sh env dirname basename mktemp rm mkdir cp mv \
        chmod cat awk grep cut head tail od wc tr cmp ls \
        sha256sum python3 nice timeout readlink; do
    src=$(command -v "$tool") \
        || fail "required tool '$tool' not found on PATH"
    ln -s "$src" "$work/farm/$tool"
done
for tool in cc gcc clang musl-gcc gzip tar make cargo \
        rustc rustup gw; do
    if env -i PATH="$work/farm" sh -c \
            "command -v $tool" > /dev/null 2>&1; then
        fail "'$tool' is resolvable in the restricted PATH;" \
            "the proof would not prove its absence"
    fi
done
echo "farm ok: $(ls "$work/farm" | wc -l | tr -d ' ') tools," \
    "cc/gcc/clang/gzip/tar/make/cargo/rustc absent"

# Every proof-phase command runs through this: empty
# environment, farm PATH, scratch HOME/TMPDIR, bounded.
in_farm() {
    env -i PATH="$work/farm" HOME="$work/home" \
        TMPDIR="$work/tmp" GW_SEED_TIMEOUT_S="$timeout_s" \
        GW_PAYLOAD_TIMEOUT_S="$timeout_s" \
        timeout -k 5 "$timeout_s" nice -n 10 "$@"
}
# The seed build is several individually bounded steps
# (check, emit, self-build, check, emit, fixture, embed,
# lone proof); its outer bound is the sum, not one step.
in_farm_long() {
    env -i PATH="$work/farm" HOME="$work/home" \
        TMPDIR="$work/tmp" GW_SEED_TIMEOUT_S="$timeout_s" \
        GW_PAYLOAD_TIMEOUT_S="$timeout_s" \
        timeout -k 5 $((timeout_s * 8)) nice -n 10 "$@"
}

echo "== refusals: --no-cc without a usable payload fails fast"
if in_farm sh selfhost/seed-build.sh "$work/never" --no-cc \
        --payload-dir "$work/no-such-payload" \
        > "$work/refuse1.log" 2>&1; then
    fail "--no-cc with a missing payload directory succeeded"
fi
grep -q "payload" "$work/refuse1.log" \
    || { cat "$work/refuse1.log" >&2; \
         fail "missing-payload refusal does not name the payload"; }
if env -i PATH="$work/farm" HOME="$work/home" \
        TMPDIR="$work/tmp" GW_NO_PAYLOAD=1 \
        timeout -k 5 "$timeout_s" nice -n 10 \
        sh selfhost/seed-build.sh "$work/never" --no-cc \
        --payload-dir "$payload" \
        > "$work/refuse2.log" 2>&1; then
    fail "--no-cc under GW_NO_PAYLOAD=1 succeeded"
fi
grep -q "GW_NO_PAYLOAD" "$work/refuse2.log" \
    || { cat "$work/refuse2.log" >&2; \
         fail "GW_NO_PAYLOAD refusal does not name the variable"; }
[ ! -e "$work/never" ] || fail "a refusal left an output behind"
echo "refusals ok: missing payload and GW_NO_PAYLOAD named"

echo "== proof: seed-build --no-cc --payload in the farm"
echo "   (seed decompressed by python3, compiled by the"
echo "   payload TinyCC, self-built through the payload,"
echo "   payload embedded by python3; no cc/gzip/tar exists)"
in_farm_long sh selfhost/seed-build.sh "$work/gwc" --no-cc \
    --payload-dir "$payload" --payload \
    || fail "seed-build.sh --no-cc --payload failed in the farm"
[ -x "$work/gwc" ] || fail "built gwc missing after --no-cc build"
ls -lh "$work/gwc" | awk '{print "  built gwc: " $5 " " $9}'

echo "== proof: the built gwc alone, still in the farm"
mkdir -p "$work/alone"
cp "$work/gwc" "$work/alone/gwc"
chmod 755 "$work/alone/gwc"
[ "$(ls "$work/alone" | wc -l | tr -d ' ')" = 1 ] \
    || fail "the alone directory does not hold exactly one file"
got=$(env -i PATH="$work/farm" HOME="$work/home" \
    TMPDIR="$work/tmp" GW_NO_CACHE=1 \
    GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    timeout -k 5 "$timeout_s" nice -n 10 \
    "$work/alone/gwc" run selfhost/fixture.gw) \
    || fail "lone gwc run fixture.gw failed in the farm"
[ "$got" = "12503" ] \
    || fail "lone gwc run fixture printed '$got', want 12503"
env -i PATH="$work/farm" HOME="$work/home" \
    TMPDIR="$work/tmp" GW_NO_CACHE=1 \
    GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    timeout -k 5 "$timeout_s" nice -n 10 \
    "$work/alone/gwc" build --static selfhost/fixture.gw \
    -o "$work/fixture-bin" > "$work/fixture-build.log" 2>&1 \
    || { cat "$work/fixture-build.log" >&2; \
         fail "lone gwc build --static failed in the farm"; }
grep -q "(payload)" "$work/fixture-build.log" \
    || { cat "$work/fixture-build.log" >&2; \
         fail "lone gwc build did not report (payload)"; }
got=$(in_farm "$work/fixture-bin") \
    || fail "lone-gwc-built fixture exited non-zero"
[ "$got" = "12503" ] \
    || fail "lone-gwc-built fixture printed '$got', want 12503"
echo "lone gwc ok: run and --static build print 12503," \
    "no cc on PATH"

echo "== proof: extract the embedded payload back out"
in_farm sh selfhost/payload-extract.sh "$work/gwc" \
    "$work/extracted" \
    || fail "payload-extract.sh failed in the farm"
want_tcc=$(sha256sum "$payload/bin/tcc" | awk '{print $1}')
got_tcc=$(sha256sum "$work/extracted/bin/tcc" | awk '{print $1}')
[ "$got_tcc" = "$want_tcc" ] \
    || fail "extracted tcc differs from the payload tcc"
printf '#include <stdio.h>\nint main(void) { puts("hello"); return 0; }\n' \
    > "$work/hello.c"
in_farm "$work/extracted/bin/tcc" \
    "-B$work/extracted/lib/tcc" -nostdinc \
    "-I$work/extracted/lib/tcc/include" \
    "-I$work/extracted/include" \
    -include "$work/extracted/include/gw-tcc-compat.h" \
    -nostdlib -static -o "$work/hello" \
    "$work/extracted/lib/crt1.o" \
    "$work/extracted/lib/crti.o" "$work/hello.c" \
    "-L$work/extracted/lib" -lc \
    "$work/extracted/lib/crtn.o" \
    || fail "extracted payload tcc cannot compile hello.c"
got=$(in_farm "$work/hello") || fail "hello exited non-zero"
[ "$got" = "hello" ] || fail "hello printed '$got', want hello"
echo "extract ok: tcc byte-identical, compiles and runs hello"

echo "check-seed-no-cc ok: gwc bootstrapped from the C seed"
echo "  with no cc, gzip, tar, make, or Rust on PATH; the"
echo "  payload TinyCC compiled the seed, the result"
echo "  self-built through the payload, re-emitted the seed"
echo "  byte-identically, and carries the payload embedded"
