#!/bin/sh
# Tests for selfhost/driver.gw and for the unified gwc
# driver commands that mirror gw (plain check and
# check --json/--lib, build/run check diagnostics and
# missing main, the default build output name, silent
# build success, build/run CLI misuse and output guard,
# eval, test, fuzz, signatures,
# guide, --licenses, --version, bindgen (WIT to .gw
# stubs, component WAT, --validate), pkg publish to a
# local registry, the emit-c/wasm
# aliases, '-' stdin for run/build too, and
# build --target aarch64), above all the `run`
# command that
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


# 10. The unified gwc driver surface that mirrors gw:
#     check --json/--lib, eval, test, fuzz, signatures,
#     guide, --licenses, the emit-c/wasm aliases, and '-'
#     stdin input. gwc is built the check-gwc.sh stage-0
#     way (./gw runs emit.gw on gwc.gw, cc builds it);
#     ./gw is only the expected-output oracle. Cases run
#     in the scratch directory so eval/stdin temporaries
#     ("<eval>", "<stdin>") never land in the repository,
#     and the build cache is scratch-local too.
timeout 600 nice -n 10 ./gw run selfhost/emit.gw -- \
    selfhost/gwc.gw > "$work/gwc.c" 2> "$work/gwc.err" \
    || { cat "$work/gwc.err" >&2; fail "emit.gw rejects gwc.gw"; }
timeout 600 nice -n 10 cc -O1 -o "$work/gwc" "$work/gwc.c" -lm \
    || fail "cc failed to build gwc"
gwc="$work/gwc"
gw="$PWD/gw"
export GW_CACHE_DIR="$work/cache"
cd "$work"
printf 'print(1)\n' > ok.gw
printf 'fn add(a: int, b: int = 2) -> int { return a + b }\n' > lib.gw
printf 'fn main() { let x: int = "s" }\n' > bad.gw
printf 'fn broken( {\n' > parsebad.gw
printf 'fn main() { match 1 { case 1 if true { print(1) } } }\n' > guard.gw
printf 'fn main() { print(1 @ 2) }\n' > lexbad.gw
printf 'assert_eq(1, 1)\nprint("t")\n' > t.gw
printf 'fn main() needs io { print(1) }\n' > strict-ok.gw
printf 'fn main() { print(1) }\n' > strict-bad.gw
printf 'fn main() needs io { assert_eq(1, 1) print(2) }\n' > strict-test.gw
printf 'fn main() { print(1) }\n' > stdin-strict-bad.txt
printf 'assert_eq(1, 2)\n' > tfail.gw
cat > sig.gw <<'EOF'
async fn fetch(url: str, retries: int) needs net, fs -> str { return url }
fn gen[T](xs: [T]) -> T? { return none }
fn m(a: {str: int}, b: (int, str), ...rest: str) -> [int] { return [] }
record Point { x: int, fn norm() -> int { return self.x } }
print(fetch("u", 1))
EOF
# same_cmd LABEL STDIN_FILE COMMAND...: run COMMAND with
# gw and with gwc (the command's first word is replaced),
# require identical stdout, stderr, and exit code.
same_cmd() {
    label=$1; stdin_file=$2; shift 2
    set +e
    timeout 120 nice -n 10 "$gw" "$@" < "$stdin_file" \
        > want-out.txt 2> want-err.txt
    want_rc=$?
    timeout 120 nice -n 10 "$gwc" "$@" < "$stdin_file" \
        > got-out.txt 2> got-err.txt
    got_rc=$?
    set -e
    [ "$got_rc" -eq "$want_rc" ] \
        || fail "$label exit $got_rc, gw exit $want_rc"
    cmp -s want-out.txt got-out.txt \
        || fail "$label stdout differs from gw"
    cmp -s want-err.txt got-err.txt \
        || fail "$label stderr differs from gw"
}
printf '' > empty-stdin.txt
printf 'print(2)\n' > stdin-src.txt
printf 'fn main() { let x: int = "s" }\n' > stdin-bad.txt
same_cmd "guide" empty-stdin.txt guide
same_cmd "guide --mini" empty-stdin.txt guide --mini
same_cmd "guide --bogus" empty-stdin.txt guide --bogus
same_cmd "--licenses" empty-stdin.txt --licenses
same_cmd "--licenses extra" empty-stdin.txt --licenses extra
ok "guide, guide --mini, and --licenses match gw byte for byte"
same_cmd "signatures" empty-stdin.txt signatures sig.gw
same_cmd "signatures stdin" stdin-src.txt signatures -
same_cmd "signatures missing" empty-stdin.txt signatures missing.gw
same_cmd "signatures parse error" empty-stdin.txt signatures parsebad.gw
ok "signatures matches gw (file, stdin, missing, parse error)"
same_cmd "fuzz default" empty-stdin.txt fuzz ok.gw
same_cmd "fuzz 50" empty-stdin.txt fuzz sig.gw 50
same_cmd "fuzz stdin" stdin-src.txt fuzz - 10
same_cmd "fuzz bad count" empty-stdin.txt fuzz ok.gw abc
same_cmd "fuzz extra" empty-stdin.txt fuzz ok.gw 5 extra
ok "fuzz counts match gw (default, N, stdin, bad N, extra arg)"
same_cmd "check --json ok" empty-stdin.txt check --json ok.gw
same_cmd "check --json bad" empty-stdin.txt check --json bad.gw
same_cmd "check --json parse" empty-stdin.txt check --json parsebad.gw
same_cmd "check --json missing" empty-stdin.txt check --json missing.gw
same_cmd "check --json --lib" empty-stdin.txt check --json --lib lib.gw
same_cmd "check --json no main" empty-stdin.txt check --json lib.gw
same_cmd "check --json stdin" stdin-bad.txt check --json -
same_cmd "check --json misuse" empty-stdin.txt check --json --bogus ok.gw
same_cmd "check --json missing input" empty-stdin.txt check --json
ok "check --json diagnostics match gw (ok, type, parse, io, lib, stdin, misuse)"
mkdir dir.gw
same_cmd "check ok" empty-stdin.txt check ok.gw
same_cmd "check bad" empty-stdin.txt check bad.gw
same_cmd "check parse error" empty-stdin.txt check parsebad.gw
same_cmd "check match guard" empty-stdin.txt check guard.gw
same_cmd "check --json match guard" empty-stdin.txt check --json guard.gw
same_cmd "check lex error" empty-stdin.txt check lexbad.gw
same_cmd "check --json lex error" empty-stdin.txt check --json lexbad.gw
same_cmd "check missing" empty-stdin.txt check missing.gw
same_cmd "check directory" empty-stdin.txt check dir.gw
same_cmd "check no main" empty-stdin.txt check lib.gw
same_cmd "check --lib" empty-stdin.txt check --lib lib.gw
same_cmd "check stdin ok" stdin-src.txt check -
same_cmd "check stdin bad" stdin-bad.txt check -
same_cmd "check misuse" empty-stdin.txt check --bogus ok.gw
same_cmd "check missing input" empty-stdin.txt check
same_cmd "check empty path" empty-stdin.txt check ""
same_cmd "check --json empty path" empty-stdin.txt check --json ""
same_cmd "check not a directory" empty-stdin.txt check ok.gw/sub.gw
same_cmd "check --json not a directory" empty-stdin.txt \
    check --json ok.gw/sub.gw
