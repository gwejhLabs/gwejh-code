#!/bin/sh
# Native backend + Rust-free bootstrap proof.
#
# Usage: sh selfhost/check-native.sh /path/to/old-gwc
#        GWC_OLD=/path/to/old-gwc sh selfhost/check-native.sh
#
# The old gwc is any gwc binary built earlier (by the Rust
# stage 0 in check-gwc.sh, or by a previous run of this
# script). This script never invokes ./gw, cargo, or rustc:
# shims for all three sit first on PATH and fail the run if
# anything calls them. With only the old gwc and cc it proves:
#   1. Bootstrap: old gwc builds a new gwc from
#      selfhost/gwc.gw (check + emit + cc, no Rust), and the
#      new gwc checks gwc.gw itself.
#   2. Release parity: build --release -o (gw syntax) uses
#      -O3 + section GC + strip; the binary runs and is
#      stripped.
#   3. Cache parity: a repeat build is served from
#      GW_CACHE_DIR without invoking cc (counted through a
#      CC wrapper), editing an imported file invalidates it,
#      a corrupted entry is a miss, and GW_NO_CACHE=1
#      bypasses it. A patched compiler (a copy of the new
#      gwc with its bool-print template literal patched in
#      place, same --version) sharing the cache must miss
#      and rebuild instead of serving the pre-patch binary,
#      and each compiler then hits only its own entry.
#   4. Static/musl pathway: build --static links statically
#      through the cc pathway (a probed musl-gcc when one is
#      on PATH, else $CC/cc -static); the result runs and is
#      statically linked. Needs a static libc for that cc;
#      GW_NATIVE_SKIP_STATIC=1 skips only this step, loudly.
#   5. Embedded runtime: the gw-runtime marker on the first
#      line of the emitted C verifies against the SHA-256 of
#      the header bytes that follow it.
#
# Bounds: GW_NATIVE_TIMEOUT_S (default 1800) per command; the
# self-build stage alone measured about 13 minutes on the lab
# VPS after the 1.7.5 merge grew gwc.gw, and about a minute
# (check + emit) after the gw176-v string-builder/map-index
# work. The generous bound stays for loaded boxes.
set -eu
cd "$(dirname "$0")/.."

