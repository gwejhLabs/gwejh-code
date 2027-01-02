#!/bin/sh
# Self-hosting Wasm backend corpus: each program in
# selfhost/wasm-cases/*.gw (plus examples/wasm.gw, which is
# inside the subset) is emitted to WAT by both the Rust backend
# (`gw wasm`) and the self-hosted backend
# (`gw run selfhost/wasm.gw -- file.gw`). Both modules are
# assembled and run under the identical host by
# selfhost/wat-run.py (the lab box has Node but no wat2wasm;
# the host is the one the Rust WAT documents: env.print_i64 /
# env.print_str, each printing its argument plus a newline, and
# the exported main is called). The two outputs must match byte
# for byte; the WAT text itself is not compared, since the
# self-hosted module only carries the helpers it uses.
#
# The superset cases below (string interpolation, tuples and
# closures, generics, inheritance/interfaces/traits, imports,
# by-reference capture, inferred lambda returns, tcp/clock/fs
# host imports and http_serve in-module over them, string
# indexing/slicing, slice/spread/comprehension/concat,
# future.ready()/wait(ms), the ptr builtins, rest functions
# as values, run_cmd/run_cmd_input over the env.run_cmd
# host import, async functions and functions with defaults
# as values, env_get over the env.env_get host import, the
# random/clock-format/env/args host imports (rand_int,
# choice/shuffle in-module over it, env/env_has/env_set,
# args, format_wib/date_parts/parse_date/...), host
# builtins called inside a lambda, a serve+client pair in
# one program and spawn/channel waits on the second host
# thread over the shared memory, assert/assert_eq with
# the exact native file:line:column R011 line,
# fd_poll/fd_poll_write over the tcp host, async fn
# calls running non-eagerly on the second host thread,
# int(str) plus the native ptr/fn print forms, float(str)
# exact conversion plus parse_float_try, Future/Channel
# printing as the native word "record", and the inlined
# std:time/uuid/base32/jsonpath modules plus std:https
# validation)
# int(str) plus the native ptr/fn print forms, the json
# text builtins and Json family inlined as declarations,
# std:task and std:db inlined verbatim (db over the fs
# host and env.write_file_atomic), std:https/std:ai
# validation in front of the https stub plus the direct
# https_request scheme/host validation inside it, std:ws
# serve+client over the tcp host with inlined
# base64/sha1, the pure builtins the std: modules use
# (pi/e, repeat/pad/trim/count, map_keys, array
# search/reverse/unique/optional helpers, gcd, sha256
# inlined as prelude declarations; the float math
# family over env.sin/env.pow/... host imports;
# round/sign/is_nan/is_inf/is_finite and write_str)
# with the std:geo/bloom/graph/ui/dotenv/unionfind/
# audio modules over them (82-std-builtins), regex_match
# inlined as a prelude Thompson NFA with the native
# syntax/flags/limits and the std:money/semver/units/
# validate modules over it (83-regex-match), the rest
# of the regex family over the same engine as a Pike VM
# with native captures, priority, empty-match advance,
# split groups, replacement templates, and regex_valid
# messages (84-regex-family), the alias-free append
# builder growing in place behind a capacity companion
# with native immutable semantics for aliases, escapes,
# captures, finally, and rebounds (85-append-builder),
# a user declaration shadowing one regex family name
# while the rest still inline (86-regex-shadow),
# length-prefixed NUL str values with C
# boundary truncation, extern records by value flattened
# to leaf fields with multi-value results, nested
# Json printing with bare arr/obj alias identity, and
# extern callbacks crossing as the closure pointer through
# the exported function-pointer table, the host running
# qsort/bsearch/atexit over it with the native reentrant
# semantics: distinct handlers, atexit last-registered
# first)
# are refused by `gw wasm`, so they are compared against
# `gw run` instead, and the script fails if `gw wasm` starts
# accepting one (fold it into the main corpus then). Their
# prints are single-argument (bools through str(...)), so the
# host newline and 1/0 forms match `gw run` byte for byte.
#
# Valid programs outside the subset live in wasm-cases/reject/:
# gw run must accept them, and the self-hosted backend must
# reject them with an "error: wasm subset: ..." message,
# never silently wrong WAT. The directory is currently empty:
# its last two cases (an effects needs clause, an ownership
# move) joined the positive corpus as 76-effects-ownership
# once the backend lowered both contracts, and no other
# valid-program reject is known. An extern function as a
# value is not one: both checkers refuse it (E205 unknown
# variable, checker case extern-fn-value), so the backend
# refusing it by name is parity, not a subset gap.
#
# Invalid programs live in wasm-cases/reject-invalid/:
# gw run must refuse them (an inlined builtin such as
# base64_encode or json_escape taken as a value, E205,
# and a result on the left of ??, E213, generic T!
# included), and the self-hosted backend must refuse
# them by name too, never silently accept a program the
# checkers reject just because the builtin is inlined as
# a declaration or a result unwraps like an optional.
#
# Four cases cannot compare against gw run stdout alone:
# wasm-cases/host/read-file-throw.gw catches the host
# read_file failure as a gw exception in the Wasm module,
# while gw run aborts with the native R007 line, and
# wasm-cases/host/rand-throw.gw catches the rand_int/
# choice/rand_bytes bounds failures gw run aborts on with
# R010; they are checked against their expected output
# below, and the script fails if gw run starts catching
# them too (fold them into the superset corpus then).
# host/std-stub.gw covers the stub paths (std:sql with
# no sqlite3 service, https/ai with no TLS service)
# against their expected native error forms; gw run
# would open a real database and reach a network, so it
# is not run there.
# host/exit.gw, host/assert-fail.gw, host/int-invalid.gw,
# host/int-overflow.gw, host/float-invalid.gw,
# host/float-range.gw, host/index-oob.gw,
# host/slice-oob.gw, host/substr-oob.gw, and
# host/str-index-oob.gw end the process, so their exit
# codes and stderr are checked below as well.
# host/https-stub.gw is checked against its expected
# output directly: a validated std:https request returns
# a clear err in-module (no TLS in the host), where
# gw run would try the network.
# host/extern-callback-record.gw is checked against its
# expected output directly: its host_* externs are
# host-provided symbols calling a record callback back with
# flattened leaves, which gw run cannot link.
# host/atexit-throw.gw, host/atexit-exit.gw, and
# host/atexit-assert.gw end the process through the atexit
# handlers, so their stdout, stderr, and exit codes are
# compared against gw run directly below.
set -eu
cd "$(dirname "$0")/.."

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-wasm.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

