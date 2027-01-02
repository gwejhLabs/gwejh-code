#!/bin/sh
# Manual C-header bindgen sweep over the host's system
# headers. Not part of check-tools.sh: /usr/include varies
# by machine, so this is a coverage probe, not a parity
# gate with fixed expectations. For each header it runs
# `gw bindgen` and `gwc bindgen` in leaf mode and with
# --include-system, requires byte-identical output, and
# requires the generated wrapper to pass `gw check --lib`.
# Counts are printed per header and mode.
#
# Usage: sh selfhost/sweep-headers.sh [HEADER ...]
#   GW=./gw GWC=./gwc   binaries (default ./gw, ./gwc)
#   SWEEP_TIMEOUT_S=60  per-command timeout
# Headers are names like stdio.h or sys/stat.h; with no
# arguments a built-in list is swept. A header that does
# not resolve on this host is reported as missing, not
# failed. Exit status is non-zero on any mismatch, check
# failure, or command failure.
set -u
cd "$(dirname "$0")/.."

GW=${GW:-./gw}
GWC=${GWC:-./gwc}
timeout_s=${SWEEP_TIMEOUT_S:-60}
work=$(mktemp -d "${TMPDIR:-/tmp}/gw-sweep.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

[ -x "$GW" ] || { echo "sweep: $GW missing/not executable" >&2; exit 1; }
[ -x "$GWC" ] || { echo "sweep: $GWC missing/not executable" >&2; exit 1; }

headers="$*"
if [ -z "$headers" ]; then
    headers="assert.h ctype.h dirent.h elf.h errno.h fcntl.h
        float.h limits.h link.h locale.h math.h pthread.h
        setjmp.h signal.h stdarg.h stdbool.h stddef.h
        stdint.h stdio.h stdlib.h string.h strings.h
        time.h unistd.h wchar.h wctype.h complex.h tgmath.h
        sys/stat.h sys/types.h sys/wait.h sys/socket.h
        sys/time.h netdb.h dlfcn.h poll.h regex.h glob.h
        iconv.h inttypes.h libgen.h spawn.h termios.h
        utime.h grp.h pwd.h shadow.h syslog.h tar.h
        aio.h arpa/inet.h netinet/in.h sys/mman.h
        sys/select.h sys/uio.h sys/un.h semaphore.h mqueue.h"
fi

# Resolve a header name the way --include-system does:
# compiler-internal dirs, /usr/local/include, multiarch,
# /usr/include. Prints the path or nothing.
resolve_header() {
    for triple in x86_64-linux-gnu aarch64-linux-gnu; do
        base="/usr/lib/gcc/$triple"
        if [ -d "$base" ]; then
            for version in $(ls "$base" 2>/dev/null | sort -r); do
                if [ -f "$base/$version/include/$1" ]; then
                    echo "$base/$version/include/$1"
                    return
                fi
            done
        fi
    done
    for dir in /usr/local/include \
        /usr/include/x86_64-linux-gnu \
        /usr/include/aarch64-linux-gnu /usr/include; do
        if [ -f "$dir/$1" ]; then
            echo "$dir/$1"
            return
        fi
    done
}

count_of() {
    # $1 = pattern, $2 = file
    grep -c "$1" "$2" 2>/dev/null || true
}

failures=0
swept=0
missing=0
for header in $headers; do
    path=$(resolve_header "$header")
    if [ -z "$path" ]; then
        echo "$header missing"
        missing=$((missing + 1))
        continue
    fi
    swept=$((swept + 1))
    for mode in leaf system; do
        if [ "$mode" = system ]; then
            set -- --include-system
        else
            set --
        fi
        timeout -k 5 "$timeout_s" nice -n 19 "$GW" bindgen "$@" \
            "$path" > "$work/gw.gw" 2> "$work/gw.err"
        gw_rc=$?
        timeout -k 5 "$timeout_s" nice -n 19 "$GWC" bindgen "$@" \
            "$path" > "$work/gwc.gw" 2> "$work/gwc.err"
        gwc_rc=$?
        status=ok
        if [ "$gw_rc" -ne 0 ] || [ "$gwc_rc" -ne 0 ]; then
            status="FAIL rc gw=$gw_rc gwc=$gwc_rc"
            failures=$((failures + 1))
        elif ! cmp -s "$work/gw.gw" "$work/gwc.gw" \
            || ! cmp -s "$work/gw.err" "$work/gwc.err"; then
            status="FAIL gw/gwc output differs"
            failures=$((failures + 1))
        elif ! timeout -k 5 "$timeout_s" nice -n 19 "$GW" \
            check --lib "$work/gw.gw" > /dev/null 2> "$work/check.err"; then
            status="FAIL gw check --lib: $(head -1 "$work/check.err")"
            failures=$((failures + 1))
        fi
        lines=$(wc -l < "$work/gw.gw" | tr -d ' ')
        externs=$(count_of '^extern ' "$work/gw.gw")
        consts=$(count_of '^const ' "$work/gw.gw")
        records=$(count_of '^record ' "$work/gw.gw")
        accessors=$(count_of '^fn .*_set_\|^fn [A-Za-z_][A-Za-z0-9_]*_[a-z]' "$work/gw.gw")
        skipped=$(count_of '^// skipped:' "$work/gw.gw")
        echo "$header $mode lines=$lines externs=$externs consts=$consts records=$records accessors=$accessors skipped=$skipped $status"
    done
done
echo "sweep: $swept headers, $missing missing, $failures failures"
[ "$failures" -eq 0 ]