same_cmd "check deep not a directory" empty-stdin.txt \
    check ok.gw/no/sub.gw
ok "plain check matches gw (silent ok, file:line:column diagnostic on stderr, empty/not-a-directory E_IO)"
# build/run: the check diagnostic (type, parse, missing
# file, directory, missing main) is gw's file:line:column
# form on stderr, build success is silent, and a build
# without -o writes the file name without its extension
# in the current directory. same_cmd runs gw first, so a
# default/-o output already exists (executable) when gwc
# replaces it; the run of ./ok and ./prog below proves
# the default names.
mkdir sub
printf 'print(7)\n' > sub/prog.gw
printf 'print(9)\n' > a.b.gw
same_cmd "build output parent missing" empty-stdin.txt \
    build ok.gw -o no/dir/out
same_cmd "build output parent is file" empty-stdin.txt \
    build ok.gw -o ok.gw/out
same_cmd "build output empty" empty-stdin.txt build ok.gw -o ""
same_cmd "build empty source" empty-stdin.txt build ""
same_cmd "build empty source -o" empty-stdin.txt build "" -o out-empty
same_cmd "run empty source" empty-stdin.txt run ""
same_cmd "test empty source" empty-stdin.txt test ""
same_cmd "run not a directory" empty-stdin.txt run ok.gw/sub.gw
same_cmd "test not a directory" empty-stdin.txt test ok.gw/sub.gw
same_cmd "build ok -o" empty-stdin.txt build ok.gw -o out-same
./out-same > got-out.txt
grep -qx 1 got-out.txt
same_cmd "build ok default output" empty-stdin.txt build ok.gw
./ok > got-out.txt
grep -qx 1 got-out.txt
same_cmd "build subdir default output" empty-stdin.txt \
    build sub/prog.gw
./prog > got-out.txt
grep -qx 7 got-out.txt
same_cmd "build dotted default output" empty-stdin.txt \
    build a.b.gw
./a.b > got-out.txt
grep -qx 9 got-out.txt
same_cmd "build output named like a flag" empty-stdin.txt \
    build ok.gw -o --release
./--release > got-out.txt
grep -qx 1 got-out.txt
set +e
timeout 120 nice -n 10 "$gwc" build ok.gw "" \
    > got-out.txt 2> got-err.txt
