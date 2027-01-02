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
#      stripped. Debug parity: emit-c -g carries #line
#      directives to the .gw source (plain emit-c carries
#      none), build -g links -g -O0 unstripped with DWARF
#      naming the .gw file/line (addr2line/gdb when the
#      host has them), multi-file imports and std: modules
#      #line to their file/import name, debug locals keep
#      their source names, and -g --release is refused.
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

echo "== debug: emit-c -g #line, build -g DWARF unstripped"
cat > "$work/proj/debug.gw" <<'GW'
fn add(a: int, b: int) -> int {
    let total = a + b
    return total
}
fn main() {
    print(add(20, 22))
}
GW
run_bounded "$work/gwc-new" emit-c -g "$work/proj/debug.gw" \
    > "$work/debug.c" 2> "$work/build.out" \
    || { cat "$work/build.out" >&2; fail "emit-c -g failed"; }
grep -q '#line 1 ".*/debug.gw"' "$work/debug.c" \
    || fail "emit-c -g has no #line for the fn declaration"
grep -q '#line 2 ".*/debug.gw"' "$work/debug.c" \
    || fail "emit-c -g has no #line for the let statement"
grep -q '#line 6 ".*/debug.gw"' "$work/debug.c" \
    || fail "emit-c -g has no #line for the print statement"
run_bounded "$work/gwc-new" emit-c "$work/proj/debug.gw" \
    > "$work/plain.c" 2> "$work/build.out" \
    || { cat "$work/build.out" >&2; fail "plain emit-c failed"; }
if grep -q '^#line' "$work/plain.c"; then
    fail "plain emit-c carries #line directives"
fi
before=$(cc_calls)
run_bounded "$work/gwc-new" build -g "$work/proj/debug.gw" \
    -o "$work/proj/prog-debug" > "$work/build.out" 2>&1 \
    || { cat "$work/build.out" >&2; fail "debug build failed"; }
[ "$("$work/proj/prog-debug")" = "42" ] \
    || fail "debug binary output wrong"
[ "$(cc_calls)" -gt "$before" ] \
    || fail "debug build was served the release cache entry"
if command -v file > /dev/null 2>&1; then
    file "$work/proj/prog-debug" | grep -q "not stripped" \
        || fail "debug binary is stripped: $(file "$work/proj/prog-debug")"
fi
if command -v readelf > /dev/null 2>&1; then
    readelf -S "$work/proj/prog-debug" | grep -q ".debug_line" \
        || fail "debug binary has no .debug_line section"
    echo "debug DWARF ok: .debug_line present, not stripped"
else
    echo "debug DWARF section check skipped: no readelf"
fi
if command -v addr2line > /dev/null 2>&1 \
    && command -v nm > /dev/null 2>&1; then
    add_addr=$(nm "$work/proj/prog-debug" \
        | awk '$3 ~ /(^|_)add$/ {print $1; exit}')
    [ -n "$add_addr" ] || fail "debug binary has no add symbol"
    addr2line -f -e "$work/proj/prog-debug" "$add_addr" \
        > "$work/addr2line.out" 2>&1 \
        || fail "addr2line failed on the debug binary"
    grep -q "debug.gw:" "$work/addr2line.out" \
        || fail "addr2line does not map add to debug.gw: $(cat "$work/addr2line.out")"
    echo "debug addr2line ok: $(tr '\n' ' ' < "$work/addr2line.out")"
else
    echo "debug addr2line check skipped: no addr2line/nm"
fi
if command -v gdb > /dev/null 2>&1; then
    gdb -batch -ex "set pagination off" \
        -ex "break debug.gw:3" -ex run \
        -ex "info locals" -ex "print total" -ex bt \
        -ex continue \
        "$work/proj/prog-debug" > "$work/gdb.out" 2>&1 \
        || true
    grep -q "debug.gw:3" "$work/gdb.out" \
        || fail "gdb does not stop at debug.gw:3: $(cat "$work/gdb.out")"
    grep -q "total = 42" "$work/gdb.out" \
        || fail "gdb locals do not show total = 42: $(cat "$work/gdb.out")"
    echo "debug gdb ok: breakpoint at debug.gw:3, total = 42"
else
    echo "debug gdb check skipped: no gdb"
fi
# Multi-file + std: imports and local names: an imported
# file #lines to its canonical path, a std: module to its
# import name (std:math, no file on disk), generated code
# resets to gw-generated instead of inheriting the last
# .gw line, and debug locals carry their source names
# (a name that would shadow libc, like printf, keeps the
# generated _gw_vN instead).
cat > "$work/proj/debug-lib.gw" <<'GW'
fn compute(base: int) -> int {
    let doubled = base * 2
    let shifted = doubled + 2
    return shifted
}
GW
cat > "$work/proj/debug-main.gw" <<'GW'
import "debug-lib.gw"
import "std:math"
fn main() {
    let start = 20
    let result = compute(start)
    let values = [10.0, 20.0, 30.0]
    let average = math_mean(values)
    let printf = 7
    print(result)
    print(average)
    print(printf)
}
GW
run_bounded "$work/gwc-new" emit-c -g "$work/proj/debug-main.gw" \
    > "$work/debug-multi.c" 2> "$work/build.out" \
    || { cat "$work/build.out" >&2; fail "emit-c -g multi-file failed"; }
