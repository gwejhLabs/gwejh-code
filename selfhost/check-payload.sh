#!/bin/sh
# Embedded + companion payload proof: gwc build/run, no cc.
#
# Usage: sh selfhost/check-payload.sh /path/to/gwc
#
# The gwc is any gwc built from this tree (seed-build.sh
# produces one, plain or already embedded). The script
# builds a fresh payload from vendor/
# (selfhost/payload-build.sh), embeds it into a copy of gwc
# (selfhost/payload-embed.sh), strips another copy back to
# plain, puts failing cc/gcc/clang/musl-gcc shims first on
# PATH, unsets CC/GW_MUSL_CC, and proves, all with
# GW_NO_CACHE=1 unless the build cache itself is under
# test and a scratch GW_GWC_PAYLOAD_CACHE throughout:
#   1. One file alone in an empty directory: the embedded
#      gwc runs, builds, and --static-builds the fixture
#      (12503, static, no PT_INTERP, build line says
#      (payload)) with the cc shims failing; the payload
#      extraction lands in the cache with its SHA-256
#      marker, and two concurrent first builds against a
#      fresh extraction cache both succeed.
#   2. A repeat build is (payload, cached) without touching
#      the shims either.
#   3. A globals/GC/sqrt/overflow program matches its cc
#      reference output through the embedded payload, which
#      pins the TinyCC __data_start patch and the compat
#      header (overflow still traps).
#   4. Companion fallback: a plain gwc with a gwc-payload/
#      beside it runs the fixture; a gwc whose embedded
#      archive fails its SHA-256 falls back to the
#      companion beside it with a note; one whose footer
#      tar length is tampered with (the archive then does
#      not inflate to the claimed length) falls back to the
#      system cc with a note, so the cc shim fails it.
#   5. $GW_GWC_PAYLOAD finds a payload that is not beside
#      the executable; an unusable $GW_GWC_PAYLOAD is a
#      hard error naming the variable, not a silent
#      fallback.
#   6. $GW_NO_PAYLOAD=1 disables the embedded payload too
#      and fails through the cc pathway saying so; an
#      explicit $CC wins over the embedded payload and the
#      failure note says that instead.
#   7. A program linking a non-libc extern library falls
#      back to the system cc with a note naming the library
#      (here the cc is a shim, so the build then fails --
#      the note is the proof the fallback was taken).
#   8. Verified cache: the extraction carries
#      MANIFEST.sha256 and verifies against it; flipping a
#      byte in the cached bin/tcc, then in the cached
#      compat header, is caught on the next run, which
#      notes the failed verification, re-extracts from the
#      embedded archive, and still prints 12503 with the
#      cache verifying again and the tampered entry moved
#      aside -- the tampered compiler is never executed.
#   9. A companion payload whose files no longer match its
#      MANIFEST.sha256 is refused by payload-embed.sh and,
#      named through $GW_GWC_PAYLOAD, is a hard error
#      instead of being executed.
#  10. Build quality: a default payload build is pruned
#      to the runtime functions the program reaches (the
#      fixture was 389792 bytes unpruned, and must now be
#      well under that), --release through the payload
#      strips it further (no section headers) and still
#      runs, with no "flags are ignored" note, and the
#      stress program matches through a --release build
#      too. With a real system cc present, --release
#      instead compiles at cc -O3 against the payload
#      musl (still static, cached as its own identity),
#      and a cc that passes --version but fails the
#      build falls back to the payload TinyCC with a
#      note. The companion payload is also found with a
#      PATH holding only the failing shims (the readlink
#      system call needs no external program), and the
#      extern fallback note no longer claims there is no
#      usable payload when the payload merely declined
#      the library.
#  11. A -g build through the payload both ways: system
#      cc against the payload musl (static DWARF naming
#      the imported file and the std: import) and the
#      TinyCC fallback (tcc -g stabs naming the same).
#  12. Re-embedding the same payload into the embedded gwc
#      reproduces it byte for byte (the old archive is
#      stripped, the tar/gzip are deterministic), and
#      --strip returns a plain gwc that needs a companion
#      or a system cc again.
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

