#!/bin/sh
# Self-hosting C emitter corpus (separate from check.sh): each program
# in selfhost/emit-cases/*.gw uses only the subset already
# supported by emit.gw, which includes maps with record values
# ({str: Item}), nested maps ({str: {str: int}} at any depth),
# maps of scalar/optional-scalar arrays, arrays of maps
# ([{str: int}]), optional/result containers, ?. access, pkg:
# imports, FFI link markers, effects, str? and Record?
# some/none/??/is_none, async/spawn returning any supported
# type (async generic functions included, and a worker
# throw reappearing at await as its message; spawn
# closures read
# captures and return results, writing a capture is the E233
# data-race error, and a stored closure value in a variable,
# container element, or record field spawns like an inline
# closure -- 114-stored-closure-spawn.gw), channels of any
# supported element type
# (bool/float/void/boxed included), futures and channels
# inside record fields and nested containers, maps of
# optional functions, generic records inside arrays, tuples,
# maps, and fn types, nested arrays of records, maps of
# nested/record/generic/function arrays and of functions,
# recursive generic records, generic record alias mutation
# through every alias form, function values printed bare as
# <fn> and inside containers as a decimal closure address
# (asserted through portable identity facts, since the value
# is process-specific), collection resuming after spawn/async
# workers finish while refusing during one
# (122-gc-after-spawn.gw), a generic record returned from FFI,
# float match, throw/catch of any supported payload type
# (boxed included), generic tuple/fn-type/
# method-type/default/optional-record patterns, maps of optional
# records, the GC/arena builtins (58-gc-arena.gw asserts only
# portable facts, since arena byte counts are
# implementation-defined), concurrent await of one future with
# tuple identities built on several threads
# (111-concurrent-await.gw), and a foreign FFI thread entering
# through a callback before any spawn, which disables
# collection (112-ffi-foreign-thread.gw), and FFI callback
# pools: nested/repeated calls to one extern, two foreign
# threads through one extern, and a retained handler closure
# rooted before its first callback (113-ffi-callback-
# reentrant.gw), lambda free names resolving as globals or
# user shadows and functions returning optionals
# (116-lambda-captures.gw), and the scalar/random builtins plus
# native-parity parse_date (117-builtin-scalars.gw), and
# lambdas returning an optional in stored, annotated,
# immediate, argument, returned, captured, container, and
# generic positions (118-lambda-optional-return.gw), and maps
# of optional-scalar arrays, bytes, and future/channel arrays
# named by closure/tuple/container typedefs
# (121-map-typedef-order.gw), an async fn main entry
# point whose Future[void] the C main awaits
# (123-async-main.gw), a spawn closure calling a captured
# closure variable, whose shared cell it reads through the
# captured fn value (124-spawn-captured-fn-call.gw), and
# slice() on bytes in record-field, map, optional, nested,
# returned, and array-element positions
# (125-bytes-slice-positions.gw), and a std: definition
# shadowing a
# core builtin of the same name (std:path path_join and
# path_stem, 131-std-path-join.gw), and the M:N cooperative
# scheduler: nested await, consumer-first channel recv,
# timed wait/recv_timeout/select_recv inside a task, yield,
# a task throw caught at await in another task, 64 tasks
# sending to one channel, and one future awaited from
# several tasks (134-mn-scheduler.gw; the same output with
# GW_WORKERS=1 is the cooperative proof, checked by hand),
# and M:N stage 2: safe-point preemption of a hog loop,
# blocking tcp/file offload, and 512-spawn/producer/
# consumer checksum stress (135-mn-stage2.gw; GW_WORKERS=1
# is the preemption/offload proof, checked by hand), with
# R013 deadlock detection in runtime-fail/mn-deadlock.gw.
# Every gw/cc/binary run is bounded (timeout, virtual-memory
# ulimit, nice, as in bootstrap.sh) so a hanging case fails
# instead of eating the machine. emit.gw output is compiled
# with cc and its output compared byte
# for byte with `gw run` on the same program; any difference at all
# fails the harness. Valid programs outside the subset live in
# emit-cases/reject/: gw run must accept them, emit.gw must
# reject them with an "error: emit subset: ..." message, not silently
# wrong C. Programs in emit-cases/runtime-fail/ must fail
# under gw run (a failing assert/assert_eq); the emitted
# binary must fail with byte-identical stdout and stderr
# and the same exit code, so the native failure line
# (entry file, line, column, R011) is covered exactly.
set -eu
cd "$(dirname "$0")/.."

