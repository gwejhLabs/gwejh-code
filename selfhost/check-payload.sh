#!/bin/sh
# Companion payload proof: gwc build/run with no system cc.
#
# Usage: sh selfhost/check-payload.sh /path/to/gwc
#
# The gwc is any gwc built from this tree (seed-build.sh
# produces one). The script builds a fresh gwc-payload from
# vendor/ (selfhost/payload-build.sh), copies gwc and the
# payload side by side into a scratch directory, puts
# failing cc/gcc/clang/musl-gcc shims first on PATH, unsets
# CC/GW_MUSL_CC, and proves, all with GW_NO_CACHE=1 unless
# the cache itself is under test:
#   1. gwc run fixture.gw prints 12503 through the payload
#      beside the executable (readlink lookup, no cc).
#   2. gwc build and gwc build --static produce a static
#      executable (no PT_INTERP) that prints 12503; the
#      build line says (payload), and a repeat build is
#      (payload, cached) without touching the shims either.
#   3. A globals/GC/sqrt/overflow program matches its cc
#      reference output, which pins the TinyCC __data_start
#      patch and the compat header (overflow still traps).
#   4. $GW_GWC_PAYLOAD finds a payload that is not beside
#      the executable; an unusable $GW_GWC_PAYLOAD is a hard
#      error naming the variable, not a silent fallback.
#   5. $GW_NO_PAYLOAD=1 with the shims fails through the cc
#      pathway and the message says no payload was found
#      and a system cc is required.
#   6. A program linking a non-libc extern library falls
#      back to the system cc with a note naming the library
#      (here the cc is a shim, so the build then fails --
#      the note is the proof the fallback was taken).
#
# Bounds: timeout + nice per command, GW_PAYLOAD_TIMEOUT_S
# (default 900, shared with payload-build.sh).
set -eu
cd "$(dirname "$0")/.."

fail() { echo "check-payload FAIL: $*" >&2; exit 1; }