echo "== payload: build from vendor/, embed into a lone gwc"
run_bounded sh selfhost/payload-build.sh "$work/gwc-payload" \
    > "$work/payload-build.log" 2>&1 \
    || { cat "$work/payload-build.log" >&2; fail "payload-build.sh failed"; }
cat "$work/payload-build.log"
mkdir -p "$work/alone" "$work/plain"
run_bounded sh selfhost/payload-embed.sh "$gwc" \
    "$work/gwc-payload" "$work/alone/gwc" \
    || fail "payload-embed.sh failed"
run_bounded sh selfhost/payload-embed.sh --strip "$gwc" \
    "$work/plain/gwc" || fail "payload-embed.sh --strip failed"
[ "$(ls "$work/alone" | wc -l | tr -d ' ')" = 1 ] \
    || fail "the alone directory does not hold exactly one file"
ls -lh "$work/alone/gwc" "$work/plain/gwc" \
    | awk '{print "  " $5 " " $9}'

mkdir -p "$work/shim"
for tool in cc gcc clang musl-gcc x86_64-linux-musl-gcc \
        aarch64-linux-musl-gcc; do
    printf '#!/bin/sh\necho "check-payload FAIL: %s invoked; the payload path must not need a system cc" >&2\nexit 99\n' \
        "$tool" > "$work/shim/$tool"
    chmod +x "$work/shim/$tool"
done

# Every gwc invocation below runs with the shims first on
# PATH and no cc overrides, unless a step says otherwise.
alone_no_cc() {
    env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
        PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
        GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
        timeout -k 5 "$timeout_s" nice -n 10 \
        "$work/alone/gwc" "$@"
}

echo "== embedded: lone gwc runs fixture, cc shims failing"
got=$(alone_no_cc run selfhost/fixture.gw) \
    || fail "lone gwc run fixture.gw failed through the embedded payload"
[ "$got" = "12503" ] || fail "lone gwc run fixture printed '$got', want 12503"
marker=$(find "$work/payload-cache" -name .gwc-payload-sha256 \
    | head -n 1)
[ -n "$marker" ] \
    || fail "embedded extraction left no SHA-256 marker in the cache"
cache_dir=$(dirname "$marker")
[ -f "$cache_dir/MANIFEST.sha256" ] \
    || fail "embedded extraction left no MANIFEST.sha256 in the cache"
(cd "$cache_dir" && run_bounded sha256sum -c MANIFEST.sha256 \
        > /dev/null) \
    || fail "embedded extraction does not verify against its MANIFEST.sha256"
echo "run ok: fixture prints 12503, no system cc invoked,"
echo "  extraction cached at $(dirname "$marker")"

echo "== embedded: concurrent first builds, fresh cache"
rm -rf "$work/payload-cache-race"
for n in 1 2; do
    ( env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
        PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
        GW_GWC_PAYLOAD_CACHE="$work/payload-cache-race" \
        timeout -k 5 "$timeout_s" nice -n 10 \
        "$work/alone/gwc" build selfhost/fixture.gw \
            -o "$work/race-bin-$n" \
        > "$work/race-$n.out" 2>&1 \
        && "$work/race-bin-$n" >> "$work/race-$n.out" ) &
done
wait
for n in 1 2; do
    grep -q "(payload)" "$work/race-$n.out" \
        || { cat "$work/race-$n.out" >&2; fail "concurrent build $n did not report (payload)"; }
    grep -q "^12503$" "$work/race-$n.out" \
        || { cat "$work/race-$n.out" >&2; fail "concurrent build $n did not print 12503"; }
done
echo "race ok: both first builds extracted and printed 12503"

echo "== embedded: build and build --static, static result"
out=$(alone_no_cc build selfhost/fixture.gw -o "$work/fixture-bin") \
    || fail "lone gwc build fixture.gw failed through the embedded payload"
[ "$out" = "build ok: $work/fixture-bin (payload)" ] \
    || fail "build line was '$out', want payload form"
got=$(run_bounded "$work/fixture-bin") \
    || fail "embedded-payload-built fixture exited non-zero"
[ "$got" = "12503" ] || fail "embedded-payload-built fixture printed '$got'"
out=$(alone_no_cc build --static selfhost/fixture.gw \
    -o "$work/fixture-static") \
    || fail "lone gwc build --static failed through the embedded payload"
