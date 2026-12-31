#!/bin/sh
# Build gwc from the checked-in C seed, with no Rust anywhere.
#
# Usage: sh selfhost/seed-build.sh [OUTPUT] [--payload]
#        (default OUTPUT: ./gwc)
#
# With --payload, the companion TinyCC/musl payload is also
# built (selfhost/payload-build.sh, from vendor/) into
# gwc-payload/ beside OUTPUT, and the new gwc must then run
# and --static-build the fixture with failing cc/gcc/clang
# shims first on PATH: build/run through the payload need
# no system cc at use time. Building the payload itself
# needs cc, make, and tar once, here on the packager's
# machine. The release workflow's gwc-seed archive is built
# this way; without --payload nothing changes.
#
# The seed (selfhost/seed/gwc-seed.c.gz) is the C that gwc emits
# for selfhost/gwc.gw, stored gzip-compressed with SHA-256 sums
# for both the compressed and the plain form; see
# selfhost/seed/README.md for provenance and the trust model.
# This script is the official bootstrap and the release path
# for the seed-built gwc artifact:
#
#   1. Verify both SHA-256 sums, decompress the seed.
#   2. Build gwc-seed from the seed C with $CC (default cc)
#      and -lm. That, plus gzip and a SHA-256 tool, is the
#      whole toolchain: no cargo, no rustc, no ./gw. Failing
#      shims for gw/cargo/rustc/rustup sit first on PATH for
#      the whole run, like check-native.sh, so any Rust
#      invocation fails the build loudly instead of silently
#      becoming a dependency again.
#   3. gwc-seed checks selfhost/gwc.gw and emits it; the
#      emitted C must be byte-identical to the seed C. This
#      is the fixed point, and it also proves the seed still
#      matches the .gw sources in this tree: change gwc.gw or
#      anything it imports without refreshing the seed (see
#      update-seed.sh) and this step fails.
#   4. gwc-seed builds selfhost/gwc.gw itself (check + emit +
#      cc in one process) into the new gwc; the new gwc
#      checks gwc.gw and emits it byte-identically to the
#      seed again.
#   5. The new gwc checks, builds, and runs
#      selfhost/fixture.gw (expected output 12503).
#
# Only then is OUTPUT replaced (copy to a sibling temporary,
# then rename), so a failed run leaves a previous OUTPUT
# untouched.
#
# What this does not give you: gwc is not the Rust `gw`. It
# has no embedded TinyCC/musl payload, so without the
# companion gwc-payload/ beside it (--payload above) its
# build/run need a system cc at use time, not just at
# bootstrap time; its checker/emitter/Wasm stages are the
# selfhost subsets; and
# its command names differ (emit, emit-wasm, check prints
# ok, no --version/eval/test/signatures). The Rust gw stays
# the release binary for the platforms that need those; the
# seed retires Rust from producing a first gwc, which is the
# step that used to require it. The seed C is also
# Linux-flavoured (the emitted runtime uses pthread_getattr_np
# and the __data_start/_end linker symbols), so the seed
# artifact is built and proven on Linux; other hosts are not
# claimed.
#
# Bounds: every command runs under timeout + nice like the
# other selfhost scripts. GW_SEED_TIMEOUT_S bounds each
# command (default 900; a self-emit takes about a minute on
# the lab VPS, the whole script a few minutes). GW_SEED_CFLAGS
# overrides the seed compile flags (default -O1). -w is always
# passed: the generated C is warning-noisy by construction
# (int/pointer conversions in the array helpers) and the
# warnings would bury the build log; the fixed-point and
# fixture checks below are the correctness gate, not -Wall.
set -eu
cd "$(dirname "$0")/.."

out=${1:-./gwc}
want_payload=0
case ${2:-} in
    '') ;;
    --payload) want_payload=1 ;;
    *) echo "seed-build FAIL: unknown argument '$2' (want --payload)" >&2; exit 2 ;;
