#!/bin/sh
# Unified self-hosted compiler proof (gwc.gw).
#
# Stage 0 is the only Rust step: ./gw runs emit.gw on gwc.gw and
# cc builds compiler A. Everything after that runs A/B/C only --
# no ./gw invocation -- in a scratch directory:
#   1. A checks gwc.gw itself (checker subset, in-process).
#   2. A builds gwc.gw (check + emit + cc in one process,
#      --compiler-entry) -> B. A and C are cc-built with
#      -DGW_COMPILER_ENTRY, so none of A/B/C is sandboxed
#      by an inherited GW_SANDBOX_ALLOW marker, like gw.
#   3. B emits gwc.gw to stage2.c; cc builds C; C emits gwc.gw
#      to stage3.c; stage2.c == stage3.c byte for byte (the
#      fixed point for the unified compiler).
#   4. B runs the command surface on real programs: check
#      accept/reject, lex/ast against the fixtures, build + run
#      a corpus sample against ./gw run output (./gw is only the
#      expected-output oracle here, never B's subprocess),
#      program args/stderr/exit forwarding, emit refusal, and
#      build refusal leaving a previous output untouched.
#
# Every command is bounded (timeout + ulimit + nice), like
# bootstrap.sh; bounds via GW_GWC_TIMEOUT_S / GW_GWC_CPU_S /
# GW_GWC_MEM_KB. Self-emit takes roughly 40 s per stage on the
# lab VPS (about 155 s before the gw176-v string-builder and
# map-index work), so the default bound is generous.
set -eu
cd "$(dirname "$0")/.."

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-gwc.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

fail() {
    echo "check-gwc FAIL: $*" >&2
    exit 1
}

timeout_s=${GW_GWC_TIMEOUT_S:-1800}
cpu_s=${GW_GWC_CPU_S:-1790}
mem_kb=${GW_GWC_MEM_KB:-8388608}
for v in "$timeout_s" "$cpu_s" "$mem_kb"; do
    case $v in
        ''|*[!0-9]*) fail "GW_GWC_* bounds must be positive integers, got '$v'" ;;
    esac
    [ "$v" -gt 0 ] || fail "GW_GWC_* bounds must be positive integers, got '$v'"
done

run_bounded() {
    (
        ulimit -v "$mem_kb" 2> /dev/null || true
        ulimit -t "$cpu_s" 2> /dev/null || true
        exec timeout -k 5 "$timeout_s" nice -n 10 "$@"
    )
}

[ -x ./gw ] || fail "./gw missing/not executable in $(pwd)"
command -v cc > /dev/null 2>&1 || fail "cc not found on PATH"

echo "== stage 0: Rust bootstrap emits gwc.gw, cc builds compiler A"
run_bounded ./gw run selfhost/emit.gw -- selfhost/gwc.gw \
    > "$work/stage1.c" 2> "$work/stage1.err" \
    || { cat "$work/stage1.err" >&2; fail "emit.gw rejects gwc.gw"; }
run_bounded cc -O1 -DGW_COMPILER_ENTRY=1 \
    -o "$work/gwc-a" "$work/stage1.c" -lm \
    || fail "cc failed to build stage1.c (compiler A)"
echo "compiler A built ($(wc -c < "$work/stage1.c") bytes of C)"

echo "== stage 1: A checks and builds gwc.gw itself (no Rust)"
run_bounded "$work/gwc-a" check selfhost/gwc.gw \
    > "$work/check-self.out" 2>&1 \
    || { cat "$work/check-self.out" >&2; fail "A rejects gwc.gw"; }
[ ! -s "$work/check-self.out" ] || fail "A check gwc.gw was not silent on success"
run_bounded "$work/gwc-a" build --compiler-entry \
    selfhost/gwc.gw "$work/gwc-b" \
    || fail "A build gwc.gw failed"
[ -x "$work/gwc-b" ] || fail "compiler B missing after A build"
echo "compiler B built by A (check + emit + cc, one process)"
for marker in "" "fs" "bogus"; do
    GW_SANDBOX_ALLOW="$marker" \
        run_bounded "$work/gwc-b" --version > /dev/null \
        || fail "B --version failed under inherited GW_SANDBOX_ALLOW='$marker'"
done
echo "compiler-entry ok: inherited sandbox marker does not sandbox B"

echo "== stage 2: fixed point (B emits gwc.gw, C emits it again)"
run_bounded "$work/gwc-b" emit selfhost/gwc.gw \
    > "$work/stage2.c" 2> "$work/stage2.err" \
    || { cat "$work/stage2.err" >&2; fail "B failed to emit gwc.gw"; }
run_bounded cc -O1 -DGW_COMPILER_ENTRY=1 \
    -o "$work/gwc-c" "$work/stage2.c" -lm \
    || fail "cc failed to build stage2.c (compiler C)"
run_bounded "$work/gwc-c" emit selfhost/gwc.gw \
    > "$work/stage3.c" 2> "$work/stage3.err" \
    || { cat "$work/stage3.err" >&2; fail "C failed to emit gwc.gw"; }
cmp -s "$work/stage2.c" "$work/stage3.c" \
    || fail "stage2.c and stage3.c differ: no fixed point"