got=$(run_bounded "$work/fixture-static") \
    || fail "embedded-payload --static fixture exited non-zero"
[ "$got" = "12503" ] \
    || fail "embedded-payload --static fixture printed '$got'"
if command -v readelf > /dev/null 2>&1; then
    if readelf -l "$work/fixture-static" 2>/dev/null \
            | grep -q INTERP; then
        fail "embedded-payload --static binary has PT_INTERP; not static"
    fi
    echo "static ok: no PT_INTERP in the payload-built binary"
fi
echo "build ok: plain and --static both static, both 12503"

echo "== embedded: pruned default, stripped --release"
# Unpruned, the fixture payload build was 389792 bytes:
# the whole emitted runtime plus every musl member it
# referenced. Pruning unreachable runtime functions
# before TinyCC runs must land far below that, and
# --release strips section headers and symbol tables
# on top. Bounds are loose (musl/TinyCC revisions move
# the exact bytes); the order of magnitude is the proof.
fixture_size=$(wc -c < "$work/fixture-bin" | tr -d ' ')
[ "$fixture_size" -lt 150000 ] \
    || fail "payload fixture is $fixture_size bytes; runtime pruning did not shrink it"
out=$(alone_no_cc build --release selfhost/fixture.gw \
    -o "$work/fixture-release" 2> "$work/release.err") \
    || { cat "$work/release.err" >&2; fail "lone gwc build --release failed through the embedded payload"; }
[ "$out" = "build ok: $work/fixture-release (payload)" ] \
    || fail "release build line was '$out', want payload form"
if grep -q "flags are ignored" "$work/release.err"; then
    fail "--release payload build still says its flags are ignored"
fi
got=$(run_bounded "$work/fixture-release") \
    || fail "embedded-payload --release fixture exited non-zero"
[ "$got" = "12503" ] \
    || fail "embedded-payload --release fixture printed '$got'"
release_size=$(wc -c < "$work/fixture-release" | tr -d ' ')
[ "$release_size" -lt "$fixture_size" ] \
    || fail "--release fixture ($release_size) is not smaller than the default build ($fixture_size)"
if command -v readelf > /dev/null 2>&1; then
    if readelf -S "$work/fixture-release" 2>/dev/null \
            | grep -q "Section Headers"; then
        fail "--release payload binary still has section headers; not stripped"
    fi
    if readelf -l "$work/fixture-release" 2>/dev/null \
            | grep -q INTERP; then
        fail "--release payload binary has PT_INTERP; not static"
    fi
fi
echo "quality ok: fixture $fixture_size bytes pruned,"
echo "  $release_size bytes stripped on --release, both 12503"

echo "== embedded: cache hit says (payload, cached)"
out=$(env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
    PATH="$work/shim:$PATH" GW_CACHE_DIR="$work/cache" \
    GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    timeout -k 5 "$timeout_s" nice -n 10 "$work/alone/gwc" \
    build selfhost/fixture.gw -o "$work/fixture-cached") \
    || fail "first cached embedded build failed"
out=$(env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
    PATH="$work/shim:$PATH" GW_CACHE_DIR="$work/cache" \
    GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    timeout -k 5 "$timeout_s" nice -n 10 "$work/alone/gwc" \
    build selfhost/fixture.gw -o "$work/fixture-cached") \
    || fail "second cached embedded build failed"
[ "$out" = "build ok: $work/fixture-cached (payload, cached)" ] \
    || fail "cached build line was '$out'"

echo "== embedded: globals/GC/sqrt/overflow match the cc output"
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
got=$(alone_no_cc run "$work/stress.gw") \
    || fail "lone gwc run stress.gw failed through the embedded payload"
[ "$got" = "$want" ] || fail "stress output was '$got'"
printf 'print(9223372036854775807 + 1)\n' > "$work/ovf.gw"
if alone_no_cc run "$work/ovf.gw" > "$work/ovf.out" 2>&1; then
    fail "overflow program succeeded through the embedded payload"
fi
grep -q "integer overflow" "$work/ovf.out" \
    || { cat "$work/ovf.out" >&2; fail "overflow did not trap"; }
echo "stress ok: GC globals, sqrt fallback, overflow trap"
out=$(alone_no_cc build --release "$work/stress.gw" \
    -o "$work/stress-release") \
    || fail "lone gwc build --release stress.gw failed"