grep -q '#line 1 ".*/debug-lib.gw"' "$work/debug-multi.c" \
    || fail "emit-c -g has no #line for the imported file"
grep -q '#line 3 ".*/debug-main.gw"' "$work/debug-multi.c" \
    || fail "emit-c -g has no #line for the entry main"
grep -q '#line [0-9][0-9]* "std:math"' "$work/debug-multi.c" \
    || fail "emit-c -g has no #line for std:math"
grep -q '#line 1 "gw-generated"' "$work/debug-multi.c" \
    || fail "emit-c -g has no gw-generated reset"
grep -q 'long long doubled =' "$work/debug-multi.c" \
    || fail "debug local doubled does not keep its source name"
grep -q 'compute(long long base)' "$work/debug-multi.c" \
    || fail "debug parameter base does not keep its source name"
if grep -q 'long long printf' "$work/debug-multi.c"; then
    fail "debug local printf shadows the libc printf"
fi
run_bounded "$work/gwc-new" build -g "$work/proj/debug-main.gw" \
    -o "$work/proj/prog-debug-multi" > "$work/build.out" 2>&1 \
    || { cat "$work/build.out" >&2; fail "multi-file debug build failed"; }
got=$("$work/proj/prog-debug-multi" | tr '\n' ' ')
[ "$got" = "42 20.0 7 " ] \
    || fail "multi-file debug binary printed '$got'"
if command -v addr2line > /dev/null 2>&1 \
    && command -v nm > /dev/null 2>&1; then
    for sym in compute math_mean; do
        sym_addr=$(nm "$work/proj/prog-debug-multi" \
            | awk -v s="$sym" '$3 == s {print $1; exit}')
        [ -n "$sym_addr" ] || fail "debug binary has no $sym symbol"
        addr2line -f -e "$work/proj/prog-debug-multi" "$sym_addr" \
            > "$work/addr2line.out" 2>&1 \
            || fail "addr2line failed on $sym"
        case $sym in
        compute) want="debug-lib.gw:" ;;
        *) want="std:math:" ;;
        esac
        grep -q "$want" "$work/addr2line.out" \
            || fail "addr2line does not map $sym to $want: $(cat "$work/addr2line.out")"
    done
    echo "debug addr2line ok: compute in debug-lib.gw, math_mean in std:math"
fi
if command -v readelf > /dev/null 2>&1; then
    readelf --debug-dump=info "$work/proj/prog-debug-multi" \
        2>/dev/null | grep -q "DW_AT_name.*: doubled$" \
        || fail "DWARF has no local named doubled"
    echo "debug DWARF ok: local doubled by source name"
fi
if command -v gdb > /dev/null 2>&1; then
    gdb -batch -ex "set pagination off" \
        -ex "break debug-lib.gw:3" -ex "break math_mean" \
        -ex run -ex "info locals" -ex next \
        -ex "print shifted" -ex bt -ex continue -ex bt \
        -ex continue \
        "$work/proj/prog-debug-multi" > "$work/gdb.out" 2>&1 \
        || true
    grep -q "doubled = 40" "$work/gdb.out" \
        || fail "gdb locals do not show doubled = 40: $(cat "$work/gdb.out")"
    grep -q '= 42' "$work/gdb.out" \
        || fail "gdb next/print does not show shifted 42: $(cat "$work/gdb.out")"
    grep -q "gw-generated" "$work/gdb.out" \
        || fail "gdb main frame is not gw-generated: $(cat "$work/gdb.out")"
    grep -q "std:math" "$work/gdb.out" \
        || fail "gdb math_mean frame is not std:math: $(cat "$work/gdb.out")"
    echo "debug gdb ok: import step/locals, std:math frame, gw-generated main"
fi
before=$(cc_calls)
run_bounded "$work/gwc-new" build -g "$work/proj/debug.gw" \
    -o "$work/proj/prog-debug" > "$work/build.out" 2>&1 \
    || { cat "$work/build.out" >&2; fail "cached debug build failed"; }
[ "$(cc_calls)" = "$before" ] \
    || fail "cached debug build still invoked cc"
if run_bounded "$work/gwc-new" build -g --release \
    "$work/proj/debug.gw" -o "$work/proj/prog-debug" \
    > "$work/build.out" 2>&1; then
    fail "-g --release was accepted"
fi
grep -q "E_CLI" "$work/build.out" \
    || fail "-g --release refusal is not E_CLI: $(cat "$work/build.out")"
echo "debug ok: #line emit, unstripped DWARF build, cache, -g/--release refused"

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