echo "stage2.c == stage3.c byte for byte ($(wc -c < "$work/stage2.c") bytes)"
if cmp -s "$work/stage1.c" "$work/stage2.c"; then
    echo "stage1.c == stage2.c as well"
else
    echo "stage1.c differs from stage2.c in $(diff "$work/stage1.c" "$work/stage2.c" | grep -c '^[<>]') line(s)"
fi

echo "== stage 3: B command surface (no Rust in B's path)"
B="$work/gwc-b"
run_bounded "$B" check selfhost/fixture.gw > "$work/o.txt" 2>&1 \
    || fail "B check fixture failed"
[ ! -s "$work/o.txt" ] || fail "B check fixture was not silent on success"
printf 'fn main() { let x: int = "s" }\n' > "$work/bad.gw"
if run_bounded "$B" check "$work/bad.gw" > "$work/o.txt" 2>&1; then
    fail "B check accepted a type error"
fi
grep -Eq 'bad\.gw:1:26 E211 ' "$work/o.txt" \
    || fail "B check rejection is not a file:line:column diagnostic"
run_bounded "$B" lex selfhost/fixture.gw > "$work/o.txt" 2>&1 \
    || fail "B lex fixture failed"
cmp -s "$work/o.txt" selfhost/fixture-tokens.txt \
    || fail "B lex fixture differs from fixture-tokens.txt"
run_bounded "$B" ast selfhost/fixture.gw > "$work/o.txt" 2>&1 \
    || fail "B ast fixture failed"
cmp -s "$work/o.txt" selfhost/fixture-ast.txt \
    || fail "B ast fixture differs from fixture-ast.txt"

# Corpus sample: B builds and runs each program; ./gw run only
# supplies the expected output. 36-split-empty pins the emitted
# split("") == [""] parity the checker itself relies on.
for f in selfhost/bootstrap-src.gw \
        selfhost/emit-cases/01-fib-recursion.gw \
        selfhost/emit-cases/13-record.gw \
        selfhost/emit-cases/19-closure-capture.gw \
        selfhost/emit-cases/22-generics.gw \
        selfhost/emit-cases/28-inheritance.gw \
        selfhost/emit-cases/31-combined-interactions.gw \
        selfhost/emit-cases/35-run-cmd.gw \
        selfhost/emit-cases/36-split-empty.gw \
        ; do
    run_bounded ./gw run "$f" > "$work/want.txt" 2> "$work/want.err" \
        || { cat "$work/want.err" >&2; fail "gw run rejects $f"; }
    run_bounded "$B" run "$f" > "$work/got.txt" 2> "$work/got.err" \
        || { cat "$work/got.txt" "$work/got.err" >&2; fail "B run rejects $f"; }
    cmp -s "$work/want.txt" "$work/got.txt" \
        || fail "B run output differs from gw run for $f"
    echo "ok run $f"
done

# The import corpus case has an import cycle: Rust, the
# emitter, and the checker all load each file once and accept
# it, so it runs through the checked path like the rest.
run_bounded ./gw run selfhost/emit-cases/import/main.gw \
    > "$work/want.txt" 2> "$work/want.err" \
    || fail "gw run rejects import/main.gw"
run_bounded "$B" run selfhost/emit-cases/import/main.gw \
    > "$work/got.txt" 2> "$work/got.err" \
    || { cat "$work/got.txt" "$work/got.err" >&2; fail "B run rejects import/main.gw"; }
cmp -s "$work/want.txt" "$work/got.txt" \
    || fail "B run output differs for import/main.gw"
echo "ok run selfhost/emit-cases/import/main.gw"

# Program arguments, stderr, and exit code forwarding.
set +e
run_bounded "$B" run selfhost/driver-example.gw -- World \
    > "$work/o.txt" 2> "$work/e.txt"
rc=$?
set -e
[ "$rc" -eq 0 ] || fail "B run driver-example World exit $rc"
grep -qx 'hello, World!' "$work/o.txt" \
    || fail "B run driver-example output wrong"
set +e
run_bounded "$B" run selfhost/driver-example.gw -- fail \
    > "$work/o.txt" 2> "$work/e.txt"
rc=$?
set -e
[ "$rc" -eq 3 ] || fail "B run driver-example fail exit $rc, want 3"
grep -qx 'driver-example: failing on request' "$work/e.txt" \
    || fail "B run driver-example stderr not forwarded"

# Emit refusal: a reject/ case must be refused clearly, and a
# failed build must leave a previous output untouched.
reject=$(ls selfhost/emit-cases/reject/*.gw | head -1)
printf 'previous\n' > "$work/keep-bin"
if run_bounded "$B" build --no-check "$reject" "$work/keep-bin" \
        > "$work/o.txt" 2> "$work/e.txt"; then
    fail "B build accepted out-of-subset $reject"
fi
grep -q 'error: emit subset:' "$work/o.txt" "$work/e.txt" \
    || fail "B build refusal for $reject is unclear"
grep -qx previous "$work/keep-bin" \
    || fail "failed B build touched the previous output"
[ ! -e "$work/keep-bin.gw-build.c" ] && [ ! -e "$work/keep-bin.gw-build-bin" ] \
    || fail "failed B build left temporaries behind"

echo "check-gwc ok: unified gwc fixed point reached; B checks/builds/runs without Rust"