got=$(run_bounded "$work/stress-release") \
    || fail "--release stress binary exited non-zero"
[ "$got" = "$want" ] \
    || fail "--release stress output was '$got'"
echo "stress release ok: pruned and stripped, same output"

echo "== embedded: --release with a system cc is cc -O3, static"
# The payload was built with a system cc above, so one is
# present: --release must compile against the payload
# musl at -O3 (still static, no PT_INTERP), say so, and
# cache under its own identity.
out=$(env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
    GW_CACHE_DIR="$work/cache" \
    GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    timeout -k 5 "$timeout_s" nice -n 10 "$work/alone/gwc" \
    build --release selfhost/fixture.gw \
    -o "$work/fixture-release-cc") \
    || fail "embedded --release build with a system cc failed"
[ "$out" = "build ok: $work/fixture-release-cc (payload, cc -O3)" ] \
    || fail "release cc build line was '$out'"
got=$(run_bounded "$work/fixture-release-cc") \
    || fail "--release cc fixture exited non-zero"
[ "$got" = "12503" ] || fail "--release cc fixture printed '$got'"
if command -v readelf > /dev/null 2>&1; then
    if readelf -l "$work/fixture-release-cc" 2>/dev/null \
            | grep -q INTERP; then
        fail "--release cc binary has PT_INTERP; not static"
    fi
fi
out=$(env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
    GW_CACHE_DIR="$work/cache" \
    GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    timeout -k 5 "$timeout_s" nice -n 10 "$work/alone/gwc" \
    build --release selfhost/fixture.gw \
    -o "$work/fixture-release-cc") \
    || fail "second embedded --release cc build failed"
[ "$out" = "build ok: $work/fixture-release-cc (payload, cc -O3, cached)" ] \
    || fail "release cc cached build line was '$out'"
echo "release cc ok: -O3 against the payload musl, static, cached"

echo "== embedded: --release cc build failure falls back to TinyCC"
mkdir -p "$work/badcc"
printf '#!/bin/sh\nif [ "$1" = "--version" ]; then echo badcc; exit 0; fi\necho "badcc: cannot build" >&2\nexit 3\n' \
    > "$work/badcc/cc"
chmod +x "$work/badcc/cc"
out=$(env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
    PATH="$work/badcc:$PATH" GW_NO_CACHE=1 \
    GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    timeout -k 5 "$timeout_s" nice -n 10 "$work/alone/gwc" \
    build --release selfhost/fixture.gw \
    -o "$work/fixture-release-fallback" \
    2> "$work/fallback.err") \
    || { cat "$work/fallback.err" >&2; fail "--release build with a failing cc did not fall back"; }
[ "$out" = "build ok: $work/fixture-release-fallback (payload)" ] \
    || fail "release fallback build line was '$out'"
grep -q "falling back to the payload TinyCC" \
    "$work/fallback.err" \
    || { cat "$work/fallback.err" >&2; fail "release fallback left no note"; }
got=$(run_bounded "$work/fixture-release-fallback") \
    || fail "--release fallback fixture exited non-zero"
[ "$got" = "12503" ] \
    || fail "--release fallback fixture printed '$got'"
echo "release fallback ok: failing cc noted, TinyCC build runs"

echo "== embedded: build -g, payload musl cc and TinyCC routes"
# A debug build through the payload, both ways: with a
# system cc it compiles -g -O0 against the payload musl
# (static, DWARF naming the imported .gw file and the
# std:math import); with no usable cc the TinyCC
# fallback gets tcc -g, which is stabs, not DWARF --
# the line/local records still name the .gw source and
# the source local, but TinyCC prefixes the generated-C
# directory onto #line paths in its SOL records, so a
# debugger breaks there by function name, not file:line.
mkdir -p "$work/debugproj"
cat > "$work/debugproj/lib.gw" <<'GW'
fn compute(base: int) -> int {
    let doubled = base * 2
    let shifted = doubled + 2
    return shifted
}
GW
cat > "$work/debugproj/main.gw" <<'GW'
import "lib.gw"
import "std:math"
fn main() {
    let result = compute(20)
    let average = math_mean([10.0, 20.0, 30.0])
    print(result)
    print(average)
}
GW
out=$(env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
    GW_NO_CACHE=1 GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    timeout -k 5 "$timeout_s" nice -n 10 "$work/alone/gwc" \
    build -g "$work/debugproj/main.gw" \
    -o "$work/debugproj/prog-musl") \
    || fail "embedded build -g with a system cc failed"