rc=$?
set -e
[ "$rc" -eq 1 ] || fail "gwc build positional empty exit $rc, want 1"
grep -qx "E_IO refusing to overwrite $PWD/" got-err.txt
same_cmd "build bad" empty-stdin.txt build bad.gw -o out-bad
same_cmd "build parse error" empty-stdin.txt \
    build parsebad.gw -o out-parsebad
same_cmd "build no main" empty-stdin.txt build lib.gw -o out-lib
same_cmd "build missing" empty-stdin.txt \
    build missing.gw -o out-missing
same_cmd "build directory" empty-stdin.txt \
    build dir.gw -o out-dir
same_cmd "run ok" empty-stdin.txt run ok.gw
same_cmd "run bad" empty-stdin.txt run bad.gw
same_cmd "run parse error" empty-stdin.txt run parsebad.gw
same_cmd "run no main" empty-stdin.txt run lib.gw
same_cmd "run missing" empty-stdin.txt run missing.gw
same_cmd "run directory" empty-stdin.txt run dir.gw
printf 'fn add(a: int) -> int { return a }\n' > stdin-lib.txt
same_cmd "run stdin no main" stdin-lib.txt run -
same_cmd "run stdin bad" stdin-bad.txt run -
same_cmd "build stdin no main" stdin-lib.txt build -
same_cmd "build stdin no main -o" stdin-lib.txt \
    build - -o out-stdin-lib
same_cmd "build stdin ok -o" stdin-src.txt \
    build - -o out-stdin-ok
ok "build/run match gw (silent build, default output, check diagnostic, missing main)"
# build/run CLI misuse is E_CLI on stderr, exit 1, no
# usage text; the output guard refuses a directory, the
# source itself, and a non-executable existing file.
same_cmd "build no input" empty-stdin.txt build
same_cmd "run no input" empty-stdin.txt run
same_cmd "build bogus flag" empty-stdin.txt \
    build --bogus ok.gw
same_cmd "build bogus flag after file" empty-stdin.txt \
    build ok.gw --bogus
same_cmd "run bogus flag" empty-stdin.txt run --bogus ok.gw
same_cmd "run bare extra arg" empty-stdin.txt run ok.gw extra
same_cmd "run --release" empty-stdin.txt run --release ok.gw
same_cmd "run -- before input" empty-stdin.txt run -- ok.gw
same_cmd "build -- before input" empty-stdin.txt build -- ok.gw
same_cmd "build -o no value" empty-stdin.txt build ok.gw -o
same_cmd "build -o twice" empty-stdin.txt \
    build ok.gw -o out-x -o out-y
same_cmd "build --release twice" empty-stdin.txt \
    build ok.gw --release --release -o out-x
same_cmd "build -o then extra" empty-stdin.txt \
    build ok.gw -o out-x extra
same_cmd "build --target=x" empty-stdin.txt \
    build ok.gw --target=aarch64
same_cmd "build output is source" empty-stdin.txt \
    build ok.gw -o ok.gw
same_cmd "build output is ./source" empty-stdin.txt \
    build ok.gw -o ./ok.gw
same_cmd "build bad output is source" empty-stdin.txt \
    build bad.gw -o bad.gw
same_cmd "build output is directory" empty-stdin.txt \
    build ok.gw -o dir.gw
printf 'previous\n' > keep-text
same_cmd "build output is text file" empty-stdin.txt \
    build ok.gw -o keep-text
grep -qx previous keep-text
grep -qx 'print(1)' ok.gw
ok "build/run misuse and output guard match gw (E_CLI/E_IO, exit 1)"
same_cmd "test no main" empty-stdin.txt test lib.gw
same_cmd "test bad" empty-stdin.txt test bad.gw
same_cmd "eval no main" empty-stdin.txt \
    eval 'fn f() -> int { return 1 }'
same_cmd "eval type error" empty-stdin.txt \
    eval 'let x: int = "s"'
ok "test/eval check diagnostics match gw"
# --strict-effects on build/run/test/eval: flag in any
# position before --, once only (a repeat is E_CLI
# unexpected), after -- it is a program argument, and the
# strict diagnostic and exit code are gw's. The plain run
# and build of strict-bad.gw come first so a cache that
# ignored the flag would wrongly satisfy the strict ones.
same_cmd "run strict-bad plain first" empty-stdin.txt \
    run strict-bad.gw
same_cmd "run --strict-effects ok" empty-stdin.txt \
    run --strict-effects strict-ok.gw
same_cmd "run --strict-effects bad" empty-stdin.txt \
    run strict-bad.gw --strict-effects
same_cmd "run --strict-effects twice" empty-stdin.txt \
    run --strict-effects --strict-effects strict-ok.gw
same_cmd "run strict flag as program arg" empty-stdin.txt \
    run strict-bad.gw -- --strict-effects