esac
[ $# -le 2 ] || { echo "seed-build FAIL: too many arguments" >&2; exit 2; }
case $out in
    /*) ;;
    *) out=$(pwd)/$out ;;
esac
[ ! -d "$out" ] || { echo "seed-build FAIL: output '$out' is a directory" >&2; exit 1; }
[ -d "$(dirname "$out")" ] || {
    echo "seed-build FAIL: output directory '$(dirname "$out")' does not exist" >&2
    exit 1
}

fail() { echo "seed-build FAIL: $*" >&2; exit 1; }

timeout_s=${GW_SEED_TIMEOUT_S:-900}
case $timeout_s in
    ''|*[!0-9]*) fail "GW_SEED_TIMEOUT_S must be a positive integer, got '$timeout_s'" ;;
esac
[ "$timeout_s" -gt 0 ] || fail "GW_SEED_TIMEOUT_S must be positive"

cc=${CC:-cc}
cflags=${GW_SEED_CFLAGS:--O1}
command -v "$cc" > /dev/null 2>&1 || fail "cc '$cc' not found on PATH (set CC)"
command -v gzip > /dev/null 2>&1 || fail "gzip not found on PATH"
command -v timeout > /dev/null 2>&1 || fail "timeout not found on PATH"

sha256_of() {
    if command -v sha256sum > /dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum > /dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        fail "no SHA-256 tool found (need sha256sum or shasum)"
    fi
}

# verify_sum FILE SUMFILE: first field of SUMFILE is the hash.
verify_sum() {
    want=$(awk 'NR == 1 {print $1}' "$2")
    case $want in
        *[!0-9a-f]*|'') fail "malformed SHA-256 in $2" ;;
    esac
    [ "${#want}" -eq 64 ] || fail "malformed SHA-256 in $2"
    got=$(sha256_of "$1")
    [ "$got" = "$want" ] || fail "SHA-256 mismatch for $1: got $got, want $want"
    echo "sha256 ok: $1 $got"
}

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-seed.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

run_bounded() { timeout -k 5 "$timeout_s" nice -n 10 "$@"; }

# Rust-free proof, same pattern as check-native.sh.
mkdir -p "$work/shim"
for tool in gw cargo rustc rustup; do
    printf '#!/bin/sh\necho "seed-build FAIL: %s invoked; the seed path must not need Rust" >&2\nexit 99\n' \
        "$tool" > "$work/shim/$tool"
    chmod +x "$work/shim/$tool"
done
PATH="$work/shim:$PATH"
export PATH
# The gwc self-build below must use the same cc as the seed
# compile, and must really run it (no cache hits).
CC=$cc
export CC

seed_gz=selfhost/seed/gwc-seed.c.gz
[ -f "$seed_gz" ] || fail "seed missing: $seed_gz"

echo "== seed: verify sums and decompress"
verify_sum "$seed_gz" selfhost/seed/gwc-seed.c.gz.sha256
run_bounded gzip -dc "$seed_gz" > "$work/gwc-seed.c" \
    || fail "gzip cannot decompress $seed_gz"
verify_sum "$work/gwc-seed.c" selfhost/seed/gwc-seed.c.sha256
echo "seed C: $(wc -c < "$work/gwc-seed.c" | tr -d ' ') bytes" \
     "($(wc -c < "$seed_gz" | tr -d ' ') bytes gzipped)"

echo "== seed: cc builds gwc-seed (only cc, no Rust)"
# $cflags is intentionally word-split.
# shellcheck disable=SC2086
run_bounded "$cc" $cflags -w -o "$work/gwc-seed" "$work/gwc-seed.c" -lm \
    || fail "cc failed to build the seed C"

echo "== fixed point: gwc-seed checks and re-emits gwc.gw"
run_bounded "$work/gwc-seed" check selfhost/gwc.gw > "$work/check.out" 2>&1 \
    || { cat "$work/check.out" >&2; fail "gwc-seed rejects selfhost/gwc.gw"; }
grep -qx ok "$work/check.out" || fail "gwc-seed check gwc.gw did not print ok"
run_bounded "$work/gwc-seed" emit selfhost/gwc.gw > "$work/regen.c" 2> "$work/emit.err" \
    || { cat "$work/emit.err" >&2; fail "gwc-seed failed to emit gwc.gw"; }
cmp -s "$work/gwc-seed.c" "$work/regen.c" \
    || fail "gwc-seed emits different C than the seed: seed is stale for these sources (refresh with selfhost/update-seed.sh)"
echo "fixed point ok: gwc-seed emit gwc.gw == seed C, byte for byte"

echo "== self-build: gwc-seed builds gwc.gw into the new gwc"
GW_NO_CACHE=1 GW_CACHE_DIR="$work/cache" \
    run_bounded "$work/gwc-seed" build selfhost/gwc.gw -o "$work/gwc-new" \
    || fail "gwc-seed cannot build selfhost/gwc.gw"
[ -x "$work/gwc-new" ] || fail "new gwc missing after self-build"
run_bounded "$work/gwc-new" check selfhost/gwc.gw > "$work/check2.out" 2>&1 \
    || { cat "$work/check2.out" >&2; fail "new gwc rejects selfhost/gwc.gw"; }
grep -qx ok "$work/check2.out" || fail "new gwc check gwc.gw did not print ok"
run_bounded "$work/gwc-new" emit selfhost/gwc.gw > "$work/regen2.c" 2> "$work/emit2.err" \
    || { cat "$work/emit2.err" >&2; fail "new gwc failed to emit gwc.gw"; }
cmp -s "$work/gwc-seed.c" "$work/regen2.c" \
    || fail "new gwc emits different C than the seed: no fixed point"
echo "self-build ok: new gwc checks gwc.gw and re-emits the seed C"

echo "== fixture: new gwc checks, builds, and runs fixture.gw"
run_bounded "$work/gwc-new" check selfhost/fixture.gw > "$work/fixture-check.out" 2>&1 \
    || { cat "$work/fixture-check.out" >&2; fail "new gwc rejects fixture.gw"; }
grep -qx ok "$work/fixture-check.out" || fail "new gwc check fixture.gw did not print ok"
GW_NO_CACHE=1 GW_CACHE_DIR="$work/cache" \
    run_bounded "$work/gwc-new" build selfhost/fixture.gw -o "$work/fixture-bin" \
    || fail "new gwc cannot build fixture.gw"
got=$(run_bounded "$work/fixture-bin") || fail "fixture binary exited non-zero"
[ "$got" = "12503" ] || fail "fixture binary printed '$got', want 12503"
got=$(GW_NO_CACHE=1 GW_CACHE_DIR="$work/cache" \
    run_bounded "$work/gwc-new" run selfhost/fixture.gw) \
    || fail "new gwc run fixture.gw exited non-zero"
[ "$got" = "12503" ] || fail "gwc run fixture.gw printed '$got', want 12503"
echo "fixture ok: check, build, and run all print 12503"

cp "$work/gwc-new" "$out.seed-tmp.$$"
chmod 755 "$out.seed-tmp.$$"
mv "$out.seed-tmp.$$" "$out"
echo "seed-build ok: $out built from the C seed with cc only;" \
     "fixed point and fixture verified, no Rust invoked"

if [ "$want_payload" = 1 ]; then
    payload_dir=$(dirname "$out")/gwc-payload
    echo "== payload: build companion payload beside $out"
    run_bounded sh selfhost/payload-build.sh "$payload_dir" \
        || fail "payload-build.sh failed"
    # Proof the payload really replaces the system cc at use
    # time: failing cc shims first on PATH, no cc overrides,
    # no cache. readlink (the exe-relative lookup) stays.
    mkdir -p "$work/cc-shim"
    for tool in cc gcc clang musl-gcc x86_64-linux-musl-gcc \
            aarch64-linux-musl-gcc; do
        printf '#!/bin/sh\necho "seed-build FAIL: %s invoked; the payload path must not need a system cc" >&2\nexit 99\n' \
            "$tool" > "$work/cc-shim/$tool"
        chmod +x "$work/cc-shim/$tool"
    done
    got=$(env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
        PATH="$work/cc-shim:$PATH" GW_NO_CACHE=1 \
        timeout -k 5 "$timeout_s" nice -n 10 \
        "$out" run selfhost/fixture.gw) \
        || fail "gwc run fixture.gw failed through the payload"
    [ "$got" = "12503" ] \
        || fail "payload gwc run fixture printed '$got', want 12503"
    env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
        PATH="$work/cc-shim:$PATH" GW_NO_CACHE=1 \
        timeout -k 5 "$timeout_s" nice -n 10 \
        "$out" build --static selfhost/fixture.gw \
            -o "$work/fixture-payload" > "$work/payload-build.out" \
        || fail "gwc build --static failed through the payload"
    grep -q "(payload)" "$work/payload-build.out" \
        || { cat "$work/payload-build.out" >&2; fail "payload build did not report (payload)"; }
    got=$(run_bounded "$work/fixture-payload") \
        || fail "payload-built fixture exited non-zero"
    [ "$got" = "12503" ] \
        || fail "payload-built fixture printed '$got', want 12503"
    echo "payload ok: $payload_dir beside $out; run and"
    echo "  --static build print 12503 with cc shims failing"
fi
