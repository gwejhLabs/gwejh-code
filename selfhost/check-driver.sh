#!/bin/sh
# Tests for selfhost/driver.gw, above all the `run` command that
# chains emit.gw -> cc -> execute through run_cmd (no shell,
# stdout/stderr/exit code captured and forwarded). Run from the
# repository root, or as `sh path/to/selfhost/check-driver.sh`;
# ./gw and cc must exist. Scratch files live in a mktemp directory
# that is removed on exit. The first failure stops the script.
set -eu
cd "$(dirname "$0")/.."

work=$(mktemp -d /tmp/gw-driver-test.XXXXXX)
trap 'rm -rf "$work"' EXIT INT TERM
driver="./gw run selfhost/driver.gw --"
count=0
ok() { count=$((count + 1)); echo "ok $count - $1"; }
fail() { echo "FAIL - $1" >&2; exit 1; }
no_temps() {
    for f in "$1".gw-run.c "$1".gw-run-bin; do
        [ ! -e "$f" ] || fail "temporary left behind: $f"
    done
}

# 1. run: emit -> cc -> execute, argument forwarded, output equal
#    to running the same source with the Rust compiler.
timeout 60 $driver run selfhost/driver-example.gw -- World \
    > "$work/run-out.txt"
timeout 30 ./gw run selfhost/driver-example.gw -- World \
    > "$work/want-out.txt"
diff -u "$work/want-out.txt" "$work/run-out.txt"
grep -qx 'hello, World!' "$work/run-out.txt"
no_temps selfhost/driver-example.gw
ok "run executes the example, output matches gw run"

# 2. run: bare extra arguments are program arguments too, and an
#    argument that looks like shell syntax is passed literally
#    (run_cmd execs without a shell).
timeout 60 $driver run selfhost/driver-example.gw 'Budi; echo pwned' \
    > "$work/run-out.txt"
grep -qx 'hello, Budi; echo pwned!' "$work/run-out.txt"
ok "run passes arguments literally, no shell"

# 3. run: stdout, stderr, and a nonzero exit code are forwarded
#    separately and exactly.
set +e
timeout 60 $driver run selfhost/driver-example.gw -- fail \
    > "$work/run-out.txt" 2> "$work/run-err.txt"
rc=$?
set -e
[ "$rc" -eq 3 ] || fail "run exit code $rc, want 3"
grep -qx 'driver-example: about to exit 3' "$work/run-out.txt"
grep -qx 'driver-example: failing on request' "$work/run-err.txt"
no_temps selfhost/driver-example.gw
ok "run forwards stdout, stderr, and exit code 3"

# 4. run: a program outside the emit subset is refused by emit.gw;
#    the refusal goes to stderr with the driver prefix, the stage
#    exit code is forwarded, and no temporaries remain.
printf 'let a: str? = "x"\nprint(a + "y")\n' > "$work/bad.gw"
set +e
timeout 60 $driver run "$work/bad.gw" \
    > "$work/run-out.txt" 2> "$work/run-err.txt"
rc=$?
set -e
[ "$rc" -ne 0 ] || fail "run of refused program exited 0"
grep -q 'error: driver run: emit.gw' "$work/run-err.txt"
no_temps "$work/bad.gw"
ok "run reports an emit refusal, program not run"

# 5. run: a failing cc is reported the same way. CC is an argv[0],
#    not a shell command, so a CC with shell syntax cannot run.
printf 'print("hi")\n' > "$work/hi.gw"
set +e
CC=/bin/false timeout 60 $driver run "$work/hi.gw" \
    > "$work/run-out.txt" 2> "$work/run-err.txt"
rc=$?
set -e
[ "$rc" -eq 1 ] || fail "run with CC=/bin/false exit $rc, want 1"
grep -q 'error: driver run: cc' "$work/run-err.txt"
no_temps "$work/hi.gw"
set +e
CC='cc; echo pwned' timeout 60 $driver run "$work/hi.gw" \
    > "$work/run-out.txt" 2> "$work/run-err.txt"
rc=$?
set -e
[ "$rc" -eq 127 ] || fail "run with shell-syntax CC exit $rc, want 127"
# The error message quotes the CC value itself; only a bare
# "pwned" line on stdout would prove a shell ran it.
if grep -qx pwned "$work/run-out.txt"; then
    fail "CC shell syntax was executed"
fi
no_temps "$work/hi.gw"
ok "run reports cc failure; CC is never run through a shell"

# 6. run: a program that never finishes is killed at
#    GW_DRIVER_RUN_TIMEOUT_MS and exits 124, temporaries removed.
printf 'while true {\n}\n' > "$work/loop.gw"
set +e
GW_DRIVER_RUN_TIMEOUT_MS=1500 timeout 60 $driver run "$work/loop.gw" \
    > "$work/run-out.txt" 2> "$work/run-err.txt"
rc=$?
set -e
[ "$rc" -eq 124 ] || fail "run timeout exit $rc, want 124"
grep -q 'error: driver run: program .* timed out' "$work/run-err.txt"
no_temps "$work/loop.gw"
ok "run kills a timed-out program with exit 124"

# 7. run: an existing temporary is never overwritten.
printf 'keep me\n' > "$work/hi.gw.gw-run-bin"
set +e
timeout 60 $driver run "$work/hi.gw" \
    > "$work/run-out.txt" 2> "$work/run-err.txt"
rc=$?
set -e
[ "$rc" -eq 1 ] || fail "run over existing temporary exit $rc, want 1"
grep -qx 'keep me' "$work/hi.gw.gw-run-bin"
rm "$work/hi.gw.gw-run-bin"
ok "run refuses to overwrite an existing temporary"

# 8. build regression: emit -> cc -> rename still works, and a
#    refused build leaves a previous output untouched.
timeout 60 $driver build selfhost/driver-example.gw "$work/example-bin" \
    > "$work/build-out.txt"
grep -qx "build ok: $work/example-bin" "$work/build-out.txt"
"$work/example-bin" Citra > "$work/run-out.txt"
grep -qx 'hello, Citra!' "$work/run-out.txt"
printf 'previous\n' > "$work/old-bin"
set +e
timeout 60 $driver build "$work/bad.gw" "$work/old-bin" \
    > "$work/build-out.txt" 2> "$work/build-err.txt"
rc=$?
set -e
[ "$rc" -ne 0 ] || fail "build of refused program exited 0"
grep -q 'error: driver build: emit.gw' "$work/build-err.txt"
grep -qx 'previous' "$work/old-bin"
ok "build still works and preserves the old output on refusal"

# 9. Dispatch regression: check still forwards checker.gw, and a
#    missing run source / unknown command are usage errors (2).
timeout 60 $driver check selfhost/driver-example.gw > "$work/run-out.txt"
grep -qx 'ok' "$work/run-out.txt"
set +e
timeout 30 $driver run > /dev/null 2>&1
rc=$?
set -e
[ "$rc" -eq 2 ] || fail "run without source exit $rc, want 2"
set +e
timeout 30 $driver frobnicate "$work/hi.gw" > /dev/null 2>&1
rc=$?
set -e
[ "$rc" -eq 2 ] || fail "unknown command exit $rc, want 2"
ok "check dispatch and usage errors unchanged"

echo "selfhost driver ok ($count cases; run = emit -> cc -> execute)"