same_cmd "run --strict-effects stdin bad" stdin-strict-bad.txt \
    run --strict-effects -
same_cmd "build strict-bad plain first" empty-stdin.txt \
    build strict-bad.gw -o out-strict-plain
same_cmd "build --strict-effects ok" empty-stdin.txt \
    build strict-ok.gw -o out-strict --strict-effects
./out-strict > got-out.txt
grep -qx 1 got-out.txt
same_cmd "build --strict-effects bad" empty-stdin.txt \
    build --strict-effects strict-bad.gw -o out-strict-bad
[ ! -e out-strict-bad ] || fail "strict build wrote an output"
same_cmd "build --strict-effects twice" empty-stdin.txt \
    build --strict-effects strict-ok.gw --strict-effects
same_cmd "build --strict-effects stdin no -o" \
    stdin-strict-bad.txt build --strict-effects -
same_cmd "test --strict-effects ok" empty-stdin.txt \
    test --strict-effects strict-test.gw
same_cmd "test --strict-effects bad" empty-stdin.txt \
    test strict-bad.gw --strict-effects
same_cmd "test --strict-effects twice" empty-stdin.txt \
    test --strict-effects --strict-effects strict-test.gw
same_cmd "test strict flag as program arg" empty-stdin.txt \
    test strict-bad.gw -- --strict-effects
same_cmd "test --strict-effects stdin bad" \
    stdin-strict-bad.txt test --strict-effects -
same_cmd "eval --strict-effects pure" empty-stdin.txt \
    eval --strict-effects '1 + 2'
same_cmd "eval --strict-effects bad" empty-stdin.txt \
    eval 'print(9)' --strict-effects
same_cmd "eval --strict-effects missing" empty-stdin.txt \
    eval --strict-effects
same_cmd "eval --strict-effects twice" empty-stdin.txt \
    eval --strict-effects --strict-effects '1 + 2'
same_cmd "eval strict flag as program arg" empty-stdin.txt \
    eval 'args()' -- --strict-effects
# gwc-only --no-check never drops --strict-effects: the
# strict check still runs and refuses strict-bad.gw.
set +e
timeout 120 nice -n 10 "$gwc" run --no-check \
    --strict-effects strict-bad.gw \
    > got-out.txt 2> got-err.txt
rc=$?
set -e
[ "$rc" -eq 1 ] || fail "gwc --no-check --strict-effects exit $rc, want 1"
grep -q 'E230' got-err.txt
timeout 120 nice -n 10 "$gwc" run --no-check \
    --strict-effects strict-ok.gw > got-out.txt
grep -qx 1 got-out.txt
ok "--strict-effects on build/run/test/eval matches gw (flag position, repeat, --, stdin, cache, --no-check)"
same_cmd "ast stdin" stdin-src.txt ast -
same_cmd "ast parse error" empty-stdin.txt ast parsebad.gw
same_cmd "ast not a directory" empty-stdin.txt ast ok.gw/sub.gw
same_cmd "signatures not a directory" empty-stdin.txt \
    signatures ok.gw/sub.gw
same_cmd "fuzz not a directory" empty-stdin.txt fuzz ok.gw/sub.gw 5
printf 'print(2)\n' | timeout 60 nice -n 10 "$gwc" lex - > got-out.txt
timeout 60 nice -n 10 "$gwc" lex ok.gw > want-out.txt
printf 'print(1)\n' | timeout 60 nice -n 10 "$gwc" lex - > got-out.txt
cmp -s want-out.txt got-out.txt || fail "lex stdin differs from lex file"
printf 'print(2)\n' | timeout 120 nice -n 10 "$gwc" emit - > got-out.txt
grep -q 'gw-runtime' got-out.txt
ok "ast/lex/emit read stdin; ast errors match gw"
timeout 120 nice -n 10 "$gwc" wasm ok.gw > got-out.txt
timeout 120 nice -n 10 "$gwc" emit-wasm ok.gw > want-out.txt
cmp -s want-out.txt got-out.txt || fail "wasm differs from emit-wasm"
printf 'print(1)\n' | timeout 120 nice -n 10 "$gwc" wasm - > got-out.txt
cmp -s want-out.txt got-out.txt || fail "wasm stdin differs from wasm file"
timeout 120 nice -n 10 "$gwc" emit-c ok.gw > got-out.txt
grep -q 'gw-runtime' got-out.txt
timeout 120 nice -n 10 "$gwc" emit-c ok.gw -o emitted.c
grep -q 'gw-runtime' emitted.c
printf 'print(1)\n' | timeout 120 nice -n 10 "$gwc" emit-c - > got-out.txt
grep -q 'gw-runtime' got-out.txt
same_cmd "wasm not a directory" empty-stdin.txt wasm ok.gw/sub.gw
same_cmd "wasm empty path" empty-stdin.txt wasm ""
set +e
timeout 120 nice -n 10 "$gwc" wasm bad.gw > got-out.txt 2> got-err.txt
rc=$?
set -e
[ "$rc" -eq 1 ] || fail "wasm refusal exit $rc, want 1"
[ ! -s got-out.txt ] || fail "wasm refusal wrote to stdout"
grep -q '^E_WASM wasm subset: ' got-err.txt
same_cmd "emit-c bad" empty-stdin.txt emit-c bad.gw
same_cmd "emit-c missing" empty-stdin.txt emit-c missing.gw
same_cmd "emit-c directory" empty-stdin.txt emit-c dir.gw
same_cmd "emit-c not a directory" empty-stdin.txt emit-c ok.gw/sub.gw
same_cmd "emit-c empty path" empty-stdin.txt emit-c ""
set +e
timeout 120 nice -n 10 "$gwc" emit-c lib.gw > got-out.txt 2> got-err.txt
rc=$?
set -e
[ "$rc" -eq 1 ] || fail "emit-c without main exit $rc, want 1"
[ ! -s got-out.txt ] || fail "emit-c refusal wrote to stdout"
grep -q 'E200' got-err.txt
ok "wasm alias and emit-c (stdout, -o, stdin, missing main, refusals on stderr)"
same_cmd "test ok" empty-stdin.txt test t.gw
set +e
timeout 120 nice -n 10 "$gwc" test tfail.gw > got-out.txt 2> got-err.txt
rc=$?
set -e
[ "$rc" -eq 1 ] || fail "test failure exit $rc, want 1"
if grep -q '^ok ' got-out.txt; then
    fail "test printed ok after an assertion failure"
