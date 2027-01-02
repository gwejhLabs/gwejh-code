#!/bin/sh
# Cross-platform probes for the seed's GC root scan, its
# self-executable path, and its extern asm labels: the
# parts of the emitted
# runtime that used to be Linux-only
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
# execute, not merely parse. A second probe does the same
# for gwejh_gwc_self_exe_path (readlink /proc/self/exe on
# Linux, _NSGetExecutablePath on macOS, GetModuleFileNameA
# on Windows, argv[0] resolution as fallback): gwc spawns
# itself through it, and the Linux-only /proc/self/exe
# literal it replaced does not exist on macOS. The probe
# binary must name itself, once through the platform call
# and once with a bare argv[0] searched on PATH; in the
# simulated apple/win32 modes the platform call is stubbed
# to fail on that second run, so the argv[0] fallback is
# what proves itself there (on Linux the primary call
# cannot be made to fail, so that run re-proves it). A
# third probe extracts every gw_ffi_<name> extern
# prototype: Mach-O prefixes C symbols with an underscore,
# so each __asm__ label must carry "_<name>" under
# __APPLE__ and the bare "<name>" elsewhere; a bare label
# alone is the undefined-fclose link failure that kept
# the seed-macos leg red.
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
# and is not made here. The full seed build on Windows is
# proven separately by check-windows-emit.sh under Wine
# (stages 1-4, dynamic loading included).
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
[ "$mode" = win32 ] && [ "$native" = 1 ] && defs="-DGW_PROBE_WIN_NATIVE=1"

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
    # The GC block calls gw_fail on out-of-memory; in the
    # full seed that helper is defined in the runtime header
    # above the extracted block, so the probe prologue must
    # provide it (same signature, fail-loud) or every mode
    # fails to link with an undefined gw_fail.
    cat <<'EOF'
static void gw_fail(long long loc, const char *error) {
    fprintf(stderr, "probe FAIL: gw_fail(%lld, %s)\n",
            loc, error);
    exit(1);
}
EOF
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
# Self-executable probe: the gwc-self-exe block verbatim
# from the seed, same prologue discipline as above.
awk '/^\/\* gwc-self-exe: begin/{on=1} on{print}
     /^\/\* gwc-self-exe: end/{if (on) exit}' \
    "$work/seed.c" > "$work/self-exe-block.c"
for needle in gwejh_gwc_self_exe_path _NSGetExecutablePath \
        GetModuleFileNameA /proc/self/exe; do
    grep -q "$needle" "$work/self-exe-block.c" || {
        echo "check-seed-xplat FAIL: seed self-exe block" \
             "lacks $needle" >&2
        echo "  (seed stale for the emitter? refresh it)" >&2
        exit 1
    }