[ "$out" = "build ok: $work/debugproj/prog-musl (payload, cc -g)" ] \
    || fail "debug cc build line was '$out'"
got=$("$work/debugproj/prog-musl" | tr '\n' ' ')
[ "$got" = "42 20.0 " ] || fail "debug musl binary printed '$got'"
if command -v readelf > /dev/null 2>&1; then
    readelf -S "$work/debugproj/prog-musl" | grep -q ".debug_line" \
        || fail "debug musl binary has no .debug_line"
    if readelf -l "$work/debugproj/prog-musl" 2>/dev/null \
            | grep -q INTERP; then
        fail "debug musl binary has PT_INTERP; not static"
    fi
fi
if command -v addr2line > /dev/null 2>&1 \
    && command -v nm > /dev/null 2>&1; then
    for sym in compute math_mean; do
        sym_addr=$(nm "$work/debugproj/prog-musl" \
            | awk -v s="$sym" '$3 == s {print $1; exit}')
        [ -n "$sym_addr" ] || fail "debug musl binary has no $sym"
        addr2line -f -e "$work/debugproj/prog-musl" "$sym_addr" \
            > "$work/addr2line.out" 2>&1 \
            || fail "addr2line failed on debug musl $sym"
        case $sym in
        compute) want="lib.gw:" ;;
        *) want="std:math:" ;;
        esac
        grep -q "$want" "$work/addr2line.out" \
            || fail "addr2line does not map debug musl $sym to $want: $(cat "$work/addr2line.out")"
    done
fi
echo "debug musl ok: (payload, cc -g) static DWARF, lib.gw + std:math"
out=$(alone_no_cc build -g "$work/debugproj/main.gw" \
    -o "$work/debugproj/prog-tcc") \
    || fail "embedded build -g through TinyCC failed"
[ "$out" = "build ok: $work/debugproj/prog-tcc (payload)" ] \
    || fail "debug TinyCC build line was '$out'"
got=$("$work/debugproj/prog-tcc" | tr '\n' ' ')
[ "$got" = "42 20.0 " ] || fail "debug TinyCC binary printed '$got'"
if command -v readelf > /dev/null 2>&1; then
    readelf -S "$work/debugproj/prog-tcc" | grep -q ".stab" \
        || fail "debug TinyCC binary has no .stab (tcc -g stabs)"
fi
if command -v objdump > /dev/null 2>&1; then
    objdump --stabs "$work/debugproj/prog-tcc" 2>/dev/null \
        > "$work/stabs.out" || fail "objdump --stabs failed"
    grep -q "lib.gw" "$work/stabs.out" \
        || fail "TinyCC stabs do not name lib.gw"
    grep -q "doubled:" "$work/stabs.out" \
        || fail "TinyCC stabs do not name the doubled local"
fi
if command -v gdb > /dev/null 2>&1; then
    gdb -batch -ex "set pagination off" \
        -ex "break compute" -ex run -ex next -ex next \
        -ex "print shifted" -ex continue \
        "$work/debugproj/prog-tcc" > "$work/gdb.out" 2>&1 || true
    grep -q "lib.gw" "$work/gdb.out" \
        || fail "gdb TinyCC frame does not name lib.gw: $(cat "$work/gdb.out")"
    grep -q "= 42" "$work/gdb.out" \
        || fail "gdb TinyCC shifted is not 42: $(cat "$work/gdb.out")"
fi
echo "debug TinyCC ok: (payload) tcc -g stabs name lib.gw + doubled"

# Flip one byte of a file in place (offset from the start).
flip_byte() {
    byte=$(od -An -tu1 -j "$2" -N 1 "$1" | tr -d ' ')
    printf "\\$(printf '%03o' $((byte ^ 1)))" \
        | dd of="$1" bs=1 seek="$2" conv=notrunc 2>/dev/null
}