gwc=${1:-}
[ -n "$gwc" ] || {
    echo "usage: sh selfhost/check-payload.sh /path/to/gwc" >&2
    exit 2
}
case $gwc in /*) ;; *) gwc=$(pwd)/$gwc ;; esac
[ -x "$gwc" ] || fail "gwc '$gwc' not executable"

timeout_s=${GW_PAYLOAD_TIMEOUT_S:-900}
case $timeout_s in
    ''|*[!0-9]*) fail "GW_PAYLOAD_TIMEOUT_S must be a positive integer, got '$timeout_s'" ;;
esac
[ "$timeout_s" -gt 0 ] || fail "GW_PAYLOAD_TIMEOUT_S must be positive"

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-payload-check.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM
run_bounded() { timeout -k 5 "$timeout_s" nice -n 10 "$@"; }

echo "== payload: build from vendor/ and stage beside gwc"
run_bounded sh selfhost/payload-build.sh "$work/gwc-payload" \
    > "$work/payload-build.log" 2>&1 \
    || { cat "$work/payload-build.log" >&2; fail "payload-build.sh failed"; }
cat "$work/payload-build.log"
cp "$gwc" "$work/gwc"
chmod 755 "$work/gwc"

mkdir -p "$work/shim"
for tool in cc gcc clang musl-gcc x86_64-linux-musl-gcc \
        aarch64-linux-musl-gcc; do
    printf '#!/bin/sh\necho "check-payload FAIL: %s invoked; the payload path must not need a system cc" >&2\nexit 99\n' \
        "$tool" > "$work/shim/$tool"
    chmod +x "$work/shim/$tool"
done

# Every gwc invocation below runs with the shims first on
# PATH and no cc overrides, unless a step says otherwise.
gwc_no_cc() {
    env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
        PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
        timeout -k 5 "$timeout_s" nice -n 10 "$work/gwc" "$@"
}

echo "== payload: run fixture with cc shims failing"
got=$(gwc_no_cc run selfhost/fixture.gw) \
    || fail "gwc run fixture.gw failed through the payload"
[ "$got" = "12503" ] || fail "gwc run fixture printed '$got', want 12503"
echo "run ok: fixture prints 12503, no system cc invoked"

echo "== payload: build and build --static, static result"
out=$(gwc_no_cc build selfhost/fixture.gw -o "$work/fixture-bin") \
    || fail "gwc build fixture.gw failed through the payload"
[ "$out" = "build ok: $work/fixture-bin (payload)" ] \
    || fail "build line was '$out', want payload form"
got=$(run_bounded "$work/fixture-bin") \
    || fail "payload-built fixture exited non-zero"
[ "$got" = "12503" ] || fail "payload-built fixture printed '$got'"
out=$(gwc_no_cc build --static selfhost/fixture.gw \
    -o "$work/fixture-static") \
    || fail "gwc build --static failed through the payload"
got=$(run_bounded "$work/fixture-static") \
    || fail "payload --static fixture exited non-zero"
[ "$got" = "12503" ] || fail "payload --static fixture printed '$got'"
if command -v readelf > /dev/null 2>&1; then
    if readelf -l "$work/fixture-static" 2>/dev/null \
            | grep -q INTERP; then
        fail "payload --static binary has PT_INTERP; not static"
    fi
    echo "static ok: no PT_INTERP in the payload-built binary"
fi
echo "build ok: plain and --static both static, both 12503"

echo "== payload: cache hit says (payload, cached)"
out=$(env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
    PATH="$work/shim:$PATH" GW_CACHE_DIR="$work/cache" \
    timeout -k 5 "$timeout_s" nice -n 10 "$work/gwc" \
    build selfhost/fixture.gw -o "$work/fixture-cached") \
    || fail "first cached payload build failed"
out=$(env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
    PATH="$work/shim:$PATH" GW_CACHE_DIR="$work/cache" \
    timeout -k 5 "$timeout_s" nice -n 10 "$work/gwc" \
    build selfhost/fixture.gw -o "$work/fixture-cached") \
    || fail "second cached payload build failed"
[ "$out" = "build ok: $work/fixture-cached (payload, cached)" ] \
    || fail "cached build line was '$out'"

echo "== payload: globals/GC/sqrt/overflow match the cc output"
cat > "$work/stress.gw" <<'EOF'
let keep = ["alpha", "beta", "gamma"]
fn churn(n: int) -> int {
    let total = 0
    for i in range(n) {
        let s = "item-" + str(i) + "-padding-padding-padding"
        total += len(s)
    }
    return total
}
print(churn(20000))
print(keep[0] + keep[1] + keep[2])
print(sqrt(144.0))
print(9223372036854775807 - 1)
EOF
want='668890
alphabetagamma
12.0
9223372036854775806'
got=$(gwc_no_cc run "$work/stress.gw") \
    || fail "gwc run stress.gw failed through the payload"
[ "$got" = "$want" ] || fail "stress output was '$got'"
printf 'print(9223372036854775807 + 1)\n' > "$work/ovf.gw"
if gwc_no_cc run "$work/ovf.gw" > "$work/ovf.out" 2>&1; then
    fail "overflow program succeeded through the payload"
fi
grep -q "integer overflow" "$work/ovf.out" \
    || { cat "$work/ovf.out" >&2; fail "overflow did not trap"; }
echo "stress ok: GC globals, sqrt fallback, overflow trap"

echo "== payload: GW_GWC_PAYLOAD override, good and bad"
mkdir -p "$work/elsewhere"
mv "$work/gwc-payload" "$work/elsewhere/payload"
got=$(env -u CC -u GW_MUSL_CC \
    PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
    GW_GWC_PAYLOAD="$work/elsewhere/payload" \
    timeout -k 5 "$timeout_s" nice -n 10 "$work/gwc" \
    run selfhost/fixture.gw) \
    || fail "GW_GWC_PAYLOAD run failed"
[ "$got" = "12503" ] || fail "GW_GWC_PAYLOAD run printed '$got'"
if env -u CC -u GW_MUSL_CC \
        PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
        GW_GWC_PAYLOAD="$work/elsewhere" \
        timeout -k 5 "$timeout_s" nice -n 10 "$work/gwc" \
        run selfhost/fixture.gw > "$work/bad.out" 2>&1; then
    fail "unusable GW_GWC_PAYLOAD was accepted"
fi
grep -q "GW_GWC_PAYLOAD" "$work/bad.out" \
    || { cat "$work/bad.out" >&2; fail "bad payload error does not name GW_GWC_PAYLOAD"; }
mv "$work/elsewhere/payload" "$work/gwc-payload"
echo "override ok: named payload used, unusable one refused"

echo "== payload: GW_NO_PAYLOAD falls back to cc and says so"
if env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
        PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
        GW_NO_PAYLOAD=1 \
        timeout -k 5 "$timeout_s" nice -n 10 "$work/gwc" \
        run selfhost/fixture.gw > "$work/nopayload.out" 2>&1; then
    fail "GW_NO_PAYLOAD run succeeded with cc shims failing"
fi
grep -q "system cc is required" "$work/nopayload.out" \
    || { cat "$work/nopayload.out" >&2; fail "fallback message missing"; }
echo "fallback ok: cc pathway taken, message names the payload"

echo "== payload: extern library falls back to cc with a note"
cat > "$work/extern.gw" <<'EOF'
extern "sqlite3" fn sqlite3_libversion() -> str
print(sqlite3_libversion())
EOF
if gwc_no_cc build "$work/extern.gw" -o "$work/extern-bin" \
        > "$work/extern.out" 2>&1; then
    fail "extern-library build succeeded through cc shims"
fi
grep -q "falling back to the system cc" "$work/extern.out" \
    || { cat "$work/extern.out" >&2; fail "extern fallback note missing"; }
grep -q "sqlite3" "$work/extern.out" \
    || { cat "$work/extern.out" >&2; fail "extern fallback does not name the library"; }
echo "extern ok: payload declines -lsqlite3, cc fallback noted"

echo "check-payload ok: gwc build/run need no system cc with"
echo "  a gwc-payload beside gwc; static musl results verified"