fi
printf 'print(2)\n' | timeout 120 nice -n 10 "$gwc" test - > got-out.txt
grep -qx 'ok <stdin>' got-out.txt
ok "test matches gw on success, forwards failure, reads stdin"
timeout 120 nice -n 10 "$gwc" eval '1 + 2' > got-out.txt
grep -qx 3 got-out.txt
timeout 120 nice -n 10 "$gwc" eval 'let x = 3
x * 2' > got-out.txt
grep -qx 6 got-out.txt
timeout 120 nice -n 10 "$gwc" eval 'print(9)' > got-out.txt
grep -qx 9 got-out.txt
[ "$(wc -l < got-out.txt)" -eq 1 ] \
    || fail "eval print(9) printed more than once"
timeout 120 nice -n 10 "$gwc" eval '"hi"' > got-out.txt
grep -qx hi got-out.txt
timeout 120 nice -n 10 "$gwc" eval 'args()' -- x > got-out.txt
grep -qx '\[x\]' got-out.txt
same_cmd "eval BOM snippet" empty-stdin.txt \
    eval "$(printf '\357\273\2771 + 2')"
same_cmd "eval double BOM snippet" empty-stdin.txt \
    eval "$(printf '\357\273\277\357\273\2771 + 2')"
same_cmd "eval BOM type error" empty-stdin.txt \
    eval "$(printf '\357\273\277let x: int = "s"')"
set +e
timeout 120 nice -n 10 "$gwc" eval 'let x: int = "s"' \
    > got-out.txt 2> got-err.txt
rc=$?
set -e
[ "$rc" -eq 1 ] || fail "eval type error exit $rc, want 1"
set +e
timeout 120 nice -n 10 "$gwc" eval 'fn f() -> int { return 1 }' \
    > got-out.txt 2> got-err.txt
rc=$?
set -e
[ "$rc" -eq 1 ] || fail "eval without main exit $rc, want 1"
grep -qx '<eval>:1:1 E200 missing main function' got-err.txt
[ ! -e '<eval>' ] && [ ! -e '<stdin>' ] \
    || fail "eval/stdin temporary left behind"
ok "eval prints the last value, forwards args, reports errors"
set +e
timeout 60 nice -n 10 "$gwc" frobnicate ok.gw > got-out.txt 2> got-err.txt
rc=$?
set -e
[ "$rc" -eq 1 ] || fail "gwc unknown command exit $rc, want 1"
grep -qx 'E_CLI unknown command `frobnicate`; see gw --help' got-err.txt
timeout 60 nice -n 10 "$gwc" > got-out.txt
grep -q 'gwc eval' got-out.txt
ok "gwc unknown command and bare usage match the gw shape"
same_cmd "--help extra" empty-stdin.txt --help extra
same_cmd "-h extra" empty-stdin.txt -h extra
same_cmd "lsp extra" empty-stdin.txt lsp extra
same_cmd "lsp --help" empty-stdin.txt lsp --help
for help_arg in --help -h help; do
    timeout 60 nice -n 10 "$gwc" "$help_arg" > got-out.txt
    grep -q 'usage: gwc' got-out.txt