echo "== companion: plain gwc beside gwc-payload, corrupt fallbacks"
mkdir -p "$work/companion"
cp "$work/plain/gwc" "$work/companion/gwc"
chmod 755 "$work/companion/gwc"
mv "$work/gwc-payload" "$work/companion/gwc-payload"
got=$(env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
    PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
    GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    timeout -k 5 "$timeout_s" nice -n 10 \
    "$work/companion/gwc" run selfhost/fixture.gw) \
    || fail "companion gwc run fixture.gw failed"
[ "$got" = "12503" ] || fail "companion run printed '$got'"
# No usable PATH at all: the shims are the only programs
# on it, so companion discovery must not need an external
# readlink (or anything else) from PATH.
got=$(timeout -k 5 "$timeout_s" nice -n 10 \
    env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
    PATH="$work/shim" GW_NO_CACHE=1 \
    GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    "$work/companion/gwc" run selfhost/fixture.gw) \
    || fail "companion gwc run with a shim-only PATH failed"
[ "$got" = "12503" ] \
    || fail "companion shim-only-PATH run printed '$got'"
# Corrupt the embedded archive SHA-256 (last footer byte):
# the embedded payload must be refused with a note and the
# companion beside the executable used instead.
cp "$work/alone/gwc" "$work/companion/gwc"
chmod 755 "$work/companion/gwc"
size=$(wc -c < "$work/companion/gwc" | tr -d ' ')
flip_byte "$work/companion/gwc" $((size - 1))
got=$(env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
    PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
    GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    timeout -k 5 "$timeout_s" nice -n 10 \
    "$work/companion/gwc" run selfhost/fixture.gw \
    2> "$work/corrupt-sha.err") \
    || { cat "$work/corrupt-sha.err" >&2; fail "corrupt-SHA gwc did not fall back to the companion"; }
[ "$got" = "12503" ] || fail "corrupt-SHA fallback printed '$got'"
grep -q "embedded payload archive does not match its SHA-256" \
    "$work/corrupt-sha.err" \
    || { cat "$work/corrupt-sha.err" >&2; fail "corrupt-SHA note missing"; }
grep -q "falling back to a companion" "$work/corrupt-sha.err" \
    || { cat "$work/corrupt-sha.err" >&2; fail "corrupt-SHA fallback note missing"; }
# Tamper with the footer tar length (footer bytes 24..32;
# the gzip SHA-256 does not cover it): the archive no
# longer inflates to the claimed length, and with no
# companion the system cc is next, so the shim fails it.
mkdir -p "$work/tampered"
cp "$work/alone/gwc" "$work/tampered/gwc"
chmod 755 "$work/tampered/gwc"
size=$(wc -c < "$work/tampered/gwc" | tr -d ' ')
flip_byte "$work/tampered/gwc" $((size - 64 + 24))
# A fresh extraction cache, so the tampered length is
# actually exercised instead of reusing the warm cache
# (with a warm cache the verified archive SHA-256 alone
# identifies the extraction, and the length is not read).
if env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
        PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
        GW_GWC_PAYLOAD_CACHE="$work/payload-cache-tampered" \
        timeout -k 5 "$timeout_s" nice -n 10 \
        "$work/tampered/gwc" run selfhost/fixture.gw \
        > "$work/tampered.out" 2>&1; then
    fail "tampered-tar-length gwc succeeded with cc shims failing"
fi
grep -q "embedded payload archive does not inflate" \
    "$work/tampered.out" \
    || { cat "$work/tampered.out" >&2; fail "tampered inflate note missing"; }
echo "companion ok: beside-executable payload works, a"
echo "  corrupt embedded archive falls back to it, and a"
echo "  tampered one falls back to the system cc"

