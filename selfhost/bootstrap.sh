#!/bin/sh
# Self-hosting bootstrap: proves the chain that can run today, and
# reports the stage that cannot yet, as it is.
#
# Stage 1 (claimed passing, hard-fails on any difference):
#   emit.gw compiles selfhost/bootstrap-src.gw (a subset program:
#   functions + loops + str) to C, cc builds it, and the binary's
#   output must match `gw run` on the same file exactly.
#
# Stage 2 (claimed passing, hard-fails on any difference): the
#   fixed point for the emitter. emit.gw (through the Rust ./gw)
#   emits itself to stage1.c and cc builds compiler A; A emits
#   the same source to stage2.c and cc builds compiler B; B
#   emits it again to stage3.c. Stage2.c and stage3.c must be
#   byte-identical. Stage1.c is reported against stage2.c but
#   not required to match: the one known difference is the
#   "\0" string literal in lexlib.gw, which the emitted C
#   runtime (NUL-terminated strings) reads back as "" when A
#   parses it, while the Rust runtime keeps the NUL byte. A and
#   B therefore agree with each other, which is the fixed point.
#   The emitted compiler is slow (quadratic string building,
#   roughly a minute per self-emit) and needs the conservative
#   GC in the emitted runtime to stay near 100 MB; the bounds
#   below are sized for that.
#
# Stage 3 (reported only, not a script failure): emit.gw is
#   tried on checker.gw, driver.gw, parser.gw, and lexer.gw
#   exactly as they are, and each exact rejection is recorded.
#   Files with imports are also tried again on a copy without
#   the import lines (in a temporary folder, the original files
#   untouched) so the next rejection after imports is recorded
#   too; that diagnostic result does not count as a pass. A
#   file is only called passing after its emitted binary also
#   matches `gw run` on a safe fixture argument exactly.
#
# The Rust compiler (./gw) stays the stage-1 bootstrap: it is
# what runs emit.gw to produce compiler A. What stage 2 proves
# is that A and B, neither of which contains any Rust, compile
# the emitter source to identical C.
#
# Every command this script runs is bounded so it cannot disturb
# other services: a wall-clock timeout, CPU and virtual-memory
# ulimits, and nice. The bounds can be changed through
# GW_BOOTSTRAP_TIMEOUT_S (seconds, default 120),
# GW_BOOTSTRAP_CPU_S (CPU seconds, default 115), and
# GW_BOOTSTRAP_MEM_KB (KiB of virtual memory, default 4194304).
set -eu
cd "$(dirname "$0")/.."

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-bootstrap.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

fail() {
    echo "bootstrap FAIL: $*" >&2
    exit 1
}

timeout_s=${GW_BOOTSTRAP_TIMEOUT_S:-120}
cpu_s=${GW_BOOTSTRAP_CPU_S:-115}
mem_kb=${GW_BOOTSTRAP_MEM_KB:-4194304}
for v in "$timeout_s" "$cpu_s" "$mem_kb"; do
    case $v in
        ''|*[!0-9]*) fail "GW_BOOTSTRAP_* bounds must be positive integers, got '$v'" ;;
    esac
    [ "$v" -gt 0 ] || fail "GW_BOOTSTRAP_* bounds must be positive integers, got '$v'"
done

# Run one command with wall-clock/CPU/memory bounds.
# timeout -k kills its direct child after a 5 second grace
# period; nothing here deliberately detaches orphan children,
# and the temporary folder is cleaned up by the trap above.
run_bounded() {
    (
        ulimit -v "$mem_kb" 2> /dev/null || true
        ulimit -t "$cpu_s" 2> /dev/null || true
        exec timeout -k 5 "$timeout_s" nice -n 10 "$@"
    )
}

[ -x ./gw ] || fail "./gw missing/not executable in $(pwd)"
command -v cc > /dev/null 2>&1 || fail "cc not found on PATH"
command -v timeout > /dev/null 2>&1 || fail "timeout not found on PATH"

