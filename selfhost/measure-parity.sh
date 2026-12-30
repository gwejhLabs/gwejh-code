#!/bin/sh
# Measure self-hosting parity over examples/*.gw. Read-only report:
# it never edits the tree, and scratch files live in a temp dir.
#
# For every example it records two verdicts:
#
#   emitter  pass    emit.gw produced C, cc built it, and the
#                    binary's stdout matches `gw run` byte for byte
#            reject  emit.gw refused with "error: emit subset: ..."
#            wrong   anything else: emit failed without that
#                    marker, cc failed, the binary failed, the
#                    reference run failed, or stdout differed
#            skip    never executed (see SKIP below)
#   checker  agree / disagree between `gw check` and checker.gw
#            on accept vs reject; an accept must print exactly
#            "ok", and a timeout counts as disagree, not agree.
#
# An example is only executed when the emitter claims to support
# it, so a rejected example is never run. Network, server, and
# SDL examples are never executed at all, neither through
# `gw run` nor as compiled C; the static checker comparison
# still runs for them because checking does not run the example.
# An example printing time- or random-dependent output would
# show up as wrong/output-diff, since stdout is compared exactly.
# One exception: gc.gw prints arena byte counts and gc_stats
# numbers, which are implementation-defined (the native arena
# and the emitted mark-sweep heap account differently), so for
# gc.gw only, digits on the first five lines are normalized
# before comparing; the labels and the final saved-chain total
# line must still match exactly.
#
# Every step (gw check, checker, emit, cc, binary, reference
# run) has its own timeout: GW_PARITY_TIMEOUT seconds, default
# 10. Executed programs run with stdin closed, each in its own
# scratch directory, so file side effects cannot leak between
# the reference run and the compiled binary or into the tree.
# The repo guide files are copied into both scratch dirs:
# examples/effects.gw reads guide.gw relative to the cwd.
#
# Exit status: 0 when there are no wrong/disagree rows, 1 when
# there are, 2 when the measurement itself cannot run.
set -u
cd "$(dirname "$0")/.." || exit 2
root=$(pwd)

timeout_s=${GW_PARITY_TIMEOUT:-10}
case $timeout_s in
    ''|*[!0-9]*)
        echo "GW_PARITY_TIMEOUT must be a positive integer (seconds)" >&2
        exit 2
        ;;
esac
if [ "$timeout_s" -lt 1 ]; then
    echo "GW_PARITY_TIMEOUT must be a positive integer (seconds)" >&2
    exit 2
fi
if [ ! -x ./gw ]; then
    echo "missing ./gw; build it first (see selfhost/README.md)" >&2
    exit 2
fi
for tool in cc timeout; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "missing required tool: $tool" >&2
        exit 2
    fi
done

# Never executed: HTTPS client, HTTP servers, SDL window, and
# stdlib.gw, whose std:log line carries a millisecond timestamp
# so its stdout can never match byte for byte between two runs
# (it emits, compiles, and runs; only the timestamp differs).
SKIP="https.gw stdlib.gw stdlib2.gw stdlib3.gw ffi-sdl.gw"

tmp=$(mktemp -d) || exit 2
trap 'rm -rf "$tmp"' EXIT INT TERM

run_timed() {
    timeout -k 2s "${timeout_s}s" "$@" </dev/null
}
is_timeout() {
    [ "$1" -eq 124 ] || [ "$1" -eq 137 ]
}

total=0 pass=0 reject=0 wrong=0 skip=0 agree=0 disagree=0
printf '%-24s %-8s %-9s %s\n' example emitter checker detail
printf '%-24s %-8s %-9s %s\n' ------- ------- ------- ------