echo "== embedded: tampered cache verifies, re-extracts, runs"
# The cache entry is not trusted as found: flip one byte
# in the cached compiler, then in a cached header. Each
# next run must refuse that entry, note it, re-extract
# from the embedded archive, and print 12503 with the
# cache verifying against MANIFEST.sha256 again.
for victim in bin/tcc include/gw-tcc-compat.h; do
    flip_byte "$cache_dir/$victim" 100
    if (cd "$cache_dir" && sha256sum -c MANIFEST.sha256 \
            > /dev/null 2>&1); then
        fail "tampered cache $victim still verifies; test is broken"
    fi
    got=$(alone_no_cc run selfhost/fixture.gw \
        2> "$work/tampered-cache.err") \
        || { cat "$work/tampered-cache.err" >&2; fail "tampered-cache ($victim) run failed"; }
    [ "$got" = "12503" ] \
        || fail "tampered-cache ($victim) run printed '$got'"
    grep -q "does not verify against its MANIFEST.sha256; re-extracting" \
        "$work/tampered-cache.err" \
        || { cat "$work/tampered-cache.err" >&2; fail "tampered-cache ($victim) re-extract note missing"; }
    (cd "$cache_dir" && run_bounded sha256sum -c \
            MANIFEST.sha256 > /dev/null) \
        || fail "re-extracted cache does not verify after $victim tamper"
done
ls -d "$work"/payload-cache/.stale-* > /dev/null 2>&1 \
    || fail "tampered cache entry was not moved aside as .stale-*"
echo "verified-cache ok: tampered tcc and header caught,"
echo "  re-extracted from the embedded archive, 12503 kept"

echo "== payload: GW_GWC_PAYLOAD override, good and bad"
got=$(env -u CC -u GW_MUSL_CC \
    PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
    GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
    GW_GWC_PAYLOAD="$work/companion/gwc-payload" \
    timeout -k 5 "$timeout_s" nice -n 10 \
    "$work/plain/gwc" run selfhost/fixture.gw) \
    || fail "GW_GWC_PAYLOAD run failed"
[ "$got" = "12503" ] || fail "GW_GWC_PAYLOAD run printed '$got'"
if env -u CC -u GW_MUSL_CC \
        PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
        GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
        GW_GWC_PAYLOAD="$work/companion" \
        timeout -k 5 "$timeout_s" nice -n 10 \
        "$work/plain/gwc" run selfhost/fixture.gw \
        > "$work/bad.out" 2>&1; then
    fail "unusable GW_GWC_PAYLOAD was accepted"
fi
grep -q "GW_GWC_PAYLOAD" "$work/bad.out" \
    || { cat "$work/bad.out" >&2; fail "bad payload error does not name GW_GWC_PAYLOAD"; }
echo "override ok: named payload used, unusable one refused"

echo "== companion: manifest mismatch refused, embed and named"
flip_byte "$work/companion/gwc-payload/bin/tcc" 100
if run_bounded sh selfhost/payload-embed.sh "$work/plain/gwc" \
        "$work/companion/gwc-payload" "$work/tampered-embed-gwc" \
        > "$work/tampered-embed.out" 2>&1; then
    fail "payload-embed accepted a payload that fails its MANIFEST.sha256"
fi
grep -q "does not verify against its MANIFEST.sha256" \
    "$work/tampered-embed.out" \
    || { cat "$work/tampered-embed.out" >&2; fail "tampered embed refusal does not name MANIFEST.sha256"; }
[ ! -e "$work/tampered-embed-gwc" ] \
    || fail "refused embed left an output file behind"
if env -u CC -u GW_MUSL_CC \
        PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
        GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
        GW_GWC_PAYLOAD="$work/companion/gwc-payload" \
        timeout -k 5 "$timeout_s" nice -n 10 \
        "$work/plain/gwc" run selfhost/fixture.gw \
        > "$work/tampered-named.out" 2>&1; then
    fail "tampered named payload was executed"
fi
grep -q "GW_GWC_PAYLOAD" "$work/tampered-named.out" \
    || { cat "$work/tampered-named.out" >&2; fail "tampered named payload error does not name GW_GWC_PAYLOAD"; }
# Restore the companion payload byte for byte; the
# re-embed determinism proof below needs it intact.
flip_byte "$work/companion/gwc-payload/bin/tcc" 100
(cd "$work/companion/gwc-payload" && run_bounded \
        sha256sum -c MANIFEST.sha256 > /dev/null) \
    || fail "companion payload did not restore to a verifying state"
echo "manifest-refusal ok: embed and named payload both"
echo "  refuse a payload that fails MANIFEST.sha256"

