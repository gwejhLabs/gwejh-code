#!/bin/sh
# Inventory of the POSIX surface that still blocks a native
# Windows (MinGW/MSVC) seed build, counted from the checked-in
# seed C itself. This is a measuring tool, not a build claim:
# it passes while the blockers exist, and the counts shrink as
# the emitted runtime is ported behind _WIN32 guards. CI runs
# it in the seed-windows job so every run logs exactly what a
# Windows port still has to replace; seed-build.sh refuses
# native Windows early and points here.
#
# What is already guarded for Windows is asserted, not just
# counted: the _WIN32 GC root scan
# (GetCurrentThreadStackLimits + writable PE sections) and the
# windows.h include must be present in the seed, or the seed
# is stale for the emitter. That branch is compiled and run
# by selfhost/check-seed-xplat.sh win32.
#
# Usage: sh selfhost/check-seed-windows-inventory.sh
# Needs gzip or python3 to decompress the seed; no cc, no
# Rust, no network. Counts are call/include sites in the
# emitted C, so a helper used once counts once however often
# programs call it at runtime.
set -eu
cd "$(dirname "$0")/.."

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-seed-wininv.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

seed_gz=selfhost/seed/gwc-seed.c.gz
[ -f "$seed_gz" ] || {
    echo "seed-windows-inventory FAIL: seed missing: $seed_gz" >&2
    exit 1
}
if command -v gzip > /dev/null 2>&1; then
    gzip -dc "$seed_gz" > "$work/seed.c"
elif command -v python3 > /dev/null 2>&1; then
    python3 -c \
        'import gzip, shutil, sys; shutil.copyfileobj(gzip.open(sys.argv[1], "rb"), open(sys.argv[2], "wb"))' \
        "$seed_gz" "$work/seed.c"
else
    echo "seed-windows-inventory FAIL: need gzip or python3" >&2
    exit 1
fi

for needle in GetCurrentThreadStackLimits windows.h \
        pthread_get_stackaddr_np getsectdata; do
    grep -q "$needle" "$work/seed.c" || {
        echo "seed-windows-inventory FAIL: seed lacks $needle" >&2
        echo "  (seed stale for the emitter? refresh it)" >&2
        exit 1
    }
done
echo "guarded branches present: _WIN32 GC root scan," \
     "windows.h include, __APPLE__ GC root scan"

count() {
    # Fixed-string occurrences; grep exits 1 on zero matches,
    # which is a fine count here, not an error.
    grep -o -F "$1" "$work/seed.c" | wc -l | tr -d ' '
}

echo "POSIX blockers in the seed C (sites, not runtime calls):"
total=0
for spec in \
    'fork(:process fork' \
    'execvp(:process exec' \
    'waitpid(:process wait' \
    'poll(:poll readiness' \
    'dlopen(:dynamic loading' \
    'dlsym(:dynamic symbols' \
    'socket(:BSD sockets' \
    'setsockopt(:socket options' \
    'fcntl(:fd flags' \
    'pipe(:pipes' \
    'kill(:signals to processes' \
    'sigaction(:signal handlers' \
    '#include <unistd.h>:unistd header' \
    '#include <poll.h>:poll header' \
    '#include <dlfcn.h>:dlfcn header' \
    '#include <sys/wait.h>:sys/wait header' \
    '#include <sys/socket.h>:sys/socket header' \
    '#include <arpa/inet.h>:arpa/inet header' \
    '#include <netdb.h>:netdb header' \
    'pthread_create(:pthreads (winpthreads on MinGW)'
do
    token=${spec%%:*}
    label=${spec#*:}
    n=$(count "$token")
    total=$((total + n))
    printf '  %-44s %s\n' "$label" "$n"
done
echo "seed-windows-inventory ok: $total POSIX sites counted;" \
     "a native Windows seed build stays blocked until the" \
     "emitted runtime ports them behind _WIN32 guards" \
     "(frontend-only on Windows until then)"
