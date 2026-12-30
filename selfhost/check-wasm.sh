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
# Valid programs outside the subset live in wasm-cases/reject/:
# gw run must accept them, and the self-hosted backend must
# reject them with an "error: wasm subset: ..." message, never
# silently wrong WAT. (The Rust backend accepts some of them;
# that gap is the documented subset boundary, not a failure.)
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

count=0
for f in selfhost/wasm-cases/*.gw examples/wasm.gw; do
    # 11-template.gw is a measured superset: the self-hosted
    # backend accepts string interpolation, `gw wasm` rejects
    # it. It is checked against gw run below instead.
    case $f in *11-template.gw) continue ;; esac
    name=$(basename "$f" .gw)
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

# The template superset case: output must match gw run (each
# print is a single str argument, so the host newline matches).
f=selfhost/wasm-cases/11-template.gw
timeout 60 ./gw run "$f" > "$work/template.native" 2>&1 \
    || fail "gw run rejects $f"
if timeout 60 ./gw wasm "$f" > "$work/template.rust.wat" 2>/dev/null; then
    fail "gw wasm now accepts templates; fold 11-template.gw into the main corpus"
fi
timeout 120 ./gw run selfhost/wasm.gw -- "$f" \
    > "$work/template.ours.wat" 2> "$work/template.err" \
    || { cat "$work/template.err" >&2; fail "wasm.gw rejects $f"; }
timeout 60 python3 selfhost/wat-run.py "$work/template.ours.wat" \
    > "$work/template.ours.out" 2> "$work/template-run.err" \
    || { cat "$work/template-run.err" >&2
         fail "self-hosted WAT for $f does not assemble/run"; }
cmp -s "$work/template.native" "$work/template.ours.out" \
    || { diff -u "$work/template.native" "$work/template.ours.out" >&2
         fail "template output differs from gw run"; }
echo "ok $f (superset: gw wasm rejects interpolation, output matches gw run)"

neg=0
for f in selfhost/wasm-cases/reject/*.gw; do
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
if [ "$neg" -lt 5 ]; then
    fail "only $neg negative cases, minimum 5"
fi

echo "check-wasm ok: $count positive cases match gw wasm output byte for byte, $neg negative cases rejected clearly"
