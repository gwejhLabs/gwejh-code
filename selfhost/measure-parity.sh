#!/bin/sh
# Measure self-hosting parity over examples/*.gw. Read-only report:
# it never edits the tree, and scratch files live in a temp dir.
#
# For every example it records two verdicts:
#
#   emitter  pass    emit.gw produced C, cc built it, and the
#                    binary's stdout matches `gw run`
#   reject  emit.gw refused with "error: emit subset: ..."
#   wrong   anything else: emit failed without that
#           marker, cc failed, the binary failed, the
#           reference run failed, or stdout differed
#   skip    a local fixture is unavailable on this machine
#           (see below); the example is not executed
#   checker  agree / disagree between `gw check` and checker.gw
#            on accept vs reject; an accept must print exactly
#            "ok", and a timeout counts as disagree, not agree.
#
# Every example is executed, including the ones that used to be
# skipped, through local fixtures only -- no external network:
#
#   https.gw    a throwaway CA and localhost certificate are
#               generated with openssl in the scratch dir, a
#               local TLS server (parity-https-server.py)
#               serves a fixed page on 127.0.0.1, and both runs
#               use a scratch copy of the example with only the
#               URL rewritten to https://localhost:PORT/ plus
#               SSL_CERT_FILE pointing at the fixture CA, so
#               certificate and hostname verification stay on.
#               Needs openssl and python3 with ssl; without
#               them the row is skip, not pass.
#   stdlib.gw   the std:log line carries a millisecond
#               timestamp, so the leading digits on log lines
#               are normalized before comparing; every other
#               byte must match.
#   stdlib2.gw  both serve HTTP on 127.0.0.1 (fixed ports in
#   stdlib3.gw  the examples) and fetch from themselves; the
#               runs are sequential, so the port is free again
#               for the second run.
#   ffi-sdl.gw  SDL_VIDEODRIVER=dummy (and the audio dummy) for
#               both runs, and the cc link gets a scratch
#               lib dir whose libSDL2.so symlink points at the
#               versioned runtime library when the -dev
#               symlink is absent. Without any SDL2 runtime
#               library the row is skip, not pass.
#
# One older exception stays: gc.gw prints arena byte counts and
# gc_stats numbers, which are implementation-defined (the
# native arena and the emitted mark-sweep heap account
# differently), so for gc.gw only, digits on the first five
# lines are normalized before comparing; the labels and the
# final saved-chain total line must still match exactly.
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

tmp=$(mktemp -d) || exit 2
server_pid=""
cleanup() {
    if [ -n "$server_pid" ]; then
        kill "$server_pid" 2>/dev/null
        wait "$server_pid" 2>/dev/null
        server_pid=""
    fi
    rm -rf "$tmp"
}
trap cleanup EXIT INT TERM

run_timed() {
    timeout -k 2s "${timeout_s}s" "$@" </dev/null
}
is_timeout() {
    [ "$1" -eq 124 ] || [ "$1" -eq 137 ]
}

# Scratch link dir: a lib<name>.so symlink to the versioned
# (libSDL2-2.0.so.0 is the SDL2 runtime name, hence the
# second glob below)
# runtime library for each library an example may link, so cc
# works on machines without the -dev symlink (the binary still
# records the library's own SONAME). Harmless when unused.
mkdir -p "$tmp/lib"
for lib in SDL2 ssl crypto sqlite3; do
    for dir in /usr/lib/x86_64-linux-gnu /lib/x86_64-linux-gnu \
            /usr/local/lib /usr/lib64 /usr/lib /lib; do
        for cand in "$dir/lib$lib.so".* "$dir/lib$lib"-*.so.*; do
            if [ -e "$cand" ]; then
                ln -sf "$cand" "$tmp/lib/lib$lib.so"
                break 2
            fi
        done
    done
done