echo "== payload: GW_NO_PAYLOAD and explicit CC win over embedded"
if env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
        PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
        GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
        GW_NO_PAYLOAD=1 \
        timeout -k 5 "$timeout_s" nice -n 10 \
        "$work/alone/gwc" run selfhost/fixture.gw \
        > "$work/nopayload.out" 2>&1; then
    fail "GW_NO_PAYLOAD run succeeded with cc shims failing"
fi
grep -q "GW_NO_PAYLOAD is set" "$work/nopayload.out" \
    || { cat "$work/nopayload.out" >&2; fail "GW_NO_PAYLOAD message missing"; }
grep -q "system cc is required" "$work/nopayload.out" \
    || { cat "$work/nopayload.out" >&2; fail "fallback message missing"; }
if env -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
        PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
        GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
        CC="$work/shim/cc" \
        timeout -k 5 "$timeout_s" nice -n 10 \
        "$work/alone/gwc" run selfhost/fixture.gw \
        > "$work/explicit-cc.out" 2>&1; then
    fail "explicit-CC run succeeded through the embedded payload"
fi
grep -q "an explicit cc wins over the embedded" \
    "$work/explicit-cc.out" \
    || { cat "$work/explicit-cc.out" >&2; fail "explicit-cc note missing"; }
echo "opt-out ok: GW_NO_PAYLOAD and explicit CC both take"
echo "  the cc pathway and say so"

echo "== payload: extern library falls back to cc with a note"
cat > "$work/extern.gw" <<'EOF'
extern "sqlite3" fn sqlite3_libversion() -> str
print(sqlite3_libversion())
EOF
if alone_no_cc build "$work/extern.gw" -o "$work/extern-bin" \
        > "$work/extern.out" 2>&1; then
    fail "extern-library build succeeded through cc shims"
fi
grep -q "falling back to the system cc" "$work/extern.out" \
    || { cat "$work/extern.out" >&2; fail "extern fallback note missing"; }
grep -q "sqlite3" "$work/extern.out" \
    || { cat "$work/extern.out" >&2; fail "extern fallback does not name the library"; }
grep -q "cannot provide" "$work/extern.out" \
    || { cat "$work/extern.out" >&2; fail "extern fallback does not say the payload cannot provide it"; }
if grep -q "no usable embedded payload" "$work/extern.out"; then
    cat "$work/extern.out" >&2
    fail "extern fallback wrongly claims there is no usable embedded payload"
fi
echo "extern ok: payload declines -lsqlite3, cc fallback noted"

echo "== payload: re-embed is deterministic, --strip is plain"
mkdir -p "$work/reembedded" "$work/stripped"
run_bounded sh selfhost/payload-embed.sh "$work/alone/gwc" \
    "$work/companion/gwc-payload" "$work/reembedded/gwc" \
    > "$work/reembed.log" 2>&1 \
    || { cat "$work/reembed.log" >&2; fail "re-embed failed"; }
cmp -s "$work/alone/gwc" "$work/reembedded/gwc" \
    || fail "re-embedding the same payload changed the gwc bytes"
run_bounded sh selfhost/payload-embed.sh --strip \
    "$work/alone/gwc" "$work/stripped/gwc" \
    > "$work/strip.log" 2>&1 \
    || { cat "$work/strip.log" >&2; fail "--strip failed"; }
cmp -s "$work/plain/gwc" "$work/stripped/gwc" \
    || fail "--strip did not reproduce the plain gwc"
if env -u CC -u GW_MUSL_CC -u GW_GWC_PAYLOAD \
        PATH="$work/shim:$PATH" GW_NO_CACHE=1 \
        GW_GWC_PAYLOAD_CACHE="$work/payload-cache" \
        timeout -k 5 "$timeout_s" nice -n 10 \
        "$work/stripped/gwc" run selfhost/fixture.gw \
        > "$work/stripped.out" 2>&1; then
    fail "stripped gwc succeeded with cc shims failing"
fi
grep -q "no usable embedded payload" "$work/stripped.out" \
    || { cat "$work/stripped.out" >&2; fail "stripped fallback message missing"; }
echo "re-embed ok: byte-identical; --strip ok: plain again"

echo "check-payload ok: one embedded gwc file alone builds"
echo "  and runs with no system cc; companion, named, and"
echo "  cc fallbacks verified; static musl results verified"
