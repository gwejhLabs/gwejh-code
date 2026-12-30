#!/bin/sh
# Self-hosting bootstrap: proves the chain that can run today, and
# reports the stage that cannot yet, as it is.
#
# Stage 1 (claimed passing, hard-fails on any difference):
#   emit.gw compiles selfhost/bootstrap-src.gw (a subset program:
#   functions + loops + str) to C, cc builds it, and the binary's
#   output must match `gw run` on the same file exactly.
#
# Stage 2 (not yet possible, reported only, not a script failure):
#   emit.gw compiles checker.gw and emit.gw themselves. Both are
#   tried as-is and the exact subset rejection is printed; then
#   tried again on a copy without the import lines (in a temporary
#   folder, the original files untouched) so the next rejection
#   after imports is recorded too. Until this stage passes, the
#   Rust compiler (./gw) stays the bootstrap: the .gw lexer, parser,
#   checker, and emitter run on top of it, but no compiler binary
#   born from emit.gw itself exists yet.
set -eu
cd "$(dirname "$0")/.."

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-bootstrap.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

fail() {
    echo "bootstrap FAIL: $*" >&2
    exit 1
}

[ -x ./gw ] || fail "./gw missing/not executable in $(pwd)"
command -v cc > /dev/null 2>&1 || fail "cc not found on PATH"

echo "== stage 1: emit.gw -> C -> cc -> run (claimed passing)"
./gw run selfhost/emit.gw -- selfhost/bootstrap-src.gw \
    > "$work/bootstrap.c" 2> "$work/emit.err" \
    || { cat "$work/bootstrap.c" "$work/emit.err" >&2; \
         fail "emit.gw rejects selfhost/bootstrap-src.gw"; }
grep -q 'int main' "$work/bootstrap.c" \
    || fail "emitted bootstrap-src.gw does not contain main"
cc -o "$work/bootstrap-bin" "$work/bootstrap.c" \
    || fail "cc failed to build the C emitted from bootstrap-src.gw"
"$work/bootstrap-bin" > "$work/out.txt" \
    || fail "binary emitted from bootstrap-src.gw exited non-zero"
./gw run selfhost/bootstrap-src.gw > "$work/want.txt" \
    || fail "gw run selfhost/bootstrap-src.gw exited non-zero"
if ! cmp -s "$work/want.txt" "$work/out.txt"; then
    diff -u "$work/want.txt" "$work/out.txt" >&2 || true
    fail "emitted binary output differs from gw run bootstrap-src.gw"
fi
echo "emitted binary output (identical to gw run):"
sed 's/^/  /' "$work/out.txt"
echo "stage 1 ok: emit.gw + cc produces a binary whose output matches gw run"

# Try emitting one file not yet claimed to work. Whatever happens is
# reported as-is and does not fail the script: the subset rejection
# is printed exactly, and if emit+cc ever passes one day, the binary
# is still compared against gw run (no arguments) before it is
# called passing.
probe() {
    label=$1
    file=$2
    echo "-- try emitting $label"
    if ./gw run selfhost/emit.gw -- "$file" \
            > "$work/probe.c" 2> "$work/probe.err"; then
        if ! cc -o "$work/probe-bin" "$work/probe.c" \
                2> "$work/probe-cc.err"; then
            echo "   NOT YET: emit passes but cc rejects its C:"
            sed 's/^/   /' "$work/probe-cc.err"
            return
        fi
        set +e
        "$work/probe-bin" > "$work/probe-out.txt" 2>&1
        probe_rc=$?
        ./gw run "$file" > "$work/probe-want.txt" 2>&1
        want_rc=$?
        set -e
        if [ "$probe_rc" -eq "$want_rc" ] \
                && cmp -s "$work/probe-want.txt" "$work/probe-out.txt"; then
            echo "   PASS: emit + cc runs and no-argument output matches gw run (exit $probe_rc)"
        else
            echo "   NOT YET: emit + cc runs but no-argument output/exit differs from gw run (binary exit $probe_rc, gw run exit $want_rc):"
            diff -u "$work/probe-want.txt" "$work/probe-out.txt" \
                | sed 's/^/   /' || true
        fi
    else
        echo "   NOT YET: emit.gw rejects, the exact rejection:"
        sed 's/^/   /' "$work/probe.c"
        if [ -s "$work/probe.err" ]; then
            sed 's/^/   /' "$work/probe.err"
        fi
    fi
}

echo "== stage 2: emit checker.gw/emit.gw themselves (not yet claimed)"
for f in selfhost/checker.gw selfhost/emit.gw; do
    probe "$f (as-is)" "$f"
    # Diagnostic: imports are the first rejection; a copy without
    # the import lines shows the next blocker, so it is clear
    # imports are not the only thing missing.
    grep -v '^import ' "$f" > "$work/without-import.gw" || true
    probe "$f (copy without import lines, diagnostic)" \
        "$work/without-import.gw"
done

echo "== bootstrap summary"
echo "stage 1 PASS: the bootstrap-src.gw subset program via emit.gw + cc matches gw run output"
echo "stage 2 NOT YET: emit.gw cannot yet compile checker.gw/emit.gw themselves (exact rejections above); the Rust ./gw stays the bootstrap"