# HTTPS fixture certificate, generated once per measurement.
# https_fixture is "ready", "missing" (no openssl/python3-ssl),
# or "failed" (generation error, reported as wrong).
https_fixture=missing
if command -v openssl >/dev/null 2>&1 && \
        command -v python3 >/dev/null 2>&1 && \
        python3 -c 'import ssl' >/dev/null 2>&1; then
    mkdir -p "$tmp/https"
    if (cd "$tmp/https" && \
            timeout -k 2s 30s openssl req -x509 -newkey rsa:2048 \
                -keyout ca.key -out ca.pem -days 2 -nodes \
                -subj "/CN=Gwejh Parity CA" \
                -addext basicConstraints=critical,CA:TRUE \
                -addext keyUsage=critical,keyCertSign,cRLSign \
                >/dev/null 2>&1 && \
            timeout -k 2s 30s openssl req -newkey rsa:2048 \
                -keyout srv.key -out srv.csr -nodes \
                -subj "/CN=localhost" >/dev/null 2>&1 && \
            printf 'subjectAltName=DNS:localhost,IP:127.0.0.1\n' \
                >ext.cnf && \
            timeout -k 2s 30s openssl x509 -req -in srv.csr \
                -CA ca.pem -CAkey ca.key -CAcreateserial \
                -out srv.pem -days 2 -extfile ext.cnf \
                >/dev/null 2>&1); then
        https_fixture=ready
    else
        https_fixture=failed
    fi