echo "== stage 1: emit.gw -> C -> cc -> run (claimed passing)"
run_bounded ./gw run selfhost/emit.gw -- selfhost/bootstrap-src.gw \
    > "$work/bootstrap.c" 2> "$work/emit.err" \
    || { cat "$work/bootstrap.c" "$work/emit.err" >&2; \
         fail "emit.gw rejects selfhost/bootstrap-src.gw"; }
grep -q 'int main' "$work/bootstrap.c" \
    || fail "emitted bootstrap-src.gw does not contain main"
run_bounded cc -o "$work/bootstrap-bin" "$work/bootstrap.c" -lm \
    || fail "cc failed to build the C emitted from bootstrap-src.gw"
run_bounded "$work/bootstrap-bin" > "$work/out.txt" \
    || fail "binary emitted from bootstrap-src.gw exited non-zero"
run_bounded ./gw run selfhost/bootstrap-src.gw > "$work/want.txt" \
    || fail "gw run selfhost/bootstrap-src.gw exited non-zero"
if ! cmp -s "$work/want.txt" "$work/out.txt"; then
    diff -u "$work/want.txt" "$work/out.txt" >&2 || true
    fail "emitted binary output differs from gw run bootstrap-src.gw"
fi
echo "emitted binary output (identical to gw run):"
sed 's/^/  /' "$work/out.txt"
echo "stage 1 ok: emit.gw + cc produces a binary whose output matches gw run"

# Try emitting one file not yet claimed to work:
#   probe label file [safe-argument...]
# Whatever happens is reported as-is and does not fail the
# script: the subset rejection is printed exactly. If emit + cc
# passes, the binary is tested against
# `gw run file -- safe-argument...` and only called PASS when
# output and exit code match exactly.
# Returns 0 only for that PASS, 1 for every NOT YET.
probe() {
    label=$1
    file=$2
    shift 2
    echo "-- try emitting $label"
    if run_bounded ./gw run selfhost/emit.gw -- "$file" \
            > "$work/probe.c" 2> "$work/probe.err"; then
        if ! run_bounded cc -o "$work/probe-bin" "$work/probe.c" -lm \
                2> "$work/probe-cc.err"; then
            echo "   NOT YET: emit passes but cc rejects its C:"
            sed 's/^/   /' "$work/probe-cc.err"
            return 1
        fi
        set +e
        run_bounded "$work/probe-bin" "$@" \
            > "$work/probe-out.txt" 2>&1
        probe_rc=$?
        run_bounded ./gw run "$file" -- "$@" \
            > "$work/probe-want.txt" 2>&1
        want_rc=$?
        set -e
        if [ "$probe_rc" -eq "$want_rc" ] \
                && cmp -s "$work/probe-want.txt" "$work/probe-out.txt"; then
            echo "   PASS: emit + cc runs and output with example arguments ($*) matches gw run (exit $probe_rc)"
            return 0
        fi
        echo "   NOT YET: emit + cc runs but output/exit with example arguments ($*) differs from gw run (binary exit $probe_rc, gw run exit $want_rc):"
        diff -u "$work/probe-want.txt" "$work/probe-out.txt" \
            | sed 's/^/   /' || true
        return 1
    fi
    echo "   NOT YET: emit.gw rejects, the exact rejection:"
    sed 's/^/   /' "$work/probe.c"
    if [ -s "$work/probe.err" ]; then
        sed 's/^/   /' "$work/probe.err"
    fi
    return 1
}

# Safe example arguments per component: all of them read the
# fixture/bootstrap-src already in the repo, write no files, and
# run no other command except the driver's check, which is its
# job (a gw subprocess + checker.gw).
echo "== stage 2: fixed point (emit.gw compiles itself, twice)"
run_bounded ./gw run selfhost/emit.gw -- selfhost/emit.gw \
    > "$work/stage1.c" 2> "$work/stage1.err" \
    || { cat "$work/stage1.c" "$work/stage1.err" >&2; \
         fail "emit.gw rejects its own source"; }