done
ok "--help/-h/help print the gwc usage; help and lsp misuse match gw"
same_cmd "--version" empty-stdin.txt --version
same_cmd "-V" empty-stdin.txt -V
same_cmd "--version extra" empty-stdin.txt --version extra
same_cmd "-V extra" empty-stdin.txt -V extra
ok "--version and -V match gw byte for byte"
printf 'print(args())\n' > stdin-args.txt
same_cmd "run stdin" stdin-args.txt run - -- x y
printf 'print(2)\n' | timeout 120 nice -n 10 "$gwc" run - \
    > got-out.txt 2> got-err.txt
grep -qx 2 got-out.txt
set +e
printf 'fn main() { let x: int = "s" }\n' \
    | timeout 120 nice -n 10 "$gwc" run - \
    > got-out.txt 2> got-err.txt
rc=$?
set -e
[ "$rc" -ne 0 ] || fail "run stdin of a type error exited 0"
[ ! -e '<stdin>' ] && [ ! -e '<stdin>.gw-run.c' ] \
    && [ ! -e '<stdin>.gw-run-bin' ] \
    || fail "run stdin temporary left behind"
ok "run reads stdin, forwards program args, cleans up on refusal"
printf 'print(3)\n' | timeout 120 nice -n 10 "$gwc" \
    build - -o stdin-prog > got-out.txt 2> got-err.txt
[ ! -s got-out.txt ] && [ ! -s got-err.txt ] \
    || fail "build stdin -o was not silent"
./stdin-prog > got-out.txt
grep -qx 3 got-out.txt
printf 'print(4)\n' | timeout 120 nice -n 10 "$gwc" \
    build - stdin-prog2 > got-out.txt 2> got-err.txt
./stdin-prog2 > got-out.txt
grep -qx 4 got-out.txt
same_cmd "build stdin empty output" stdin-src.txt build - -o ""
same_cmd "build stdin no -o" stdin-src.txt build -
same_cmd "build stdin no -o bad" stdin-bad.txt build -
printf 'previous\n' > keep-stdin-bin
set +e
printf 'fn main() { let x: int = "s" }\n' \
    | timeout 120 nice -n 10 "$gwc" build - -o keep-stdin-bin \
    > got-out.txt 2> got-err.txt
rc=$?
set -e
[ "$rc" -ne 0 ] || fail "build stdin of a type error exited 0"
grep -qx previous keep-stdin-bin
[ ! -e '<stdin>' ] && [ ! -e keep-stdin-bin.gw-build.c ] \
    && [ ! -e keep-stdin-bin.gw-build-bin ] \
    || fail "build stdin temporary left behind"
ok "build reads stdin (-o and positional); missing -o matches gw; refusal preserves output"
# bindgen: WIT to .gw stubs, component WAT, the C
# header extern wrapper, the
# structural validator, and the CLI/parse/IO errors.
# same_cmd runs gw first, so -o outputs already exist
# when gwc rewrites them with the same message.
cat > sample.wit <<'EOF'
package example:calculator@0.1.0;

interface math {
    record point { x: s32, y: s32 }
    enum mode { fast, precise }
    variant outcome { value(s32), failed(string), empty }
    flags perms { read, write }
    type names = list<string>;
    add: func(a: s32, b: s32) -> s32;
    label: func(p: point, m: mode) -> string;
    divide: func(a: f64, b: f64) -> result<f64, string>;
    maybe: func(n: option<s32>) -> option<string>;
}

world calculator {
    import wasi:io/poll@0.2.0;
    export math;
    export run: func() -> s32;
    export greet: func(name: string) -> string;
}
EOF
cat > res.wit <<'EOF'
interface files {
    use wasi:io/streams.{input-stream};
    resource handle {
        constructor(path: string);
        read: func(n: u32) -> list<u8>;
        static open: func(p: string) -> handle;
    }
}
EOF
printf 'interface x { f: func() -> future<s32>; }\n' > bad.wit
printf '(component (export "a" (func $f)) (export "a" (func $g)))\n' \
    > dup.wat
printf '(component (func $f (canon lift (core func $nope))))\n' \
    > lift.wat
cat > sample.h <<'EOF'
#ifndef SAMPLE_H
#define SAMPLE_H
#define SAMPLE_INIT_VIDEO 0x00000020u
#define SAMPLE_MAX (1 << 10)
#define SAMPLE_NAME "sample"
typedef unsigned int sample_flags;
typedef struct SamplePoint { double x; double y; } SamplePoint;
typedef struct SampleWindow SampleWindow;
typedef int (*SampleCmp)(const void *a, const void *b);
enum SampleMode { SAMPLE_FAST, SAMPLE_PRECISE = 4, SAMPLE_SLOW };
extern int sample_init(sample_flags flags);
extern const char *sample_error(void);
extern void sample_quit(void);
extern double sample_length(SamplePoint p);
extern SampleWindow *sample_open(const char *title, int w, int h);
extern int sample_printf(const char *fmt, ...);
extern size_t sample_size(void);
extern float sample_ratio(void);
extern int sample_count;
static inline int sample_helper(int x) { return x; }
#endif
EOF