fi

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
    src="$root/$f"
    extra_env=""
    extra_args=""
    note="-"
    fixture_skip=""

    case $name in
        https)
            note="local TLS fixture"
            if [ "$https_fixture" = missing ]; then
                fixture_skip="skipped: openssl/python3-ssl fixture unavailable"
            elif [ "$https_fixture" = failed ]; then
                fixture_skip="https-fixture-failed"
            else
                rm -f "$tmp/https/port"
                server_timeout=$((timeout_s * 8 + 60))
                timeout -k 2s "${server_timeout}s" python3 \
                    "$root/selfhost/parity-https-server.py" \
                    "$tmp/https/srv.pem" "$tmp/https/srv.key" \
                    "$tmp/https/port" 2 "$server_timeout" \
                    >"$tmp/https/server.log" 2>&1 &
                server_pid=$!
                tries=0
                while [ ! -f "$tmp/https/port" ] && \
                        [ "$tries" -lt 40 ]; do
                    sleep 0.25
                    tries=$((tries + 1))
                done
                if [ -f "$tmp/https/port" ]; then
                    port=$(cat "$tmp/https/port")
                    sed "s|https://example.com/|https://localhost:$port/|" \
                        "$f" >"$tmp/https/https-local.gw"
                    if grep -q "https://localhost:$port/" \
                            "$tmp/https/https-local.gw"; then
                        src="$tmp/https/https-local.gw"
                        extra_env="SSL_CERT_FILE=$tmp/https/ca.pem"
                    else
                        fixture_skip="https-fixture-failed: URL rewrite"
                    fi
                else
                    fixture_skip="https-fixture-failed: server start"
                fi
            fi
            ;;
        stdlib)
            note="log timestamp normalized"
            ;;
        stdlib2|stdlib3)
            note="localhost server"
            ;;
        ffi-sdl)
            note="dummy SDL driver"
            extra_env="SDL_VIDEODRIVER=dummy SDL_AUDIODRIVER=dummy"
            if [ ! -e "$tmp/lib/libSDL2.so" ] && \
                    ! ls /usr/lib/libSDL2.so /usr/local/lib/libSDL2.so \
                        >/dev/null 2>&1; then
                fixture_skip="skipped: no SDL2 runtime library"
            fi
            ;;
        gc)
            note="arena numbers normalized"
            ;;
        agent-report)
            note="fixture report file"
            extra_args="report.txt"
            ;;
        agent-file-check)
            note="fixture files"
            extra_args="txt a.txt b.md"
            ;;
        agent-text-transform)
            note="fixture input file"
            extra_args="in.txt out.txt FROM TO"
            ;;
    esac

    # Checker agreement: static only, on the original example.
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
    if [ -n "$fixture_skip" ]; then
        case $fixture_skip in
            skipped:*)
                emitter=skip
                skip=$((skip + 1))
                ;;
            *)
                emitter=wrong
                wrong=$((wrong + 1))
                ;;
        esac
        detail="$fixture_skip${detail:+; $detail}"
    else
        run_timed ./gw run selfhost/emit.gw -- "$src" >"$tmp/$name.c" 2>"$tmp/$name.emit.err"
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
            run_timed cc -o "$tmp/$name.bin" "$tmp/$name.c" -lm -L"$tmp/lib" $link_flags 2>"$tmp/$name.cc.err"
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
                for d in "$tmp/$name.ref" "$tmp/$name.bin.dir"; do
                    printf 'alpha=1\nbeta=2\nalpha=3\n' >"$d/report.txt"
                    printf 'a\n' >"$d/a.txt"
                    printf 'b\n' >"$d/b.md"
                    printf 'FROM here\n' >"$d/in.txt"
                done
                for guide in guide.gw guide-mini.gw; do
                    if [ -f "$guide" ]; then
                        cp "$guide" "$tmp/$name.ref/$guide"
                        cp "$guide" "$tmp/$name.bin.dir/$guide"
                    fi
                done
                # extra_env is a fixed fixture assignment list
                # built above; word splitting is intended.
                (cd "$tmp/$name.bin.dir" && env $extra_env timeout -k 2s "${timeout_s}s" "$tmp/$name.bin" $extra_args </dev/null) >"$tmp/$name.got" 2>"$tmp/$name.got.err"
                bin_rc=$?
                if is_timeout "$bin_rc"; then
                    emitter=wrong
                    detail="binary-timeout${detail:+; $detail}"
                elif [ "$bin_rc" -ne 0 ]; then
                    emitter=wrong
                    detail="binary-exit rc=$bin_rc${detail:+; $detail}"
                else
                    (cd "$tmp/$name.ref" && env $extra_env timeout -k 2s "${timeout_s}s" "$root/gw" run "$src" -- $extra_args </dev/null) >"$tmp/$name.want" 2>"$tmp/$name.want.err"
                    ref_rc=$?
                    if is_timeout "$ref_rc"; then
                        emitter=wrong
                        detail="reference-timeout${detail:+; $detail}"
                    elif [ "$ref_rc" -ne 0 ]; then
                        emitter=wrong
                        detail="reference-exit rc=$ref_rc${detail:+; $detail}"
                    else
                        if [ "$name" = gc ]; then
                            awk 'NR <= 5 { gsub(/[0-9]+/, "N") } { print }' \
                                "$tmp/$name.want" >"$tmp/$name.want.norm"
                            awk 'NR <= 5 { gsub(/[0-9]+/, "N") } { print }' \
                                "$tmp/$name.got" >"$tmp/$name.got.norm"
                        elif [ "$name" = stdlib ]; then
                            sed -E 's/^[0-9]+ (INFO|WARN|ERROR|DEBUG) /TS \1 /' \
                                "$tmp/$name.want" >"$tmp/$name.want.norm"
                            sed -E 's/^[0-9]+ (INFO|WARN|ERROR|DEBUG) /TS \1 /' \
                                "$tmp/$name.got" >"$tmp/$name.got.norm"
                        else
                            cp "$tmp/$name.want" "$tmp/$name.want.norm"
                            cp "$tmp/$name.got" "$tmp/$name.got.norm"
                        fi
                        if cmp -s "$tmp/$name.want.norm" "$tmp/$name.got.norm"; then
                            emitter=pass
                            detail="$note${detail:+; $detail}"
                        else
                            emitter=wrong
                            detail="output-diff${detail:+; $detail}"
                        fi
                    fi
                fi
            fi
        fi
        case $emitter in
            pass) pass=$((pass + 1)) ;;
            reject) reject=$((reject + 1)) ;;
            wrong) wrong=$((wrong + 1)) ;;
        esac
    fi

    if [ -n "$server_pid" ]; then
        kill "$server_pid" 2>/dev/null
        wait "$server_pid" 2>/dev/null
        server_pid=""
    fi

    detail=$(printf '%s' "$detail" | cut -c 1-72)
    printf '%-24s %-8s %-9s %s\n' "$name.gw" "$emitter" "$checker" "$detail"
done

printf '\n'
echo "examples: $total"
echo "emitter: pass=$pass reject=$reject wrong=$wrong skip=$skip (measured $((total - skip)))"
echo "checker: agree=$agree disagree=$disagree (of $total)"
echo "timeout: ${timeout_s}s per step"

[ "$wrong" -eq 0 ] && [ "$disagree" -eq 0 ]