old=${1:-${GWC_OLD:-}}
[ -n "$old" ] || { echo "usage: sh selfhost/check-native.sh /path/to/old-gwc" >&2; exit 2; }
case $old in /*) ;; *) old=$(pwd)/$old ;; esac
[ -x "$old" ] || { echo "check-native FAIL: old gwc '$old' not executable" >&2; exit 1; }
command -v cc > /dev/null 2>&1 || { echo "check-native FAIL: cc not found" >&2; exit 1; }
command -v python3 > /dev/null 2>&1 || { echo "check-native FAIL: python3 not found (marker check)" >&2; exit 1; }

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-native.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM
fail() { echo "check-native FAIL: $*" >&2; exit 1; }
timeout_s=${GW_NATIVE_TIMEOUT_S:-1800}
run_bounded() { timeout -k 5 "$timeout_s" nice -n 10 "$@"; }

# Rust-free proof: any gw/cargo/rustc call fails loudly.
mkdir -p "$work/shim"
for tool in gw cargo rustc; do
    printf '#!/bin/sh\necho "check-native FAIL: %s invoked; bootstrap must not need Rust" >&2\nexit 99\n' "$tool" > "$work/shim/$tool"
    chmod +x "$work/shim/$tool"
done
PATH="$work/shim:$PATH"
export PATH

echo "== bootstrap: old gwc builds new gwc from selfhost/gwc.gw (no Rust)"
export GW_CACHE_DIR="$work/cache"
run_bounded "$old" build selfhost/gwc.gw -o "$work/gwc-new" \
    || fail "old gwc cannot build gwc.gw"
[ -x "$work/gwc-new" ] || fail "new gwc missing after bootstrap build"
run_bounded "$work/gwc-new" check selfhost/gwc.gw > "$work/check.out" 2>&1 \
    || { cat "$work/check.out" >&2; fail "new gwc rejects gwc.gw"; }
[ ! -s "$work/check.out" ] || fail "new gwc check gwc.gw was not silent"
echo "bootstrap ok: new gwc built and checks its own source"

# cc wrapper counts invocations for the cache proof.
printf '#!/bin/sh\necho call >> "%s/cc-count"\nexec %s "$@"\n' \
    "$work" "$(command -v cc)" > "$work/cc-wrap"
chmod +x "$work/cc-wrap"
: > "$work/cc-count"
cc_calls() { wc -l < "$work/cc-count" | tr -d ' '; }
export CC="$work/cc-wrap"
export GW_CACHE_DIR="$work/cache-hello"

mkdir -p "$work/proj"
printf 'fn answer() -> int { return 42 }\n' > "$work/proj/lib.gw"
printf 'import "lib.gw"\nfn main() { print(answer()) }\n' > "$work/proj/main.gw"

echo "== release: build --release -o, stripped, runs"
run_bounded "$work/gwc-new" build "$work/proj/main.gw" --release \
    -o "$work/proj/prog" > "$work/build.out" 2>&1 \
    || { cat "$work/build.out" >&2; fail "release build failed"; }
[ "$("$work/proj/prog")" = "42" ] || fail "release binary output wrong"
if command -v file > /dev/null 2>&1; then
    file "$work/proj/prog" | grep -q stripped \
        || fail "release binary is not stripped: $(file "$work/proj/prog")"
fi
[ "$(cc_calls)" -ge 1 ] || fail "cc wrapper was not used"
echo "release ok ($(cc_calls) cc call(s))"

echo "== cache: repeat build skips cc, import edit invalidates"
before=$(cc_calls)
run_bounded "$work/gwc-new" build "$work/proj/main.gw" --release \
    -o "$work/proj/prog" > "$work/build.out" 2>&1 \
    || fail "cached build failed"
[ ! -s "$work/build.out" ] \
    || fail "cached build was not silent: $(cat "$work/build.out")"
[ "$(cc_calls)" = "$before" ] || fail "cached build still invoked cc"
printf 'fn answer() -> int { return 44 }\n' > "$work/proj/lib.gw"
run_bounded "$work/gwc-new" build "$work/proj/main.gw" --release \
    -o "$work/proj/prog" > "$work/build.out" 2>&1 \
    || fail "rebuild after import edit failed"
[ "$("$work/proj/prog")" = "44" ] || fail "import edit did not invalidate cache"
[ "$(cc_calls)" -gt "$before" ] || fail "import edit did not re-invoke cc"
for entry in "$GW_CACHE_DIR"/*; do printf 'corrupt' > "$entry"; done
before=$(cc_calls)
run_bounded "$work/gwc-new" build "$work/proj/main.gw" --release \
    -o "$work/proj/prog" > "$work/build.out" 2>&1 \
    || fail "build over corrupted cache failed"
[ "$(cc_calls)" -gt "$before" ] || fail "corrupted cache entry was trusted"
before=$(cc_calls)
GW_NO_CACHE=1 run_bounded "$work/gwc-new" build "$work/proj/main.gw" \
    --release -o "$work/proj/prog" > "$work/build.out" 2>&1 \
    || fail "GW_NO_CACHE build failed"
[ "$(cc_calls)" -gt "$before" ] || fail "GW_NO_CACHE=1 still used the cache"
# A patched compiler must not serve the pre-patch binary:
# copy gwc-new and patch its bool-print template literal in
# place (same length, same --version), so the copy emits
# TRUE where gwc-new emits true for the same source. Sharing
# one cache dir (and the same CC wrapper, so only the
# compiler identity differs), the patched copy must miss and
# rebuild, then hit its own entry; gwc-new must still hit
# only its own.
printf 'fn main() { print(true) }\n' > "$work/proj/bool.gw"
export GW_CACHE_DIR="$work/cache-bool"
run_bounded "$work/gwc-new" build "$work/proj/bool.gw" \
    -o "$work/proj/bool-bin" > "$work/build.out" 2>&1 \
    || fail "bool build failed"
[ "$("$work/proj/bool-bin")" = "true" ] \
    || fail "bool binary output wrong"
python3 - "$work/gwc-new" "$work/gwc-patched" <<'PY' \
    || fail "cannot patch gwc copy (template literal moved?)"
import sys
data = open(sys.argv[1], "rb").read()
old, new = b'"true" : "false"', b'"TRUE" : "FALSE"'
assert len(old) == len(new) and data.count(old) > 0, \
    "bool template literal not found in gwc binary"
open(sys.argv[2], "wb").write(data.replace(old, new))
PY
chmod +x "$work/gwc-patched"
before=$(cc_calls)
run_bounded "$work/gwc-patched" build "$work/proj/bool.gw" \
    -o "$work/proj/bool-bin" > "$work/build.out" 2>&1 \
    || fail "patched-compiler build failed"
[ "$("$work/proj/bool-bin")" = "TRUE" ] \
    || fail "patched compiler served the pre-patch cached binary"
[ "$(cc_calls)" -gt "$before" ] \
    || fail "patched compiler hit the pre-patch cache entry"
before=$(cc_calls)
run_bounded "$work/gwc-patched" build "$work/proj/bool.gw" \
    -o "$work/proj/bool-bin" > "$work/build.out" 2>&1 \
    || fail "patched-compiler repeat build failed"
[ "$("$work/proj/bool-bin")" = "TRUE" ] \
    || fail "patched compiler repeat output wrong"
[ "$(cc_calls)" = "$before" ] \
    || fail "patched compiler repeat build still invoked cc"
run_bounded "$work/gwc-new" build "$work/proj/bool.gw" \
    -o "$work/proj/bool-bin" > "$work/build.out" 2>&1 \
    || fail "original-compiler repeat build failed"
[ "$("$work/proj/bool-bin")" = "true" ] \
    || fail "original compiler served the patched entry"
[ "$(cc_calls)" = "$before" ] \
    || fail "original compiler repeat build still invoked cc"
echo "cache ok: hit skips cc; import edit, corruption, GW_NO_CACHE, patched compiler all rebuild"

echo "== runtime marker: emitted C header verifies by SHA-256"
run_bounded "$work/gwc-new" emit "$work/proj/main.gw" > "$work/prog.c" \
    || fail "new gwc cannot emit main.gw"
python3 - "$work/prog.c" <<'PY' || fail "gw-runtime marker does not verify"
import hashlib, re, sys
data = open(sys.argv[1], "rb").read()
m = re.match(rb"/\* gw-runtime: selfhost-gw/1 sha256:([0-9a-f]{64}) bytes:(\d+) \*/\n", data)
assert m, "marker line missing"
header = data[m.end():m.end() + int(m.group(2))]
assert len(header) == int(m.group(2)), "header truncated"
assert hashlib.sha256(header).hexdigest().encode() == m.group(1), "sha256 mismatch"
print("runtime marker ok: %d header bytes, sha256 %s" % (len(header), m.group(1).decode()[:16]))
PY

if [ "${GW_NATIVE_SKIP_STATIC:-}" = "1" ]; then
    echo "static SKIPPED (GW_NATIVE_SKIP_STATIC=1): no static libc proven on this host"
else
    echo "== static: build --release --static through the cc pathway"
    export GW_CACHE_DIR="$work/cache-static"
    run_bounded "$work/gwc-new" build --release --static \
        "$work/proj/main.gw" -o "$work/proj/prog-static" \
        > "$work/build.out" 2>&1 \
        || { cat "$work/build.out" >&2; fail "static build failed (needs static libc or musl-gcc; GW_NATIVE_SKIP_STATIC=1 to skip)"; }
    [ "$("$work/proj/prog-static")" = "44" ] || fail "static binary output wrong"
    if command -v file > /dev/null 2>&1; then
        file "$work/proj/prog-static" | grep -q 'statically linked' \
            || fail "static binary is not statically linked: $(file "$work/proj/prog-static")"
        file "$work/proj/prog-static"
    fi
    echo "static ok"
fi

echo "check-native ok: bootstrap without Rust, release, cache, runtime marker proven"