run_bounded cc -O1 -o "$work/emit-a" "$work/stage1.c" \
    || fail "cc failed to build stage1.c (compiler A)"
echo "compiler A built; A emits the emitter source"
run_bounded "$work/emit-a" selfhost/emit.gw \
    > "$work/stage2.c" 2> "$work/stage2.err" \
    || { cat "$work/stage2.err" >&2; \
         fail "compiler A failed to emit the emitter source"; }
run_bounded cc -O1 -o "$work/emit-b" "$work/stage2.c" \
    || fail "cc failed to build stage2.c (compiler B)"
echo "compiler B built; B emits the emitter source"
run_bounded "$work/emit-b" selfhost/emit.gw \
    > "$work/stage3.c" 2> "$work/stage3.err" \
    || { cat "$work/stage3.err" >&2; \
         fail "compiler B failed to emit the emitter source"; }
if ! cmp -s "$work/stage2.c" "$work/stage3.c"; then
    diff "$work/stage2.c" "$work/stage3.c" | head -n 20 >&2 || true
    fail "stage2.c and stage3.c differ: no fixed point"
fi
echo "stage2.c == stage3.c byte for byte ($(wc -c < "$work/stage2.c") bytes)"
if cmp -s "$work/stage1.c" "$work/stage2.c"; then
    echo "stage1.c == stage2.c as well"
else
    echo "stage1.c differs from stage2.c in $(diff "$work/stage1.c" "$work/stage2.c" | grep -c '^[<>]') line(s) (known: the lexlib.gw \"\\0\" literal, see header)"
    diff "$work/stage1.c" "$work/stage2.c" | head -n 6 || true
fi
echo "stage 2 ok: fixed point reached for the emitter"

echo "== stage 3: emit checker/driver/parser/lexer as-is (reported only)"
stage3_pass=0
stage3_total=0
probe_diagnostic() {
    file=$1
    shift
    grep -v '^import ' "$file" > "$work/without-import.gw" || true
    probe "$file (copy without import lines, diagnostic)" \
        "$work/without-import.gw" "$@" || true
}

stage3_total=$((stage3_total + 1))
if probe "selfhost/checker.gw (as-is)" \
        selfhost/checker.gw selfhost/fixture.gw; then
    stage3_pass=$((stage3_pass + 1))
fi
probe_diagnostic selfhost/checker.gw selfhost/fixture.gw

stage3_total=$((stage3_total + 1))
if probe "selfhost/driver.gw (as-is)" \
        selfhost/driver.gw check selfhost/fixture.gw; then
    stage3_pass=$((stage3_pass + 1))
fi
# driver.gw has no import lines, so there is no without-import
# diagnostic for it; the as-is rejection above is its real
# first blocker.

stage3_total=$((stage3_total + 1))
if probe "selfhost/parser.gw (as-is)" \
        selfhost/parser.gw selfhost/fixture.gw; then
    stage3_pass=$((stage3_pass + 1))
fi
probe_diagnostic selfhost/parser.gw selfhost/fixture.gw

stage3_total=$((stage3_total + 1))
if probe "selfhost/lexer.gw (as-is)" \
        selfhost/lexer.gw selfhost/fixture.gw; then
    stage3_pass=$((stage3_pass + 1))
fi
probe_diagnostic selfhost/lexer.gw selfhost/fixture.gw

echo "== bootstrap summary"
echo "stage 1 PASS: the bootstrap-src.gw subset program via emit.gw + cc matches gw run output"
echo "stage 2 PASS: fixed point reached for the emitter (stage2.c == stage3.c); the Rust ./gw remains the stage-1 bootstrap that produces compiler A"
echo "stage 3: $stage3_pass/$stage3_total other as-is files pass emit + cc + fixture test against gw run (exact rejections above)"