mkdir -p sub inc
cat > sub/types.h <<'EOF'
#pragma once
#define DEMO_MAX 64
#define DEMO_DECL(name) int name(void)
struct Rect { int x; int y; int w; int h; };
union Value { int i; double d; void *p; };
struct Flags { unsigned a:3; unsigned b:5; int c; };
struct Packed { char c; long v; } __attribute__((packed));
EOF
printf 'int demo_extra(void);\n' > inc/extra.h
cat > demo.h <<'EOF'
#include "sub/types.h"
#include <stddef.h>
#include <extra.h>
#define DEMO_VERSION() 3
#define CAT(a, b) a##b
#define STR(x) #x
#define DEMO_SIZE sizeof(struct Rect)
#define DEMO_STR STR(hello)
#if defined(DEMO_NEW) && DEMO_NEW
int demo_new_api(struct Rect *r);
#else
int demo_old_api(void);
#endif
DEMO_DECL(demo_ping);
int CAT(demo_, pong)(void);
const char *demo_name(void);
union Value demo_value(void);
int demo_asm(void) __asm__("demo_renamed");
EOF
same_cmd "bindgen gw" empty-stdin.txt bindgen sample.wit
same_cmd "bindgen component" empty-stdin.txt \
    bindgen --component sample.wit
same_cmd "bindgen resource" empty-stdin.txt bindgen res.wit
same_cmd "bindgen resource component" empty-stdin.txt \
    bindgen --component res.wit
same_cmd "bindgen -o stubs" empty-stdin.txt \
    bindgen sample.wit -o stubs.gw
same_cmd "bindgen stubs check" empty-stdin.txt \
    check --lib stubs.gw
same_cmd "bindgen -o component" empty-stdin.txt \
    bindgen --component sample.wit -o comp.wat
same_cmd "bindgen validate" empty-stdin.txt \
    bindgen --validate comp.wat
same_cmd "bindgen validate duplicate" empty-stdin.txt \
    bindgen --validate dup.wat
same_cmd "bindgen validate lift" empty-stdin.txt \
    bindgen --validate lift.wat
same_cmd "bindgen no input" empty-stdin.txt bindgen
same_cmd "bindgen bogus flag" empty-stdin.txt \
    bindgen --bogus sample.wit
same_cmd "bindgen stdin refused" empty-stdin.txt bindgen -
same_cmd "bindgen missing" empty-stdin.txt \
    bindgen missing.wit
same_cmd "bindgen unsupported type" empty-stdin.txt \
    bindgen bad.wit
same_cmd "bindgen extra input" empty-stdin.txt \
    bindgen sample.wit res.wit
same_cmd "bindgen -o no value" empty-stdin.txt \
    bindgen sample.wit -o
same_cmd "bindgen -o missing dir" empty-stdin.txt \
    bindgen sample.wit -o no/dir/out.gw
same_cmd "bindgen header" empty-stdin.txt \
    bindgen --lib sample sample.h
same_cmd "bindgen header -o wrapper" empty-stdin.txt \
    bindgen sample.h -o wrapper.gw
same_cmd "bindgen header wrapper check" empty-stdin.txt \
    check --lib wrapper.gw
same_cmd "bindgen lib on wit" empty-stdin.txt \
    bindgen --lib m sample.wit
same_cmd "bindgen component on header" empty-stdin.txt \
    bindgen --component sample.h
same_cmd "bindgen lib no value" empty-stdin.txt \
    bindgen --lib
same_cmd "bindgen lib bad name" empty-stdin.txt \
    bindgen --lib 'bad/name' sample.h
same_cmd "bindgen header includes macros layout" \
    empty-stdin.txt bindgen --lib demo -I inc \
    -DDEMO_NEW=1 demo.h
same_cmd "bindgen header no-includes" empty-stdin.txt \
    bindgen --no-includes demo.h
same_cmd "bindgen header -o wrapper2" empty-stdin.txt \
    bindgen -DDEMO_NEW=1 -UDEMO_NEW demo.h -o wrapper2.gw
same_cmd "bindgen header wrapper2 check" \
    empty-stdin.txt check --lib wrapper2.gw
same_cmd "bindgen bad define" empty-stdin.txt \
    bindgen -D 9BAD demo.h
same_cmd "bindgen -I no value" empty-stdin.txt bindgen -I
same_cmd "bindgen header flag on wit" empty-stdin.txt \
    bindgen -DDEMO_NEW sample.wit
ok "bindgen matches gw (.gw stubs, component WAT, --validate, C header wrapper, errors)"
# pkg publish: gw publishes fresh, gwc republishes the
# same registry (descriptions inherited, index rewritten
# identically), then both refuse changed content for the
# published version and the same CLI/registry errors.
mkdir -p pubpkg/sub
printf '{"name":"mathx","version":"0.2.0","dependencies":{}}\n' \
    > pubpkg/gwejh.json
