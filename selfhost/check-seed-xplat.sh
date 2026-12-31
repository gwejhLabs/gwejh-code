#!/bin/sh
# Cross-platform probe for the seed's GC root scan: the one
# part of the emitted runtime that used to be Linux-only
# (pthread_getattr_np for the stack extent, __data_start/_end
# for the data segment). The macOS and Windows spellings
# (pthread_get_stackaddr_np + getsectdata, and
# GetCurrentThreadStackLimits + writable PE sections) live
# behind __APPLE__/_WIN32 guards in the emitter
# (selfhost/emit/stmt-async-helpers.gw, gc_runtime), so they
# are inside every emitted program, the seed included.
#
# Usage: sh selfhost/check-seed-xplat.sh [linux|apple|win32]
#        (default: the host platform)
#
# The probe extracts the gc_runtime block verbatim from the
# checked-in seed C, wraps it with the platform prologue the
# emitter's header would provide, compiles and links it with
# $CC (default cc), and runs it: a heap block reachable only
# from a global must survive a collection, so the stack and
# data-segment root scans for that platform branch really
# execute, not merely parse.
#
# On a matching host (macOS for apple, MinGW/MSYS for win32,
# Linux for linux) the real platform headers and APIs are
# used. On any other host the branch is simulated: the
# platform macro is forced and small stubs with the real API
# signatures stand in (a synthetic PE image for win32, a
# synthetic __DATA section for apple), which proves the
# extracted lines compile, link, and scan as written, but
# not that a real macOS/Windows toolchain accepts the whole
# seed. That stronger claim needs the CI runners
# (.github/workflows/ci.yml, seed-macos/seed-windows jobs)
# and is not made here. In particular the rest of the
# emitted runtime is still POSIX (fork, poll, BSD sockets,
# dlopen), so a full seed build on Windows remains blocked
# on that port, not on the GC roots probed here.
set -eu
cd "$(dirname "$0")/.."

mode=${1:-}
if [ -z "$mode" ]; then
    case $(uname -s) in
        Darwin) mode=apple ;;
        MINGW*|MSYS*|CYGWIN*) mode=win32 ;;
        *) mode=linux ;;
    esac
fi
case $mode in
    linux|apple|win32) ;;
    *) echo "check-seed-xplat FAIL: unknown mode '$mode'" >&2; exit 2 ;;
esac

cc=${CC:-cc}
command -v "$cc" > /dev/null 2>&1 || {
    echo "check-seed-xplat FAIL: cc '$cc' not found (set CC)" >&2
    exit 1
}
command -v gzip > /dev/null 2>&1 || {
    echo "check-seed-xplat FAIL: gzip not found" >&2
    exit 1
}

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-seed-xplat.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

nice_cmd=""
if command -v nice > /dev/null 2>&1; then
    nice_cmd="nice -n 10"
fi
run_bounded() {
    # $nice_cmd is intentionally word-split (empty, or the
    # two words nice -n 10); stock macOS has nice but no
    # timeout, a minimal PATH may have neither.
    # shellcheck disable=SC2086
    if command -v timeout > /dev/null 2>&1; then
        timeout -k 5 300 $nice_cmd "$@"
    elif command -v gtimeout > /dev/null 2>&1; then
        gtimeout -k 5 300 $nice_cmd "$@"
    elif [ -n "$nice_cmd" ]; then
        $nice_cmd "$@"
    else
        "$@"
    fi
}

gzip -dc selfhost/seed/gwc-seed.c.gz > "$work/seed.c"
# The gc_runtime block, verbatim: from its opening comment
# to the malloc-redirect macros that end it.
awk '/^\/\* Conservative mark-sweep/{on=1} on{print}
     /^#define free gw_gc_free$/{if (on) exit}' \
    "$work/seed.c" > "$work/gc-block.c"
for needle in gw_gc_set_stack_base pthread_get_stackaddr_np \
        getsectdata GetCurrentThreadStackLimits \
        pthread_getattr_np __data_start; do
    grep -q "$needle" "$work/gc-block.c" || {
        echo "check-seed-xplat FAIL: seed GC block lacks $needle" >&2
        echo "  (seed stale for the emitter? refresh it)" >&2
        exit 1
    }
done

host=$(uname -s)
native=0
defs=""
case $mode:$host in
    linux:Linux) native=1 ;;
    apple:Darwin) native=1 ;;
    win32:MINGW*|win32:MSYS*|win32:CYGWIN*) native=1 ;;
esac
[ "$mode" = apple ] && [ "$native" = 0 ] && defs="-D__APPLE__=1"
[ "$mode" = win32 ] && [ "$native" = 0 ] && defs="-D_WIN32=1"