fail() {
    echo "check-wasm FAIL: $*" >&2
    exit 1
}

[ -x ./gw ] || fail "./gw missing/not executable in $(pwd)"
command -v node > /dev/null 2>&1 || fail "node not found on PATH"
command -v python3 > /dev/null 2>&1 || fail "python3 not found"

superset="11-template 15-tuple-closure 16-generic 17-inheritance 18-import-std 19-import-local 20-capture-mutate 21-lambda-inferred 22-string-index-slice 23-slice-spread-comprehension-concat 24-rest-param 25-async-spawn-channel 26-extern 27-import-queue 28-import-http 29-throw-catch 30-bytes 31-extern-host 32-http-host 33-clock-fs-host 34-tcp-host 35-http-serve-host 36-channel-scheduler 37-select-recv 38-future-ready-wait 39-ptr 40-rest-fn-value 41-run-cmd-host 42-async-fn-value 43-env-get-host 44-defaults-fn-value 45-host-builtin-lambda 46-host-builtin-shadow 47-args-env-host 48-random-env-args-host 50-scheduler-reactor 51-http-serve-client 52-spawn-thread 53-assert 54-fd-poll-host 55-async-thread 56-int-str-ptr-print 57-float-str 58-future-channel-print 59-std-time-uuid 60-std-base32-jsonpath 61-std-https 62-generic-nested 63-json-text 64-std-task-db 65-std-ai-https 66-std-ws 67-nul-string 68-extern-record 69-json-nested-bare 70-extern-record-generic 71-extern-record-inherited 72-extern-callback 73-extern-callback-atexit 78-generic-effects-ownership 79-lambda-optional-return 80-https-request-validation 81-builtin-shadow 82-std-builtins 83-regex-match 84-regex-family 85-append-builder 86-regex-shadow"
count=0
for f in selfhost/wasm-cases/*.gw examples/wasm.gw; do
    # The superset cases are checked against gw run below.
    name=$(basename "$f" .gw)
    case " $superset " in *" $name "*) continue ;; esac
    timeout 60 ./gw run "$f" > "$work/$name.native" \
        2> "$work/$name.native.err" \
        || { cat "$work/$name.native.err" >&2
             fail "gw run rejects positive case $f"; }
    timeout 60 ./gw wasm "$f" > "$work/$name.rust.wat" \
        2> "$work/$name.rust.err" \
        || { cat "$work/$name.rust.err" >&2
             fail "gw wasm rejects positive case $f"; }
    timeout 60 python3 selfhost/wat-run.py "$work/$name.rust.wat" \
        > "$work/$name.rust.out" 2> "$work/$name.rust-run.err" \
        || { cat "$work/$name.rust-run.err" >&2
             fail "Rust WAT for $f does not assemble/run"; }
    timeout 120 ./gw run selfhost/wasm.gw -- "$f" \
        > "$work/$name.ours.wat" 2> "$work/$name.ours.err" \
        || { cat "$work/$name.ours.wat" "$work/$name.ours.err" >&2
             fail "wasm.gw rejects positive case $f"; }
    timeout 60 python3 selfhost/wat-run.py "$work/$name.ours.wat" \
        > "$work/$name.ours.out" 2> "$work/$name.ours-run.err" \
        || { cat "$work/$name.ours-run.err" >&2
             fail "self-hosted WAT for $f does not assemble/run"; }
    cmp -s "$work/$name.rust.out" "$work/$name.ours.out" \
        || { diff -u "$work/$name.rust.out" "$work/$name.ours.out" >&2
             fail "output differs from gw wasm for $f"; }
    count=$((count + 1))
    echo "ok $f"
done
if [ "$count" -lt 10 ]; then
    fail "only $count positive cases, minimum 10"
fi

# The host read_file throw: the Wasm module catches it, gw
# run aborts with R007 (see the header note).
host_f="selfhost/wasm-cases/host/read-file-throw.gw"
if timeout 60 ./gw run "$host_f" > "$work/host.native" \
    2> "$work/host.native.err"; then
    fail "gw run now catches read_file failure; fold $host_f into the superset corpus"
fi
grep -qF 'R007 cannot read file' "$work/host.native.err" \
    || { cat "$work/host.native.err" >&2
         fail "gw run failure for $host_f is not the R007 abort"; }
timeout 120 ./gw run selfhost/wasm.gw -- "$host_f" \
    > "$work/host.ours.wat" 2> "$work/host.err" \
    || { cat "$work/host.err" >&2; fail "wasm.gw rejects $host_f"; }
timeout 60 python3 selfhost/wat-run.py "$work/host.ours.wat" \
    > "$work/host.ours.out" 2> "$work/host-run.err" \
    || { cat "$work/host-run.err" >&2
         fail "self-hosted WAT for $host_f does not assemble/run"; }
printf '%s\n' 'caught: R007 cannot read file' \
    'caught bytes: R007 cannot read file' 'after' \
    > "$work/host.expected"
cmp -s "$work/host.expected" "$work/host.ours.out" \
    || { diff -u "$work/host.expected" "$work/host.ours.out" >&2
         fail "host read_file throw output differs for $host_f"; }
echo "ok $host_f (host throw caught in-module; gw run aborts R007)"

# The random bounds throws: caught in-module, gw run
# aborts with R010 (see the header note).
rand_f="selfhost/wasm-cases/host/rand-throw.gw"
if timeout 60 ./gw run "$rand_f" > "$work/rand.native" \
    2> "$work/rand.native.err"; then
    fail "gw run now catches rand bounds; fold $rand_f into the superset corpus"
fi
grep -qF 'R010 rand_int needs lo <= hi' "$work/rand.native.err" \
    || { cat "$work/rand.native.err" >&2
         fail "gw run failure for $rand_f is not the R010 abort"; }
timeout 120 ./gw run selfhost/wasm.gw -- "$rand_f" \
    > "$work/rand.ours.wat" 2> "$work/rand.err" \
    || { cat "$work/rand.err" >&2; fail "wasm.gw rejects $rand_f"; }
timeout 60 python3 selfhost/wat-run.py "$work/rand.ours.wat" \
    > "$work/rand.ours.out" 2> "$work/rand-run.err" \
    || { cat "$work/rand-run.err" >&2
         fail "self-hosted WAT for $rand_f does not assemble/run"; }
printf '%s\n' 'caught: R010 rand_int needs lo <= hi' \
    'caught: R010 choice from empty array' \
    'caught: R008 negative length' 'after' \
    > "$work/rand.expected"
cmp -s "$work/rand.expected" "$work/rand.ours.out" \
    || { diff -u "$work/rand.expected" "$work/rand.ours.out" >&2
         fail "host rand throw output differs for $rand_f"; }
echo "ok $rand_f (bounds throws caught in-module; gw run aborts R010)"

# Record callbacks: the host calls back with flattened
# leaves (see the header note).
rec_f="selfhost/wasm-cases/host/extern-callback-record.gw"
timeout 120 ./gw run selfhost/wasm.gw -- "$rec_f" \
    > "$work/rec.ours.wat" 2> "$work/rec.err" \
    || { cat "$work/rec.err" >&2; fail "wasm.gw rejects $rec_f"; }
timeout 60 python3 selfhost/wat-run.py "$work/rec.ours.wat" \
    > "$work/rec.ours.out" 2> "$work/rec-run.err" \
    || { cat "$work/rec-run.err" >&2
         fail "self-hosted WAT for $rec_f does not assemble/run"; }
printf '%s\n' '142' '42' '18' '41 42' '9 3' '175' '13.0' \
    'halo!' 'n=42' '1' '0' '77' '42' '42' '42' '11' '11' \
    'caught pair boom' 'main done' \
    > "$work/rec.expected"
cmp -s "$work/rec.expected" "$work/rec.ours.out" \
    || { diff -u "$work/rec.expected" "$work/rec.ours.out" >&2
         fail "record callback output differs for $rec_f"; }
echo "ok $rec_f (record callback leaves through the host)"

# The std stub paths: sql/https/ai answer their native
# error forms in-module (see the header note).
stub_f="selfhost/wasm-cases/host/std-stub.gw"
timeout 120 ./gw run selfhost/wasm.gw -- "$stub_f" \
    > "$work/stub.ours.wat" 2> "$work/stub.err" \
    || { cat "$work/stub.err" >&2; fail "wasm.gw rejects $stub_f"; }
timeout 60 python3 selfhost/wat-run.py \
    "$work/stub.ours.wat" \
    > "$work/stub.ours.out" 2> "$work/stub-run.err" \
    || { cat "$work/stub-run.err" >&2
         fail "self-hosted WAT for $stub_f does not assemble/run"; }
printf '%s\n' 'err(sql unavailable: sqlite3 is not available in the Wasm host)' 'false' '[]' \
    'false' '[]' 'false' 'false' '0' 'closed' \
    'err(https is not available in the Wasm host)' \
    'true' \
    'err(https is not available in the Wasm host)' \
    > "$work/stub.expected"
cmp -s "$work/stub.expected" "$work/stub.ours.out" \
    || { diff -u "$work/stub.expected" "$work/stub.ours.out" >&2
         fail "std stub output differs for $stub_f"; }
echo "ok $stub_f (sql/https/ai stub error forms)"
# exit(code), a failing assert_eq, and int(str)/float(str)
# or overflowing input end the process: stdout stops at
# "before", the exit codes match gw run, and the failure
# line on stderr matches gw run byte for byte,
# file:line:column R011/R008/R001 prefix included.
for spec in "exit 3" "assert-fail 1" "int-invalid 1" \
    "int-overflow 1" "float-invalid 1" \
    "float-range 1" "index-oob 1" "slice-oob 1" \
    "substr-oob 1" "str-index-oob 1"; do
    set -- $spec
    host_name=$1
    want_rc=$2
    host_f="selfhost/wasm-cases/host/$host_name.gw"
    set +e
    timeout 60 ./gw run "$host_f" > "$work/host-$host_name.native" \
        2> "$work/host-$host_name.native.err"
    native_rc=$?
    set -e
    [ "$native_rc" -eq "$want_rc" ] \
        || fail "gw run exit code for $host_f is $native_rc, want $want_rc"
    printf '%s\n' 'before' > "$work/host-$host_name.expected"
    cmp -s "$work/host-$host_name.expected" \
        "$work/host-$host_name.native" \
        || fail "gw run stdout for $host_f is not just before"
    timeout 120 ./gw run selfhost/wasm.gw -- "$host_f" \
        > "$work/host-$host_name.wat" \
        2> "$work/host-$host_name.err" \
        || { cat "$work/host-$host_name.err" >&2
             fail "wasm.gw rejects $host_f"; }
    set +e
    timeout 60 python3 selfhost/wat-run.py \
        "$work/host-$host_name.wat" \
        > "$work/host-$host_name.out" \
        2> "$work/host-$host_name-run.err"
    wasm_rc=$?
    set -e
    [ "$wasm_rc" -eq "$want_rc" ] \
        || { cat "$work/host-$host_name-run.err" >&2
             fail "Wasm exit code for $host_f is $wasm_rc, want $want_rc"; }
    cmp -s "$work/host-$host_name.expected" \
        "$work/host-$host_name.out" \
        || fail "Wasm stdout for $host_f is not just before"
    if [ "$host_name" != "exit" ]; then
        case "$host_name" in
            assert-fail)
                want_line='assert-fail.gw:6:1 R011 assertion failed: 1 != 2' ;;
            int-invalid)
                want_line='int-invalid.gw:6:13 R008 invalid integer' ;;
            int-overflow)
                want_line='int-overflow.gw:5:7 R001 integer overflow' ;;
            float-invalid)
                want_line='float-invalid.gw:6:13 R008 invalid float' ;;
            float-range)
                want_line='float-range.gw:5:13 R008 float out of range' ;;
            index-oob)
                want_line='index-oob.gw:6:9 R003 index out of bounds' ;;
            slice-oob)
                want_line='slice-oob.gw:6:9 R003 slice out of bounds' ;;
            substr-oob)
                want_line='substr-oob.gw:5:7 R003 slice out of bounds' ;;
            str-index-oob)
                want_line='str-index-oob.gw:5:11 R002 index out of range' ;;
        esac
        printf '%s\n' "$want_line" \
            > "$work/host-$host_name.stderr.expected"
        cmp -s "$work/host-$host_name.stderr.expected" \
            "$work/host-$host_name.native.err" \
            || { cat "$work/host-$host_name.native.err" >&2
                 fail "gw run stderr for $host_f differs"; }
        cmp -s "$work/host-$host_name.native.err" \
            "$work/host-$host_name-run.err" \
            || { cat "$work/host-$host_name-run.err" >&2
                 fail "Wasm stderr for $host_f differs"; }
    fi
    echo "ok $host_f (exit code $want_rc, stdout stops at before)"
done

# The https stub: a validated request returns the clear
# in-module err (gw run would try the network).
https_f="selfhost/wasm-cases/host/https-stub.gw"
timeout 120 ./gw run selfhost/wasm.gw -- "$https_f" \
    > "$work/https-stub.wat" 2> "$work/https-stub.err" \
    || { cat "$work/https-stub.err" >&2
         fail "wasm.gw rejects $https_f"; }
timeout 60 python3 selfhost/wat-run.py \
    "$work/https-stub.wat" \
    > "$work/https-stub.out" 2> "$work/https-stub-run.err" \
    || { cat "$work/https-stub-run.err" >&2
         fail "self-hosted WAT for $https_f does not assemble/run"; }
printf '%s\n' 'err(https is not available in the Wasm host)' \
    'err(https is not available in the Wasm host)' \
    > "$work/https-stub.expected"
cmp -s "$work/https-stub.expected" "$work/https-stub.out" \
    || { diff -u "$work/https-stub.expected" \
             "$work/https-stub.out" >&2
         fail "https stub output differs for $https_f"; }
echo "ok $https_f (validated https returns the clear stub err)"

# The atexit process endings: a throwing handler (the
# native uncaught line, earlier handlers still run in
# last-registered-first order, exit 1),
# exit(code) running the handlers and keeping its code,
# and a failing assert running them after the R011 line.
# Stdout, stderr, and exit code all match gw run.
for host_name in atexit-throw atexit-exit atexit-assert; do
    host_f="selfhost/wasm-cases/host/$host_name.gw"
    set +e
    timeout 60 ./gw run "$host_f" \
        > "$work/$host_name.native" \
        2> "$work/$host_name.native.err"
    native_rc=$?
    set -e
    timeout 120 ./gw run selfhost/wasm.gw -- "$host_f" \
        > "$work/$host_name.wat" \
        2> "$work/$host_name.err" \
        || { cat "$work/$host_name.err" >&2
             fail "wasm.gw rejects $host_f"; }
    set +e
    timeout 60 python3 selfhost/wat-run.py \
        "$work/$host_name.wat" \
        > "$work/$host_name.out" \
        2> "$work/$host_name-run.err"
    wasm_rc=$?
    set -e
    [ "$wasm_rc" -eq "$native_rc" ] \
        || { cat "$work/$host_name-run.err" >&2
             fail "Wasm exit code for $host_f is $wasm_rc, gw run $native_rc"; }
    cmp -s "$work/$host_name.native" "$work/$host_name.out" \
        || { diff -u "$work/$host_name.native" \
                 "$work/$host_name.out" >&2
             fail "Wasm stdout for $host_f differs from gw run"; }
    cmp -s "$work/$host_name.native.err" \
        "$work/$host_name-run.err" \
        || { diff -u "$work/$host_name.native.err" \
                 "$work/$host_name-run.err" >&2
             fail "Wasm stderr for $host_f differs from gw run"; }
    echo "ok $host_f (atexit ending matches gw run stdout, stderr, exit $native_rc)"
done

# The superset cases: output must match gw run (each print is
# a single str/int argument or a bool through str(...), so the
# host newline and 1/0 forms match).
sup_count=0
for name in $superset; do
    f="selfhost/wasm-cases/$name.gw"
    if [ "$name" = "47-args-env-host" ]; then
        env -u GW_WASM_MISSING_XYZ GW_WASM_ENV=halo \
            GW_WASM_EMPTY= timeout 60 ./gw run "$f" -- \
            alpha "beta gamma" "" --dash "héllo" \
            > "$work/$name.native" 2>&1 \
            || fail "gw run rejects $f"
    else
        timeout 60 ./gw run "$f" > "$work/$name.native" 2>&1 \
            || fail "gw run rejects $f"
    fi
    if timeout 60 ./gw wasm "$f" > "$work/$name.rust.wat" 2>/dev/null; then
        fail "gw wasm now accepts $f; fold it into the main corpus"
    fi
    timeout 120 ./gw run selfhost/wasm.gw -- "$f" \
        > "$work/$name.ours.wat" 2> "$work/$name.err" \
        || { cat "$work/$name.err" >&2; fail "wasm.gw rejects $f"; }
    if [ "$name" = "47-args-env-host" ]; then
        env -u GW_WASM_MISSING_XYZ GW_WASM_ENV=halo \
            GW_WASM_EMPTY= timeout 60 python3 \
            selfhost/wat-run.py "$work/$name.ours.wat" -- \
            alpha "beta gamma" "" --dash "héllo" \
            > "$work/$name.ours.out" 2> "$work/$name-run.err" \
            || { cat "$work/$name-run.err" >&2
                 fail "self-hosted WAT for $f does not assemble/run"; }
    else
        timeout 60 python3 selfhost/wat-run.py \
            "$work/$name.ours.wat" \
            > "$work/$name.ours.out" 2> "$work/$name-run.err" \
            || { cat "$work/$name-run.err" >&2
                 fail "self-hosted WAT for $f does not assemble/run"; }
    fi
    cmp -s "$work/$name.native" "$work/$name.ours.out" \
        || { diff -u "$work/$name.native" "$work/$name.ours.out" >&2
             fail "superset output differs from gw run for $f"; }
    sup_count=$((sup_count + 1))
    echo "ok $f (superset: gw wasm rejects it, output matches gw run)"
done

neg=0
for f in selfhost/wasm-cases/reject/*.gw; do
    [ -e "$f" ] || continue
    name=$(basename "$f" .gw)
    timeout 60 ./gw run "$f" > "$work/reject-$name.native" \
        2> "$work/reject-$name.native.err" \
        || { cat "$work/reject-$name.native.err" >&2
             fail "negative case $f must be valid for gw run"; }
    if timeout 120 ./gw run selfhost/wasm.gw -- "$f" \
        > "$work/reject-$name.wat" 2> "$work/reject-$name.err"; then
        fail "wasm.gw must reject out-of-subset program $f"
    fi
    grep -qF 'error: wasm subset:' \
        "$work/reject-$name.wat" "$work/reject-$name.err" \
        || fail "wasm.gw rejection for $f is unclear"
    neg=$((neg + 1))
    echo "ok reject $f ($(grep -hF 'error: wasm subset:' \
        "$work/reject-$name.wat" "$work/reject-$name.err" | head -1))"
done

inv=0
for f in selfhost/wasm-cases/reject-invalid/*.gw; do
    [ -e "$f" ] || continue
    name=$(basename "$f" .gw)
    if timeout 60 ./gw run "$f" > "$work/invalid-$name.native" \
        2> "$work/invalid-$name.native.err"; then
        fail "invalid case $f must be refused by gw run"
    fi
    if timeout 120 ./gw run selfhost/wasm.gw -- "$f" \
        > "$work/invalid-$name.wat" \
        2> "$work/invalid-$name.err"; then
        fail "wasm.gw must reject invalid program $f"
    fi
    grep -qF 'error: wasm subset:' \
        "$work/invalid-$name.wat" "$work/invalid-$name.err" \
        || fail "wasm.gw rejection for $f is unclear"
    inv=$((inv + 1))
    echo "ok reject-invalid $f ($(grep -hF \
        'error: wasm subset:' "$work/invalid-$name.wat" \
        "$work/invalid-$name.err" | head -1))"
done

echo "check-wasm ok: $count positive cases match gw wasm output byte for byte, $sup_count superset cases match gw run, 2 host-throw cases caught in-module, 1 std stub case matches its expected error forms, 10 host exit/assert/int/float/bounds cases match gw run exit codes, 1 https stub case, 1 record-callback host case, 3 atexit host cases match gw run stdout/stderr/exit, $neg negative cases rejected clearly, $inv invalid cases refused by both"