run_bounded() {
    (
        ulimit -v 2097152 2> /dev/null || true
        exec timeout -k 5 60 nice -n 10 "$@"
    )
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

count=0
for f in selfhost/emit-cases/*.gw; do
    if [ ! -e "$f" ]; then
        echo "FAIL: no positive cases in selfhost/emit-cases/" >&2
        exit 1
    fi
    name=$(basename "$f" .gw)
    if ! run_bounded ./gw run "$f" > "$tmp/$name.want" 2> "$tmp/$name.want.err"; then
        echo "FAIL: gw run rejects positive case $f" >&2
        cat "$tmp/$name.want.err" >&2
        exit 1
    fi
    if ! run_bounded ./gw run selfhost/emit.gw -- "$f" > "$tmp/$name.c" 2> "$tmp/$name.emit.err"; then
        echo "FAIL: emit.gw rejects positive case $f" >&2
        cat "$tmp/$name.c" "$tmp/$name.emit.err" >&2
        exit 1
    fi
    link_flags=$(sed -n 's|^/\* gw-link: \([A-Za-z0-9_+.-]*\) \*/$|-l\1|p' "$tmp/$name.c" | sort -u)
    if ! run_bounded cc -o "$tmp/$name.bin" "$tmp/$name.c" -lm $link_flags 2> "$tmp/$name.cc.err"; then
        echo "FAIL: cc rejects emitted C for $f" >&2
        cat "$tmp/$name.cc.err" >&2
        exit 1
    fi
    if ! run_bounded "$tmp/$name.bin" > "$tmp/$name.got" 2> "$tmp/$name.got.err"; then
        echo "FAIL: C binary exited non-zero for $f" >&2
        cat "$tmp/$name.got.err" >&2
        exit 1
    fi
    if ! cmp -s "$tmp/$name.want" "$tmp/$name.got"; then
        echo "FAIL: C output differs from gw run for $f" >&2
        diff -u "$tmp/$name.want" "$tmp/$name.got" >&2 || true
        exit 1
    fi
    count=$((count + 1))
    echo "ok $f"
done
if [ "$count" -lt 8 ]; then
    echo "FAIL: only $count positive cases, minimum 8" >&2
    exit 1
fi

neg=0
for f in selfhost/emit-cases/reject/*.gw; do
    if [ ! -e "$f" ]; then
        continue
    fi
    name=$(basename "$f" .gw)
    if ! run_bounded ./gw run "$f" > "$tmp/reject-$name.want" 2> "$tmp/reject-$name.want.err"; then
        echo "FAIL: negative case $f must be a valid program for gw run" >&2
        cat "$tmp/reject-$name.want.err" >&2
        exit 1
    fi
    if run_bounded ./gw run selfhost/emit.gw -- "$f" > "$tmp/reject-$name.c" 2> "$tmp/reject-$name.emit.err"; then
        echo "FAIL: emit.gw must reject out-of-subset program $f" >&2
        exit 1
    fi
    if ! grep -qF 'error: emit subset:' "$tmp/reject-$name.c" "$tmp/reject-$name.emit.err"; then
        echo "FAIL: emit.gw rejection for $f is unclear" >&2
        cat "$tmp/reject-$name.c" "$tmp/reject-$name.emit.err" >&2
        exit 1
    fi
    neg=$((neg + 1))
    echo "ok reject $f ($(grep -hF 'error: emit subset:' "$tmp/reject-$name.c" "$tmp/reject-$name.emit.err" | head -1))"
done

for f in selfhost/emit-cases/reject-invalid/*.gw; do
    if run_bounded ./gw run selfhost/emit.gw -- "$f" > "$tmp/ti.c" 2> "$tmp/ti.err"; then
        echo "FAIL: emit.gw must reject $f" >&2; exit 1
    fi
    grep -qE "error: emit subset:|parse error at byte" "$tmp/ti.c" "$tmp/ti.err" || { echo "FAIL: unclear rejection $f" >&2; exit 1; }
    neg=$((neg + 1)); echo "ok reject-invalid $f"
done

fail=0
for f in selfhost/emit-cases/runtime-fail/*.gw; do
    if [ ! -e "$f" ]; then
        continue
    fi
    name=$(basename "$f" .gw)
    want_code=0
    run_bounded ./gw run "$f" > "$tmp/fail-$name.want" 2> "$tmp/fail-$name.want.err" || want_code=$?
    if [ "$want_code" -eq 0 ]; then
        echo "FAIL: runtime-fail case $f must fail under gw run" >&2
        exit 1
    fi
    if ! run_bounded ./gw run selfhost/emit.gw -- "$f" > "$tmp/fail-$name.c" 2> "$tmp/fail-$name.emit.err"; then
        echo "FAIL: emit.gw rejects runtime-fail case $f" >&2
        cat "$tmp/fail-$name.c" "$tmp/fail-$name.emit.err" >&2
        exit 1
    fi
    link_flags=$(sed -n 's|^/\* gw-link: \([A-Za-z0-9_+.-]*\) \*/$|-l\1|p' "$tmp/fail-$name.c" | sort -u)
    if ! run_bounded cc -o "$tmp/fail-$name.bin" "$tmp/fail-$name.c" -lm $link_flags 2> "$tmp/fail-$name.cc.err"; then
        echo "FAIL: cc rejects emitted C for $f" >&2
        cat "$tmp/fail-$name.cc.err" >&2
        exit 1
    fi
    got_code=0
    run_bounded "$tmp/fail-$name.bin" > "$tmp/fail-$name.got" 2> "$tmp/fail-$name.got.err" || got_code=$?
    if [ "$got_code" -ne "$want_code" ]; then
        echo "FAIL: C exit code $got_code differs from gw run $want_code for $f" >&2
        exit 1
    fi
    if ! cmp -s "$tmp/fail-$name.want" "$tmp/fail-$name.got"; then
        echo "FAIL: C stdout differs from gw run for $f" >&2
        diff -u "$tmp/fail-$name.want" "$tmp/fail-$name.got" >&2 || true
        exit 1
    fi
    if ! cmp -s "$tmp/fail-$name.want.err" "$tmp/fail-$name.got.err"; then
        echo "FAIL: C stderr differs from gw run for $f" >&2
        diff -u "$tmp/fail-$name.want.err" "$tmp/fail-$name.got.err" >&2 || true
        exit 1
    fi
    fail=$((fail + 1))
    echo "ok runtime-fail $f"
done
if [ "$fail" -lt 1 ]; then
    echo "FAIL: no runtime-fail cases" >&2
    exit 1
fi

# Runtime errors: both gw run and the emitted binary must fail
# with byte-identical stdout and stderr (the entry
# file:line:column prefix and the R-coded message) and the
# same exit code; the .txt pins the R-code text as
# documentation.
rt=0
for f in selfhost/emit-cases/runtime-errors/*.gw; do
    name=$(basename "$f" .gw)
    want=$(cat "${f%.gw}.txt")
    want_rc=0
    run_bounded ./gw run "$f" > "$tmp/rt-$name.want" 2> "$tmp/rt-$name.want.err" || want_rc=$?
    if [ "$want_rc" -eq 0 ]; then
        echo "FAIL: gw run must fail at runtime for $f" >&2; exit 1
    fi
    grep -qF "$want" "$tmp/rt-$name.want.err" || {
        echo "FAIL: gw run runtime error for $f lacks: $want" >&2
        cat "$tmp/rt-$name.want.err" >&2; exit 1; }
    if ! run_bounded ./gw run selfhost/emit.gw -- "$f" > "$tmp/rt-$name.c" 2> "$tmp/rt-$name.emit.err"; then
        echo "FAIL: emit.gw rejects runtime-error case $f" >&2
        cat "$tmp/rt-$name.c" "$tmp/rt-$name.emit.err" >&2; exit 1
    fi
    if ! run_bounded cc -w -o "$tmp/rt-$name.bin" "$tmp/rt-$name.c" -lm 2> "$tmp/rt-$name.cc.err"; then
        echo "FAIL: cc rejects emitted C for $f" >&2
        cat "$tmp/rt-$name.cc.err" >&2; exit 1
    fi
    got_rc=0
    run_bounded "$tmp/rt-$name.bin" > "$tmp/rt-$name.got" 2> "$tmp/rt-$name.got.err" || got_rc=$?
    if [ "$got_rc" -eq 0 ]; then
        echo "FAIL: emitted binary must fail at runtime for $f" >&2; exit 1
    fi
    if [ "$got_rc" -ne "$want_rc" ]; then
        echo "FAIL: runtime error exit code differs for $f ($got_rc vs $want_rc)" >&2; exit 1
    fi
    cmp -s "$tmp/rt-$name.want.err" "$tmp/rt-$name.got.err" || {
        echo "FAIL: runtime error stderr differs for $f" >&2
        diff -u "$tmp/rt-$name.want.err" "$tmp/rt-$name.got.err" >&2 || true
        exit 1; }
    grep -qF "$want" "$tmp/rt-$name.got.err" || {
        echo "FAIL: emitted runtime error for $f lacks: $want" >&2
        cat "$tmp/rt-$name.got.err" >&2; exit 1; }
    cmp -s "$tmp/rt-$name.want" "$tmp/rt-$name.got" || {
        echo "FAIL: stdout before runtime error differs for $f" >&2; exit 1; }
    rt=$((rt + 1))
    echo "ok runtime-error $f"
done

echo "selfhost emit corpus ok ($count positive cases match gw run exactly, $neg negative cases rejected clearly, $fail runtime-fail cases match gw run exactly, $rt runtime-error cases match gw run exactly)"