{
    echo '#define _GNU_SOURCE'
    if [ "$mode" = apple ]; then
        echo '#define _DARWIN_C_SOURCE 1'
    fi
    echo '#include <stdio.h>'
    echo '#include <stdlib.h>'
    echo '#include <string.h>'
    echo '#include <stdint.h>'
    echo '#include <pthread.h>'
    echo '#include <setjmp.h>'
    if [ "$mode" = apple ] && [ "$native" = 1 ]; then
        echo '#include <mach-o/getsect.h>'
    elif [ "$mode" = win32 ] && [ "$native" = 1 ]; then
        echo '#ifndef WIN32_LEAN_AND_MEAN'
        echo '#define WIN32_LEAN_AND_MEAN'
        echo '#endif'
        echo '#include <windows.h>'
    elif [ "$mode" = apple ]; then
        cat <<'EOF'
/* Simulated macOS APIs, real signatures. The stack stub
   returns NULL so the parameter-address fallback stays in
   force; the section stub returns a synthetic __DATA
   section holding one root pointer. */
static void *pthread_get_stackaddr_np(pthread_t t) {
    (void)t;
    return NULL;
}
static void *gw_fake_section[1];
static uint8_t *getsectdata(const char *seg, const char *sect,
                            unsigned long *size) {
    (void)seg;
    if (strcmp(sect, "__bss") != 0) { *size = 0; return NULL; }
    *size = sizeof gw_fake_section;
    return (uint8_t *)gw_fake_section;
}
EOF
    elif [ "$mode" = win32 ]; then
        cat <<'EOF'
/* Simulated Win32 APIs, real signatures and field names.
   GetModuleHandleA returns a synthetic PE image whose one
   writable section holds one root pointer, so the emitted
   PE walk scans it exactly as on Windows. */
typedef uintptr_t ULONG_PTR;
static void GetCurrentThreadStackLimits(ULONG_PTR *lo,
                                        ULONG_PTR *hi) {
    *lo = 0;
    *hi = 0;
}
typedef struct { unsigned short e_magic; char pad[58];
                 int e_lfanew; } IMAGE_DOS_HEADER;
typedef struct { unsigned short Machine;
                 unsigned short NumberOfSections;
                 char pad[16]; unsigned short SizeOfOptionalHeader;
                 unsigned short Characteristics; } GW_FILE_HEADER;
typedef struct { unsigned int Signature;
                 GW_FILE_HEADER FileHeader;
                 char OptionalHeader[240]; } IMAGE_NT_HEADERS;
typedef struct { char Name[8];
                 union { unsigned int PhysicalAddr;
                         unsigned int VirtualSize; } Misc;
                 unsigned int VirtualAddress;
                 char pad[16]; unsigned int Characteristics; }
    IMAGE_SECTION_HEADER;
#define IMAGE_DOS_SIGNATURE 0x5a4d
#define IMAGE_NT_SIGNATURE 0x00004550
#define IMAGE_SCN_MEM_WRITE 0x80000000u
#define IMAGE_FIRST_SECTION(nt) \
    ((IMAGE_SECTION_HEADER *)((char *)&(nt)->OptionalHeader + \
        (nt)->FileHeader.SizeOfOptionalHeader))
static unsigned char gw_fake_pe[4096];
static void *GetModuleHandleA(const char *name) {
    (void)name;
    return gw_fake_pe;
}
static void gw_fake_pe_init(void *root) {
    IMAGE_DOS_HEADER *dos = (IMAGE_DOS_HEADER *)gw_fake_pe;
    IMAGE_NT_HEADERS *nt;
    IMAGE_SECTION_HEADER *sec;
    memset(gw_fake_pe, 0, sizeof gw_fake_pe);
    dos->e_magic = IMAGE_DOS_SIGNATURE;
    dos->e_lfanew = 128;
    nt = (IMAGE_NT_HEADERS *)(gw_fake_pe + 128);
    nt->Signature = IMAGE_NT_SIGNATURE;
    nt->FileHeader.NumberOfSections = 1;
    nt->FileHeader.SizeOfOptionalHeader = 240;
    sec = IMAGE_FIRST_SECTION(nt);
    sec->Misc.VirtualSize = sizeof(void *);
    sec->VirtualAddress = 2048;
    sec->Characteristics = IMAGE_SCN_MEM_WRITE;
    memcpy(gw_fake_pe + 2048, &root, sizeof root);
}
EOF
    fi
    echo 'static char *gw_probe_root;'
    cat "$work/gc-block.c"
    cat <<'EOF'
static void gw_probe_scrub(int depth) {
    volatile char buf[4096];
    memset((void *)buf, 0, sizeof buf);
    if (depth > 0) gw_probe_scrub(depth - 1);
    memset((void *)buf, 0, sizeof buf);
}
int main(int argc, char **argv) {
    (void)argv;
    gw_gc_set_stack_base((void *)&argc);
    gw_probe_root = (char *)malloc(64);
    strcpy(gw_probe_root, "seed-xplat-ok");
EOF
    if [ "$mode" = apple ] && [ "$native" = 0 ]; then
        echo '    gw_fake_section[0] = gw_probe_root;'
    fi
    if [ "$mode" = win32 ] && [ "$native" = 0 ]; then
        echo '    gw_fake_pe_init(gw_probe_root);'
    fi
    cat <<'EOF'
    gw_probe_scrub(8);
    gw_gc_collect();
    if (strcmp(gw_probe_root, "seed-xplat-ok") != 0) {
        fprintf(stderr, "probe FAIL: global root lost\n");
        return 1;
    }
    printf("seed-xplat probe ok\n");
    return 0;
}
EOF
} > "$work/probe.c"

exe="$work/probe"
case $host in
    MINGW*|MSYS*|CYGWIN*) exe="$work/probe.exe" ;;
esac
# -pthread: the GC block calls pthread_self and friends.
# MinGW needs the flag for winpthreads and older glibc for
# libpthread; gcc/clang accept it on every platform probed.
# $defs is intentionally word-split (empty or one -D flag).
# shellcheck disable=SC2086
run_bounded "$cc" $defs -O1 -w -o "$exe" "$work/probe.c" \
    -pthread -lm
got=$(run_bounded "$exe")
[ "$got" = "seed-xplat probe ok" ] || {
    echo "check-seed-xplat FAIL: probe printed '$got'" >&2
    exit 1
}
if [ "$native" = 1 ]; then
    echo "check-seed-xplat ok: $mode branch compiled and ran" \
         "natively ($host, $cc); global root survived collect"
else
    echo "check-seed-xplat ok: $mode branch compiled and ran" \
         "simulated on $host ($cc, stub APIs); not a native" \
         "$mode toolchain proof"
fi