done
{
    echo '#define _GNU_SOURCE'
    if [ "$mode" = apple ]; then
        echo '#define _DARWIN_C_SOURCE 1'
    fi
    echo '#include <stdio.h>'
    echo '#include <stdlib.h>'
    echo '#include <string.h>'
    echo '#include <stdint.h>'
    echo '#include <unistd.h>'
    echo '#include <limits.h>'
    if [ "$mode" = win32 ] && [ "$native" = 1 ]; then
        echo '#ifndef WIN32_LEAN_AND_MEAN'
        echo '#define WIN32_LEAN_AND_MEAN'
        echo '#endif'
        echo '#include <windows.h>'
    elif [ "$mode" = win32 ]; then
        cat <<'EOF'
/* Simulated Win32 API, real signature. The stub returns
   the probe's own path, or fails when the argv[0] run
   asks it to, so the fallback resolves instead. */
typedef unsigned long DWORD;
DWORD GetModuleFileNameA(void *mod, char *buf, DWORD size);
EOF
    fi
    echo 'static int gw_argc = 0;'
    echo 'static char **gw_argv = NULL;'
    echo 'static const char *gw_fake_exe;'
    # The self-exe block canonicalises through gw_realpath,
    # the emitted runtime's shim (stage 1); the probe
    # prologue stands in: the Windows spelling on a native
    # Windows host, the host realpath everywhere else
    # (including the simulated branches, which run here).
    if [ "$mode" = win32 ] && [ "$native" = 1 ]; then
        cat <<'EOF'
static char *gw_realpath(const char *path, char *buf) {
    if (!_fullpath(buf, path, 4096)) return NULL;
    DWORD attrs = GetFileAttributesA(buf);
    if (attrs == INVALID_FILE_ATTRIBUTES ||
        (attrs & FILE_ATTRIBUTE_DIRECTORY)) return NULL;
    return buf;
}
EOF
    else
        echo 'static char *gw_realpath(const char *path, char *buf) {'
        echo '    return realpath(path, buf);'
        echo '}'
    fi
    cat "$work/self-exe-block.c"
    if [ "$mode" = apple ] && [ "$native" = 0 ]; then
        cat <<'EOF'
/* Simulated macOS API, real signature and failure shape:
   -1 with the needed size when the buffer is too small,
   -1 outright when the argv[0] run asks it to fail. */
int _NSGetExecutablePath(char *buf, uint32_t *size) {
    size_t need;
    if (getenv("GW_PROBE_FAIL_PRIMARY")) return -1;
    need = strlen(gw_fake_exe) + 1;
    if (*size < need) { *size = (uint32_t)need; return -1; }
    memcpy(buf, gw_fake_exe, need);
    return 0;
}
EOF
    fi
    if [ "$mode" = win32 ] && [ "$native" = 0 ]; then
        cat <<'EOF'
DWORD GetModuleFileNameA(void *mod, char *buf, DWORD size) {
    size_t need;
    (void)mod;
    if (getenv("GW_PROBE_FAIL_PRIMARY")) return 0;
    need = strlen(gw_fake_exe) + 1;
    if (size < need) return size;
    memcpy(buf, gw_fake_exe, need);
    return (DWORD)(need - 1);
}
EOF
    fi
    cat <<'EOF'
static char *gw_argv_storage[2];
int main(int argc, char **argv) {
    char want[4096];
    const char *got;
#ifdef GW_PROBE_WIN_NATIVE
    if (!gw_realpath(argv[0], want)) return 2;
#else
    if (!realpath(argv[0], want)) return 2;
#endif
    gw_fake_exe = want;
    if (getenv("GW_PROBE_ARGV0")) {
        /* Bare argv[0], found only through PATH, with the
           platform call stubbed to fail where it is a
           stub: the argv[0] fallback must resolve it. */
        char dir[4096];
        char *slash;
        strcpy(dir, want);
        /* Native Windows paths separate with a backslash;
           realpath there returns that form, so the bare-name
           run must split on whichever separator comes last. */
        slash = strrchr(dir, '/');
        {
            char *back = strrchr(dir, '\\');
            if (back && (!slash || back > slash)) slash = back;
        }
        if (!slash) return 2;
        *slash = 0;
#ifdef GW_PROBE_WIN_NATIVE
        _putenv_s("PATH", dir);
        _putenv_s("GW_PROBE_FAIL_PRIMARY", "1");
#else
        setenv("PATH", dir, 1);
        setenv("GW_PROBE_FAIL_PRIMARY", "1", 1);
#endif
        gw_argv_storage[0] = slash + 1;
        gw_argv_storage[1] = NULL;
        gw_argc = 1;
        gw_argv = gw_argv_storage;
    } else {
        gw_argc = argc;
        gw_argv = argv;
    }
    got = gwejh_gwc_self_exe_path();
    if (strcmp(got, want) != 0) {
        fprintf(stderr,
                "probe FAIL: self-exe '%s', want '%s'\n",
                got, want);
        return 1;
    }
    printf("seed-self-exe probe ok\n");
    return 0;
}
EOF
} > "$work/self-exe-probe.c"
exe2="$work/self-exe-probe"
case $host in
    MINGW*|MSYS*|CYGWIN*) exe2="$work/self-exe-probe.exe" ;;