printf 'fn double(x: int) -> int = x * 2\n' > pubpkg/mathx.gw
printf 'fn deep() -> int = 7\n' > pubpkg/sub/deep.gw
same_cmd "pkg publish" empty-stdin.txt pkg publish pubpkg \
    --registry pubreg --description-en 'Math helpers' \
    --description-id 'Bantuan matematika'
grep -q '"description_en": "Math helpers"' \
    pubreg/registry.json || fail "publish lost description_en"
[ -f pubreg/packages/mathx/0.2.0/sub/deep.gw ] \
    || fail "publish did not copy nested .gw files"
same_cmd "pkg publish republish" empty-stdin.txt \
    pkg publish pubpkg --registry pubreg
printf 'fn double(x: int) -> int = x * 3\n' > pubpkg/mathx.gw
same_cmd "pkg publish immutable" empty-stdin.txt \
    pkg publish pubpkg --registry pubreg
printf 'fn double(x: int) -> int = x * 2\n' > pubpkg/mathx.gw
same_cmd "pkg publish remote refused" empty-stdin.txt \
    pkg publish pubpkg --registry https://example.com/reg
same_cmd "pkg publish no registry" empty-stdin.txt \
    pkg publish pubpkg
same_cmd "pkg publish missing package" empty-stdin.txt \
    pkg publish nope --registry pubreg
same_cmd "pkg publish overlap" empty-stdin.txt \
    pkg publish pubpkg --registry pubpkg/reg
same_cmd "pkg publish bogus flag" empty-stdin.txt \
    pkg publish pubpkg --bogus --registry pubreg
ok "pkg publish matches gw (fresh, republish, immutable, errors)"
is_aarch64_elf() {
    [ "$(od -An -tu1 -j 18 -N 2 "$1" | tr -d ' \n')" = 1830 ]
}
timeout 180 nice -n 10 "$gwc" build ok.gw \
    --target aarch64 -o prog-arm > got-out.txt 2> got-err.txt
[ ! -s got-out.txt ] && [ ! -s got-err.txt ] \
    || fail "target build was not silent"
is_aarch64_elf prog-arm || fail "prog-arm is not an AArch64 ELF"
timeout 180 nice -n 10 "$gwc" build ok.gw \
    --target aarch64 -o prog-arm > got-out.txt 2> got-err.txt
[ ! -s got-out.txt ] && [ ! -s got-err.txt ] \
    || fail "repeat target build was not silent"
timeout 180 nice -n 10 "$gwc" build --target aarch64 \
    --release ok.gw -o prog-arm3 > got-out.txt 2> got-err.txt
is_aarch64_elf prog-arm3 || fail "prog-arm3 is not an AArch64 ELF"
printf 'print(8)\n' | timeout 180 nice -n 10 "$gwc" \
    build - --target aarch64 -o stdin-arm \
    > got-out.txt 2> got-err.txt
is_aarch64_elf stdin-arm || fail "stdin-arm is not an AArch64 ELF"
same_cmd "target missing value" empty-stdin.txt \
    build ok.gw --target
same_cmd "target unknown" empty-stdin.txt \
    build ok.gw --target bogus -o arm-bad
same_cmd "target duplicate" empty-stdin.txt \
    build ok.gw --target aarch64 --target aarch64 -o arm-bad
export GW_AARCH64_CC=/bin/false
same_cmd "target compiler fails" empty-stdin.txt \
    build ok.gw --target aarch64 -o arm-bad
export GW_AARCH64_CC=' '
same_cmd "target compiler empty" empty-stdin.txt \
    build ok.gw --target aarch64 -o arm-bad
export GW_AARCH64_CC=/nonexistent-cc-xyz
same_cmd "target compiler missing" empty-stdin.txt \
    build ok.gw --target aarch64 -o arm-bad
unset GW_AARCH64_CC
printf 'previous\n' > keep-arm
chmod +x keep-arm
set +e
GW_AARCH64_CC=cc timeout 180 nice -n 10 "$gwc" build ok.gw \
    --target aarch64 -o keep-arm > got-out.txt 2> got-err.txt
rc=$?
set -e
[ "$rc" -eq 1 ] || fail "host-cc target build exit $rc, want 1"
grep -qx 'E_BUILD compiler did not produce an AArch64 ELF' \
    got-err.txt
grep -qx previous keep-arm
[ ! -e keep-arm.gw-build.c ] && [ ! -e keep-arm.gw-build-bin ] \
    || fail "target build temporary left behind"
ok "build --target aarch64 makes an AArch64 ELF (no cache); target and toolchain errors match gw"

echo "selfhost driver ok ($count cases; run = emit -> cc -> execute; gwc surface matches gw)"

