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
# (121-map-typedef-order.gw), and an async fn main entry
# point whose Future[void] the C main awaits
# (123-async-main.gw), a spawn closure calling a captured
# closure variable, whose shared cell it reads through the
# captured fn value (124-spawn-captured-fn-call.gw), and
# slice() on bytes in record-field, map, optional, nested,
# returned, and array-element positions
# (125-bytes-slice-positions.gw).
# Every gw/cc/binary run is bounded (timeout, virtual-memory
# ulimit, nice, as in bootstrap.sh) so a hanging case fails
# instead of eating the machine. emit.gw output is compiled
# with cc and its output compared byte
# for byte with `gw run` on the same program; any difference at all
# fails the harness. Valid programs outside the subset live in
# emit-cases/reject/: gw run must accept them, emit.gw must
# reject them with an "error: emit subset: ..." message, not silently
# wrong C.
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

echo "selfhost emit corpus ok ($count positive cases match gw run exactly, $neg negative cases rejected clearly)"