esac
# $defs is intentionally word-split (empty or one -D flag).
# shellcheck disable=SC2086
run_bounded "$cc" $defs -O1 -w -o "$exe2" \
    "$work/self-exe-probe.c"
got=$(run_bounded "$exe2")
[ "$got" = "seed-self-exe probe ok" ] || {
    echo "check-seed-xplat FAIL: self-exe probe printed" \
         "'$got'" >&2
    exit 1
}
got=$(GW_PROBE_ARGV0=1 run_bounded "$exe2")
[ "$got" = "seed-self-exe probe ok" ] || {
    echo "check-seed-xplat FAIL: self-exe argv0 probe" \
         "printed '$got'" >&2
    exit 1
}
if [ "$native" = 1 ]; then
    echo "check-seed-xplat ok: $mode self-exe branch" \
         "compiled and ran natively ($host, $cc);" \
         "probe named itself, argv0 run included"
else
    echo "check-seed-xplat ok: $mode self-exe branch" \
         "compiled and ran simulated on $host ($cc, stub" \
         "APIs, argv0 fallback proven); not a native" \
         "$mode toolchain proof"
fi

# Extern asm-label probe: every gw_ffi_<name> prototype in
# the seed reaches its symbol through an __asm__ label, and
# Mach-O prefixes C symbols with an underscore, so each
# declaration must carry the "_<name>" spelling under
# __APPLE__ and the bare "<name>" elsewhere. A bare label
# alone links on ELF and fails on macOS with undefined
# fclose/fopen/... -- the seed-macos CI failure this probe
# exists to catch on any host, before a macOS runner does.
# The declarations are extracted verbatim, the pairing is
# validated textually (an unguarded label, a mismatched
# pair, or no declarations at all fails), and a main that
# takes every declared address forces the link to resolve
# each label: natively where the host matches the mode
# (real libSystem on macOS, glibc on Linux), compile-only
# in the simulated modes, where the forced branch's labels
# name symbols the host libc does not export.
awk '
    /^#if defined\(__APPLE__\)$/ { inblock = 1; buf = $0 "\n"; ffi = 0; next }
    inblock {
        buf = buf $0 "\n"
        if ($0 ~ /gw_ffi_[A-Za-z0-9_]+\(/ && $0 ~ /__asm__\(/) ffi = 1
        if ($0 == "#endif") {
            if (ffi) printf "%s", buf
            inblock = 0; buf = ""
        }
        next
    }
    /gw_ffi_[A-Za-z0-9_]+\(/ && /__asm__\(/ {
        print "UNGUARDED " $0 > "/dev/stderr"; bad = 1
    }
    END { exit bad }
' "$work/seed.c" > "$work/extern-decls.c" || {
    echo "check-seed-xplat FAIL: seed has an extern asm" >&2
    echo "  label without the __APPLE__ underscore spelling" >&2
    echo "  (Mach-O symbols are _-prefixed; refresh the seed" >&2
    echo "  from an emitter that guards the label)" >&2
    exit 1
}
# Pairing: each block is exactly
#   #if defined(__APPLE__)
#   extern ... gw_ffi_<name>(...) __asm__("_<name>");
#   #else
#   extern ... gw_ffi_<name>(...) __asm__("<name>");
#   #endif
# with both declaration lines identical but for the label.
awk '
    /^#if defined\(__APPLE__\)$/ { state = 1; next }
    state == 1 {
        apple = $0
        if ($0 !~ /__asm__\("_[A-Za-z0-9_]+"\)/) bad = 1
        state = 2; next
    }
    state == 2 { if ($0 != "#else") bad = 1; state = 3; next }
    state == 3 {
        bare = $0
        sub(/__asm__\("_/, "__asm__(\"", apple)
        if (apple != bare) bad = 1
        if ($0 !~ /__asm__\("[A-Za-z0-9_]+"\)/) bad = 1
        # The label must be the gw_ffi_ suffix itself.
        name = $0
        sub(/.*gw_ffi_/, "", name); sub(/\(.*/, "", name)
        label = $0
        sub(/.*__asm__\("/, "", label); sub(/".*/, "", label)
        if (name != label) bad = 1
        count++
        print name
        state = 4; next
    }
    state == 4 { if ($0 != "#endif") bad = 1; state = 0; next }
    { bad = 1 }
    END {
        if (bad || state != 0 || count == 0) exit 1
    }
' "$work/extern-decls.c" > "$work/extern-names.txt" || {
    echo "check-seed-xplat FAIL: seed extern asm labels" >&2
    echo "  are not paired _<name>/<name> declarations" >&2
    echo "  (seed stale for the emitter? refresh it)" >&2
    exit 1
}
{
    echo '#define _GNU_SOURCE'
    if [ "$mode" = apple ]; then
        echo '#define _DARWIN_C_SOURCE 1'
    fi
    echo '#include <stdio.h>'
    echo '#include <stdlib.h>'
    echo '#include <string.h>'
    echo '#include <stdint.h>'
    cat "$work/extern-decls.c"
    # One declared symbol is the runtime's own
    # (gwejh_gwc_self_exe_path, defined in the seed's
    # runtime block, not libc); the probe defines it so
    # the link resolves every label, and the definition's
    # own symbol spelling is what the label must match --
    # "_gwejh_gwc_self_exe_path" on Mach-O, bare on ELF.
    echo 'const char *gwejh_gwc_self_exe_path(void) { return ""; }'
    echo 'static void *gw_extern_addrs[] = {'
    while IFS= read -r gw_name; do
        echo "    (void *)gw_ffi_$gw_name,"
    done < "$work/extern-names.txt"
    echo '};'
    cat <<'EOF'
int main(void) {
    size_t i;
    for (i = 0; i < sizeof gw_extern_addrs /
             sizeof gw_extern_addrs[0]; i++) {
        if (!gw_extern_addrs[i]) return 1;
    }
    printf("seed-extern-label probe ok\n");
    return 0;
}
EOF
} > "$work/extern-probe.c"
gw_extern_count=$(wc -l < "$work/extern-names.txt" | tr -d ' ')
if [ "$native" = 1 ]; then
    exe3="$work/extern-probe"
    case $host in
        MINGW*|MSYS*|CYGWIN*) exe3="$work/extern-probe.exe" ;;
    esac
    # $defs is intentionally word-split (empty when native).
    # shellcheck disable=SC2086
    run_bounded "$cc" $defs -O1 -w -o "$exe3" \
        "$work/extern-probe.c"
    got=$(run_bounded "$exe3")
    [ "$got" = "seed-extern-label probe ok" ] || {
        echo "check-seed-xplat FAIL: extern-label probe" >&2
        echo "  printed '$got'" >&2
        exit 1
    }
    echo "check-seed-xplat ok: $mode extern asm labels" \
         "($gw_extern_count declarations) linked and ran" \
         "natively ($host, $cc)"
else
    # Simulated: the forced branch labels symbols this
    # host does not export (_fclose on ELF, say), so the
    # proof here is the pairing above plus a compile of
    # the extracted declarations under the forced macro;
    # the native link is the matching runner's job.
    # shellcheck disable=SC2086
    run_bounded "$cc" $defs -O1 -w -c \
        -o "$work/extern-probe.o" "$work/extern-probe.c"
    echo "check-seed-xplat ok: $mode extern asm labels" \
         "($gw_extern_count declarations) paired and" \
         "compiled simulated on $host ($cc); native link" \
         "not proven here"
fi