for f in examples/*.gw; do
    if [ ! -e "$f" ]; then
        echo "no examples/*.gw found" >&2
        exit 2
    fi
    name=$(basename "$f" .gw)
    total=$((total + 1))
    detail=""

    # Checker agreement: static only, runs for skipped files too.
    run_timed ./gw check "$f" >"$tmp/check.out" 2>&1
    rust_rc=$?
    run_timed ./gw run selfhost/checker.gw -- "$f" >"$tmp/checker.out" 2>&1
    checker_rc=$?
    if is_timeout "$rust_rc" || is_timeout "$checker_rc"; then
        checker=disagree
        detail="checker-timeout (gw check rc=$rust_rc, checker.gw rc=$checker_rc)"
    elif [ "$rust_rc" -eq 0 ] && [ "$checker_rc" -eq 0 ] && grep -qx 'ok' "$tmp/checker.out"; then
        checker=agree
    elif [ "$rust_rc" -ne 0 ] && [ "$checker_rc" -ne 0 ]; then
        checker=agree
    else
        checker=disagree
        detail="checker-mismatch (gw check rc=$rust_rc, checker.gw rc=$checker_rc)"
    fi
    if [ "$checker" = agree ]; then
        agree=$((agree + 1))
    else
        disagree=$((disagree + 1))
    fi

    # Emitter verdict.
    case " $SKIP " in
        *" $name.gw "*)
            emitter=skip
            skip=$((skip + 1))
            detail="skipped: network/server/SDL example, not executed${detail:+; $detail}"
            ;;
        *)
            run_timed ./gw run selfhost/emit.gw -- "$f" >"$tmp/$name.c" 2>"$tmp/$name.emit.err"
            emit_rc=$?
            if is_timeout "$emit_rc"; then
                emitter=wrong
                detail="emit-timeout${detail:+; $detail}"
            elif [ "$emit_rc" -ne 0 ]; then
                if grep -qF 'error: emit subset:' "$tmp/$name.c" "$tmp/$name.emit.err"; then
                    emitter=reject
                    reason=$(grep -hF 'error: emit subset:' "$tmp/$name.c" "$tmp/$name.emit.err" | head -n 1 | sed 's/^.*error: emit subset: //')
                    detail="$reason${detail:+; $detail}"
                else
                    emitter=wrong
                    detail="emit-failed rc=$emit_rc without subset marker${detail:+; $detail}"
                fi
            else
                link_flags=$(sed -n 's|^/\* gw-link: \([A-Za-z0-9_+.-]*\) \*/$|-l\1|p' "$tmp/$name.c" | sort -u)
                run_timed cc -o "$tmp/$name.bin" "$tmp/$name.c" -lm $link_flags 2>"$tmp/$name.cc.err"
                cc_rc=$?
                if [ "$cc_rc" -ne 0 ]; then
                    emitter=wrong
                    if is_timeout "$cc_rc"; then
                        detail="cc-timeout${detail:+; $detail}"
                    else
                        detail="cc-failed rc=$cc_rc${detail:+; $detail}"
                    fi
                else
                mkdir -p "$tmp/$name.ref" "$tmp/$name.bin.dir"
                for guide in guide.gw guide-mini.gw; do
                    if [ -f "$guide" ]; then
                        cp "$guide" "$tmp/$name.ref/$guide"
                        cp "$guide" "$tmp/$name.bin.dir/$guide"
                    fi
                done
                (cd "$tmp/$name.bin.dir" && run_timed "$tmp/$name.bin") >"$tmp/$name.got" 2>"$tmp/$name.got.err"
                bin_rc=$?
                if is_timeout "$bin_rc"; then
                    emitter=wrong
                    detail="binary-timeout${detail:+; $detail}"
                elif [ "$bin_rc" -ne 0 ]; then
                    emitter=wrong
                    detail="binary-exit rc=$bin_rc${detail:+; $detail}"
                else
                    (cd "$tmp/$name.ref" && run_timed "$root/gw" run "$root/$f") >"$tmp/$name.want" 2>"$tmp/$name.want.err"
                    ref_rc=$?
                    if is_timeout "$ref_rc"; then
                        emitter=wrong
                        detail="reference-timeout${detail:+; $detail}"
                    elif [ "$ref_rc" -ne 0 ]; then
                        emitter=wrong
                        detail="reference-exit rc=$ref_rc${detail:+; $detail}"
                    elif [ "$name" = gc ] && \
                        awk 'NR <= 5 { gsub(/[0-9]+/, "N") } { print }' \
                            "$tmp/$name.want" >"$tmp/$name.want.norm" && \
                        awk 'NR <= 5 { gsub(/[0-9]+/, "N") } { print }' \
                            "$tmp/$name.got" >"$tmp/$name.got.norm" && \
                        cmp -s "$tmp/$name.want.norm" "$tmp/$name.got.norm"; then
                        emitter=pass
                        detail="arena numbers normalized${detail:+; $detail}"
                    elif cmp -s "$tmp/$name.want" "$tmp/$name.got"; then
                        emitter=pass
                        detail="-${detail:+; $detail}"
                    else
                        emitter=wrong
                        detail="output-diff${detail:+; $detail}"
                    fi
                fi
                fi
            fi
            case $emitter in
                pass) pass=$((pass + 1)) ;;
                reject) reject=$((reject + 1)) ;;
                wrong) wrong=$((wrong + 1)) ;;
            esac
            ;;
    esac

    detail=$(printf '%s' "$detail" | cut -c 1-72)
    printf '%-24s %-8s %-9s %s\n' "$name.gw" "$emitter" "$checker" "$detail"
done

printf '\n'
echo "examples: $total"
echo "emitter: pass=$pass reject=$reject wrong=$wrong skip=$skip (measured $((total - skip)))"
echo "checker: agree=$agree disagree=$disagree (of $total)"
echo "timeout: ${timeout_s}s per step"

[ "$wrong" -eq 0 ] && [ "$disagree" -eq 0 ]
