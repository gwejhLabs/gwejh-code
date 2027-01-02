#!/bin/sh
# Self-hosted tools proof (fmt, local pkg, bindgen, lsp).
#
# Stage 0 is the only Rust step: ./gw runs emit.gw on gwc.gw and
# cc builds the gwc binary under test. ./gw then serves only as
# the expected-output oracle: every case runs the same command
# through gw and through gwc in twin scratch directories and
# compares stdout, stderr, exit code, and the resulting files.
# The LSP session compares every reply with the Rust server,
# initialize capabilities, hover/completion/definition/
# references/rename/document symbols/semantic tokens, and
# parse and type diagnostics (range, code, message) included.
# Diagnostics use single-document semantics on both sides
# (imports not followed), measured over every cases/*.gw
# document below (the count is taken from the corpus
# itself, so new cases need no edit here). Pkg covers local folders, a git source
# (a local file:// repository with a #rev:subdir fragment),
# and the registry (search, add by name, hash mismatch)
# through a file:// GW_REGISTRY index, twin-directory
# compared like the local cases. Bindgen covers WIT to
# .gw stubs, component WAT, and --validate; pkg publish
# covers a fresh local registry (the twin paths in its
# output and index are normalized before comparing),
# republish, immutable versions, and registry errors.
#
# Every command is bounded (timeout + ulimit + nice), like
# check-gwc.sh; bounds via GW_TOOLS_TIMEOUT_S / GW_TOOLS_CPU_S /
# GW_TOOLS_MEM_KB.
set -eu
cd "$(dirname "$0")/.."

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-tools.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

fail() {
    echo "check-tools FAIL: $*" >&2
    exit 1
}

timeout_s=${GW_TOOLS_TIMEOUT_S:-300}
cpu_s=${GW_TOOLS_CPU_S:-290}
mem_kb=${GW_TOOLS_MEM_KB:-8388608}
for v in "$timeout_s" "$cpu_s" "$mem_kb"; do
    case $v in
        ''|*[!0-9]*) fail "GW_TOOLS_* bounds must be positive integers, got '$v'" ;;
    esac
    [ "$v" -gt 0 ] || fail "GW_TOOLS_* bounds must be positive integers, got '$v'"
done

run_bounded() {
    (
        ulimit -v "$mem_kb" 2> /dev/null || true
        ulimit -t "$cpu_s" 2> /dev/null || true
        exec timeout -k 5 "$timeout_s" nice -n 10 "$@"
    )
}

[ -x ./gw ] || fail "./gw missing/not executable in $(pwd)"
command -v cc > /dev/null 2>&1 || fail "cc not found on PATH"
command -v python3 > /dev/null 2>&1 || fail "python3 not found on PATH"

echo "== stage 0: Rust bootstrap emits gwc.gw, cc builds gwc"
run_bounded ./gw run selfhost/emit.gw -- selfhost/gwc.gw \
    > "$work/gwc.c" 2> "$work/gwc.err" \
    || { cat "$work/gwc.err" >&2; fail "emit.gw rejects gwc.gw"; }
run_bounded cc -O1 -o "$work/gwc" "$work/gwc.c" -lm \
    || fail "cc failed to build gwc.c"
GWC="$work/gwc"
GW="$(pwd)/gw"
echo "gwc built ($(wc -c < "$work/gwc.c") bytes of C)"

# run_case DIR BINARY ARGS... : run in DIR, record out/err/rc.
run_case() {
    dir=$1; bin=$2; shift 2
    set +e
    (cd "$dir" && run_bounded "$bin" "$@") \
        > "$dir/.out" 2> "$dir/.err"
    echo $? > "$dir/.rc"
    set -e
}

# compare_case LABEL RUSTDIR GWCDIR: out/err/rc must match.
compare_case() {
    label=$1; rdir=$2; gdir=$3
    cmp -s "$rdir/.out" "$gdir/.out" \
        || { diff "$rdir/.out" "$gdir/.out" >&2 || true
             fail "$label: stdout differs"; }
    cmp -s "$rdir/.err" "$gdir/.err" \
        || { diff "$rdir/.err" "$gdir/.err" >&2 || true
             fail "$label: stderr differs"; }
    cmp -s "$rdir/.rc" "$gdir/.rc" \
        || fail "$label: exit $(cat "$gdir/.rc"), want $(cat "$rdir/.rc")"
    echo "ok $label"
}

echo "== fmt: messy file, --check, parse refusal, corpus"
mkdir -p "$work/fmt-rust" "$work/fmt-gwc"
for d in "$work/fmt-rust" "$work/fmt-gwc"; do
    printf 'fn main() {\nprint("{{")\nif true {\nprint(1)   \n}\n\n\nprint(2) // }\n}\n' \
        > "$d/messy.gw"
    printf 'fn main( {\n' > "$d/bad.gw"
done
run_case "$work/fmt-rust" "$GW" fmt messy.gw --check
run_case "$work/fmt-gwc" "$GWC" fmt messy.gw --check
compare_case "fmt --check unformatted" "$work/fmt-rust" "$work/fmt-gwc"
run_case "$work/fmt-rust" "$GW" fmt messy.gw
run_case "$work/fmt-gwc" "$GWC" fmt messy.gw
compare_case "fmt in place" "$work/fmt-rust" "$work/fmt-gwc"
cmp -s "$work/fmt-rust/messy.gw" "$work/fmt-gwc/messy.gw" \
    || fail "fmt result differs"
run_case "$work/fmt-rust" "$GW" fmt messy.gw --check
run_case "$work/fmt-gwc" "$GWC" fmt messy.gw --check
compare_case "fmt --check formatted" "$work/fmt-rust" "$work/fmt-gwc"
run_case "$work/fmt-rust" "$GW" fmt bad.gw
run_case "$work/fmt-gwc" "$GWC" fmt bad.gw
compare_case "fmt parse refusal" "$work/fmt-rust" "$work/fmt-gwc"
run_case "$work/fmt-rust" "$GW" fmt nope.gw
run_case "$work/fmt-gwc" "$GWC" fmt nope.gw
compare_case "fmt missing file" "$work/fmt-rust" "$work/fmt-gwc"
run_case "$work/fmt-rust" "$GW" fmt
run_case "$work/fmt-gwc" "$GWC" fmt
compare_case "fmt no argument" "$work/fmt-rust" "$work/fmt-gwc"
run_case "$work/fmt-rust" "$GW" fmt ""
run_case "$work/fmt-gwc" "$GWC" fmt ""
compare_case "fmt empty path" "$work/fmt-rust" "$work/fmt-gwc"
run_case "$work/fmt-rust" "$GW" fmt --check ""
run_case "$work/fmt-gwc" "$GWC" fmt --check ""
compare_case "fmt --check empty path" "$work/fmt-rust" "$work/fmt-gwc"
run_case "$work/fmt-rust" "$GW" fmt messy.gw/sub.gw
run_case "$work/fmt-gwc" "$GWC" fmt messy.gw/sub.gw
compare_case "fmt not a directory" "$work/fmt-rust" "$work/fmt-gwc"
for f in selfhost/tools/*.gw selfhost/gwc.gw examples/stdlib.gw guide.gw; do
    cp "$f" "$work/fmt-rust/corpus.gw"
    cp "$f" "$work/fmt-gwc/corpus.gw"
    run_case "$work/fmt-rust" "$GW" fmt corpus.gw
    run_case "$work/fmt-gwc" "$GWC" fmt corpus.gw
    cmp -s "$work/fmt-rust/corpus.gw" "$work/fmt-gwc/corpus.gw" \
        || fail "fmt corpus differs for $f"
    echo "ok fmt corpus $f"
done

echo "== pkg: local add/list/verify/install, transitive, errors"
mkdir -p "$work/base" "$work/mid/sub" "$work/mid/.git" \
    "$work/app-rust" "$work/app-gwc"
printf '{"name":"base","version":"1.0.0","dependencies":{}}\n' \
    > "$work/base/gwejh.json"
printf 'fn base_fn() -> int = 1\n' > "$work/base/base.gw"
printf '{"name":"mid","version":"2.0.0","dependencies":{"base":{"version":"1.0.0","source":"../base"}}}\n' \
    > "$work/mid/gwejh.json"
printf 'fn mid_fn() -> str = "mid"\n' > "$work/mid/mid.gw"
printf 'fn deep() -> int = 7\n' > "$work/mid/sub/deep.gw"
printf 'not a package file\n' > "$work/mid/readme.txt"
printf 'fn hidden() -> int = 1\n' > "$work/mid/.git/hidden.gw"
run_case "$work/app-rust" "$GW" pkg list
run_case "$work/app-gwc" "$GWC" pkg list
compare_case "pkg list empty" "$work/app-rust" "$work/app-gwc"
run_case "$work/app-rust" "$GW" pkg add mid ../mid 2.0.0
run_case "$work/app-gwc" "$GWC" pkg add mid ../mid 2.0.0
compare_case "pkg add local (transitive)" "$work/app-rust" "$work/app-gwc"
diff -r --exclude=.out --exclude=.err --exclude=.rc \
    "$work/app-rust" "$work/app-gwc" > /dev/null \
    || fail "pkg tree/manifest/lockfile differs"
echo "ok pkg tree, manifest, lockfile identical"
run_case "$work/app-rust" "$GW" pkg list
run_case "$work/app-gwc" "$GWC" pkg list
compare_case "pkg list" "$work/app-rust" "$work/app-gwc"
run_case "$work/app-rust" "$GW" pkg verify
run_case "$work/app-gwc" "$GWC" pkg verify
compare_case "pkg verify" "$work/app-rust" "$work/app-gwc"
for d in "$work/app-rust" "$work/app-gwc"; do
    echo tamper >> "$d/.gw-packages/mid/mid.gw"
done
run_case "$work/app-rust" "$GW" pkg verify
run_case "$work/app-gwc" "$GWC" pkg verify
compare_case "pkg verify mismatch" "$work/app-rust" "$work/app-gwc"
run_case "$work/app-rust" "$GW" pkg install
run_case "$work/app-gwc" "$GWC" pkg install
compare_case "pkg install" "$work/app-rust" "$work/app-gwc"
run_case "$work/app-rust" "$GW" pkg add bad/name ../mid
run_case "$work/app-gwc" "$GWC" pkg add bad/name ../mid
compare_case "pkg add bad name" "$work/app-rust" "$work/app-gwc"
run_case "$work/app-rust" "$GW" pkg add mid ../mid 9.9
run_case "$work/app-gwc" "$GWC" pkg add mid ../mid 9.9
compare_case "pkg add bad version" "$work/app-rust" "$work/app-gwc"
run_case "$work/app-rust" "$GW" pkg add nope ../nope
run_case "$work/app-gwc" "$GWC" pkg add nope ../nope
compare_case "pkg add missing source" "$work/app-rust" "$work/app-gwc"
cmp -s "$work/app-rust/gwejh.json" "$work/app-gwc/gwejh.json" \
    || fail "pkg failed add did not restore the manifest alike"
echo "ok pkg failed add restores manifest"
run_case "$work/app-rust" "$GW" pkg bogus
run_case "$work/app-gwc" "$GWC" pkg bogus
compare_case "pkg unknown subcommand" "$work/app-rust" "$work/app-gwc"
echo "== pkg: git source, registry search/add, hash mismatch"
command -v git > /dev/null 2>&1 || fail "git not found on PATH"
mkdir -p "$work/repo/packages/mathx" "$work/git-rust" \
    "$work/git-gwc" "$work/reg-rust" "$work/reg-gwc" \
    "$work/bad-rust" "$work/bad-gwc"
printf '{"name":"mathx","version":"0.1.0","dependencies":{}}\n' \
    > "$work/repo/packages/mathx/gwejh.json"
printf 'fn mathx_double(x: int) -> int = x * 2\n' \
    > "$work/repo/packages/mathx/mathx.gw"
(cd "$work/repo" && git init -q -b main && git add -A \
    && git -c user.email=t@t -c user.name=t commit -qm init)
git_src="git+file://$work/repo#main:packages/mathx"
run_case "$work/git-rust" "$GW" pkg add mathx "$git_src" 0.1.0
run_case "$work/git-gwc" "$GWC" pkg add mathx "$git_src" 0.1.0
compare_case "pkg add git source" "$work/git-rust" "$work/git-gwc"
diff -r --exclude=.out --exclude=.err --exclude=.rc \
    "$work/git-rust" "$work/git-gwc" > /dev/null \
    || fail "pkg git tree/manifest/lockfile differs"
echo "ok pkg git tree, manifest, lockfile identical"
reg_hash=$(sed -n 's/.*"sha256": "\([0-9a-f]*\)".*/\1/p' \
    "$work/git-rust/gwejh.lock")
[ -n "$reg_hash" ] || fail "no sha256 in git lockfile"
printf '{"registry":1,"packages":[{"name":"mathx","version":"0.1.0","source":"%s","sha256":"%s","description_en":"Math helpers","description_id":"Bantuan matematika"}]}\n' \
    "$git_src" "$reg_hash" > "$work/registry.json"
GW_REGISTRY="file://$work/registry.json"
export GW_REGISTRY
run_case "$work/reg-rust" "$GW" pkg search math
run_case "$work/reg-gwc" "$GWC" pkg search math
compare_case "pkg registry search" "$work/reg-rust" "$work/reg-gwc"
run_case "$work/reg-rust" "$GW" pkg search zzz
run_case "$work/reg-gwc" "$GWC" pkg search zzz
compare_case "pkg registry search no match" \
    "$work/reg-rust" "$work/reg-gwc"
run_case "$work/reg-rust" "$GW" pkg add mathx
run_case "$work/reg-gwc" "$GWC" pkg add mathx
compare_case "pkg registry add" "$work/reg-rust" "$work/reg-gwc"
diff -r --exclude=.out --exclude=.err --exclude=.rc \
    "$work/reg-rust" "$work/reg-gwc" > /dev/null \
    || fail "pkg registry tree/manifest/lockfile differs"
echo "ok pkg registry tree, manifest, lockfile identical"
run_case "$work/reg-rust" "$GW" pkg add nope
run_case "$work/reg-gwc" "$GWC" pkg add nope
compare_case "pkg registry add missing" \
    "$work/reg-rust" "$work/reg-gwc"
printf '{"registry":1,"packages":[{"name":"mathx","version":"0.1.0","source":"%s","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","description_en":"Math helpers","description_id":"Bantuan matematika"}]}\n' \
    "$git_src" > "$work/registry-bad.json"
GW_REGISTRY="file://$work/registry-bad.json"
export GW_REGISTRY
run_case "$work/bad-rust" "$GW" pkg add mathx
run_case "$work/bad-gwc" "$GWC" pkg add mathx
compare_case "pkg registry hash mismatch" \
    "$work/bad-rust" "$work/bad-gwc"
diff -r --exclude=.out --exclude=.err --exclude=.rc \
    "$work/bad-rust" "$work/bad-gwc" > /dev/null \
    || fail "pkg hash mismatch left different trees"
echo "ok pkg registry hash mismatch identical"
run_case "$work/bad-rust" "$GW" pkg add ghost \
    "git+file://$work/nope.git"
run_case "$work/bad-gwc" "$GWC" pkg add ghost \
    "git+file://$work/nope.git"
compare_case "pkg git clone failure" \
    "$work/bad-rust" "$work/bad-gwc"
unset GW_REGISTRY

echo "== bindgen: WIT to .gw, component WAT, --validate"
mkdir -p "$work/bind-rust" "$work/bind-gwc"
for d in "$work/bind-rust" "$work/bind-gwc"; do
    cat > "$d/sample.wit" <<'EOF'
package example:calculator@0.1.0;

interface math {
    record point { x: s32, y: s32 }
    enum mode { fast, precise }
    variant outcome { value(s32), failed(string), empty }
    flags perms { read, write }
    type names = list<string>;
    add: func(a: s32, b: s32) -> s32;
    divide: func(a: f64, b: f64) -> result<f64, string>;
    maybe: func(n: option<s32>) -> option<string>;
}

world calculator {
    import wasi:io/poll@0.2.0;
    export math;
    export run: func() -> s32;
    export greet: func(name: string) -> string;
}
EOF
    cat > "$d/res.wit" <<'EOF'
interface files {
    use wasi:io/streams.{input-stream};
    resource handle {
        constructor(path: string);
        read: func(n: u32) -> list<u8>;
        static open: func(p: string) -> handle;
    }
}
EOF
    printf 'interface x { f: func() -> future<s32>; }\n' \
        > "$d/bad.wit"
    printf '(component (export "a" (func $f))\n' \
        > "$d/broken.wat"
cat > "$d/sample.h" <<'EOF'
#ifndef SAMPLE_H
#define SAMPLE_H
#define SAMPLE_INIT_VIDEO 0x00000020u
#define SAMPLE_MAX (1 << 10)
#define SAMPLE_NAME "sample"
typedef unsigned int sample_flags;
typedef struct SamplePoint { double x; double y; } SamplePoint;
typedef struct SampleWindow SampleWindow;
typedef int (*SampleCmp)(const void *a, const void *b);
enum SampleMode { SAMPLE_FAST, SAMPLE_PRECISE = 4, SAMPLE_SLOW };
extern int sample_init(sample_flags flags);
extern const char *sample_error(void);
extern void sample_quit(void);
extern double sample_length(SamplePoint p);
extern SampleWindow *sample_open(const char *title, int w, int h);
extern int sample_printf(const char *fmt, ...);
extern size_t sample_size(void);
extern float sample_ratio(void);
extern int sample_count;
static inline int sample_helper(int x) { return x; }
#endif
EOF

    mkdir -p "$d/sub" "$d/inc"
    cat > "$d/sub/types.h" <<'EOF'
#pragma once
#define DEMO_MAX 64
#define DEMO_DECL(name) int name(void)
struct Rect { int x; int y; int w; int h; };
union Value { int i; double d; void *p; };
struct Flags { unsigned a:3; unsigned b:5; int c; };
struct Packed { char c; long v; } __attribute__((packed));
EOF
    printf 'int demo_extra(void);\n' > "$d/inc/extra.h"
    cat > "$d/demo.h" <<'EOF'
#include "sub/types.h"
#include <stddef.h>
#include <extra.h>
#define DEMO_VERSION() 3
#define CAT(a, b) a##b
#define STR(x) #x
#define DEMO_SIZE sizeof(struct Rect)
#define DEMO_STR STR(hello)
#if defined(DEMO_NEW) && DEMO_NEW
int demo_new_api(struct Rect *r);
#else
int demo_old_api(void);
#endif
DEMO_DECL(demo_ping);
int CAT(demo_, pong)(void);
const char *demo_name(void);
union Value demo_value(void);
int demo_asm(void) __asm__("demo_renamed");
EOF
done
run_case "$work/bind-rust" "$GW" bindgen sample.wit
run_case "$work/bind-gwc" "$GWC" bindgen sample.wit
compare_case "bindgen sample" "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen --component sample.wit
run_case "$work/bind-gwc" "$GWC" bindgen --component sample.wit
compare_case "bindgen component" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen res.wit
run_case "$work/bind-gwc" "$GWC" bindgen res.wit
compare_case "bindgen resource" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen sample.wit -o stubs.gw
run_case "$work/bind-gwc" "$GWC" bindgen sample.wit -o stubs.gw
compare_case "bindgen -o stubs" \
    "$work/bind-rust" "$work/bind-gwc"
cmp -s "$work/bind-rust/stubs.gw" "$work/bind-gwc/stubs.gw" \
    || fail "bindgen stubs file differs"
run_case "$work/bind-rust" "$GW" check --lib stubs.gw
run_case "$work/bind-gwc" "$GWC" check --lib stubs.gw
compare_case "bindgen stubs check" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen --component \
    sample.wit -o comp.wat
run_case "$work/bind-gwc" "$GWC" bindgen --component \
    sample.wit -o comp.wat
compare_case "bindgen -o component" \
    "$work/bind-rust" "$work/bind-gwc"
cmp -s "$work/bind-rust/comp.wat" "$work/bind-gwc/comp.wat" \
    || fail "bindgen component file differs"
run_case "$work/bind-rust" "$GW" bindgen --validate comp.wat
run_case "$work/bind-gwc" "$GWC" bindgen --validate comp.wat
compare_case "bindgen validate" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen --validate broken.wat
run_case "$work/bind-gwc" "$GWC" bindgen --validate broken.wat
compare_case "bindgen validate broken" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen bad.wit
run_case "$work/bind-gwc" "$GWC" bindgen bad.wit
compare_case "bindgen unsupported" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen missing.wit
run_case "$work/bind-gwc" "$GWC" bindgen missing.wit
compare_case "bindgen missing" "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen
run_case "$work/bind-gwc" "$GWC" bindgen
compare_case "bindgen no input" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen --lib sample sample.h
run_case "$work/bind-gwc" "$GWC" bindgen --lib sample sample.h
compare_case "bindgen header" "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen sample.h -o wrapper.gw
run_case "$work/bind-gwc" "$GWC" bindgen sample.h -o wrapper.gw
compare_case "bindgen header -o wrapper" \
    "$work/bind-rust" "$work/bind-gwc"
cmp -s "$work/bind-rust/wrapper.gw" "$work/bind-gwc/wrapper.gw" \
    || fail "bindgen header wrapper file differs"
run_case "$work/bind-rust" "$GW" check --lib wrapper.gw
run_case "$work/bind-gwc" "$GWC" check --lib wrapper.gw
compare_case "bindgen header wrapper check" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen --lib m sample.wit
run_case "$work/bind-gwc" "$GWC" bindgen --lib m sample.wit
compare_case "bindgen lib on wit" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen --component sample.h
run_case "$work/bind-gwc" "$GWC" bindgen --component sample.h
compare_case "bindgen component on header" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen --lib
run_case "$work/bind-gwc" "$GWC" bindgen --lib
compare_case "bindgen lib no value" \
    "$work/bind-rust" "$work/bind-gwc"

run_case "$work/bind-rust" "$GW" bindgen --lib demo -I inc -DDEMO_NEW=1 demo.h
run_case "$work/bind-gwc" "$GWC" bindgen --lib demo -I inc -DDEMO_NEW=1 demo.h
compare_case "bindgen header includes macros layout" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen --no-includes demo.h
run_case "$work/bind-gwc" "$GWC" bindgen --no-includes demo.h
compare_case "bindgen header no-includes" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen -DDEMO_NEW=1 -UDEMO_NEW demo.h -o wrapper2.gw
run_case "$work/bind-gwc" "$GWC" bindgen -DDEMO_NEW=1 -UDEMO_NEW demo.h -o wrapper2.gw
compare_case "bindgen header -o wrapper2" \
    "$work/bind-rust" "$work/bind-gwc"
cmp -s "$work/bind-rust/wrapper2.gw" "$work/bind-gwc/wrapper2.gw" \
    || fail "bindgen header wrapper2 file differs"
run_case "$work/bind-rust" "$GW" check --lib wrapper2.gw
run_case "$work/bind-gwc" "$GWC" check --lib wrapper2.gw
compare_case "bindgen header wrapper2 check" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen -D 9BAD demo.h
run_case "$work/bind-gwc" "$GWC" bindgen -D 9BAD demo.h
compare_case "bindgen bad define" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen -I
run_case "$work/bind-gwc" "$GWC" bindgen -I
compare_case "bindgen -I no value" \
    "$work/bind-rust" "$work/bind-gwc"
run_case "$work/bind-rust" "$GW" bindgen -DDEMO_NEW sample.wit
run_case "$work/bind-gwc" "$GWC" bindgen -DDEMO_NEW sample.wit
compare_case "bindgen header flag on wit" \
    "$work/bind-rust" "$work/bind-gwc"

echo "== pkg publish: fresh registry, republish, immutable"
mkdir -p "$work/pub-rust/pkg/sub" "$work/pub-rust/pkg/a" \
    "$work/pub-gwc/pkg/sub" "$work/pub-gwc/pkg/a"
for d in "$work/pub-rust" "$work/pub-gwc"; do
    printf '{"name":"mathx","version":"0.2.0","dependencies":{}}\n' \
        > "$d/pkg/gwejh.json"
    printf 'fn double(x: int) -> int = x * 2\n' \
        > "$d/pkg/mathx.gw"
    printf 'fn deep() -> int = 7\n' > "$d/pkg/sub/deep.gw"
    printf 'fn ab() -> int = 1\n' > "$d/pkg/a-b.gw"
    printf 'fn ab2() -> int = 2\n' > "$d/pkg/a/b.gw"
    printf 'fn hidden() -> int = 3\n' > "$d/pkg/.gw"
done
# Publish output and the index source name the canonical
# twin path; normalize it before comparing either.
normalize_pub() {
    sed -i "s|$1|REG|g" "$1/.out" "$1/.err"
    if [ -f "$1/reg/registry.json" ]; then
        sed -i "s|$1|REG|g" "$1/reg/registry.json"
    fi
    if [ -f "$1/custom.json" ]; then
        sed -i "s|$1|REG|g" "$1/custom.json"
    fi
}
pub_case() {
    label=$1; shift
    run_case "$work/pub-rust" "$GW" "$@"
    run_case "$work/pub-gwc" "$GWC" "$@"
    normalize_pub "$work/pub-rust"
    normalize_pub "$work/pub-gwc"
    compare_case "$label" "$work/pub-rust" "$work/pub-gwc"
}
pub_tree() {
    diff -r --exclude=.out --exclude=.err --exclude=.rc \
        "$work/pub-rust" "$work/pub-gwc" > /dev/null \
        || fail "pkg publish tree/index differs: $1"
    echo "ok pkg publish tree $1"
}
pub_case "pkg publish fresh" pkg publish pkg --registry reg \
    --description-en 'Math helpers' \
    --description-id 'Bantuan matematika'
pub_tree fresh
pub_case "pkg publish republish" pkg publish pkg --registry reg
pub_tree republish
for d in "$work/pub-rust" "$work/pub-gwc"; do
    printf 'fn double(x: int) -> int = x * 3\n' \
        > "$d/pkg/mathx.gw"
done
pub_case "pkg publish immutable" pkg publish pkg --registry reg
for d in "$work/pub-rust" "$work/pub-gwc"; do
    printf 'fn double(x: int) -> int = x * 2\n' \
        > "$d/pkg/mathx.gw"
    printf '{"name":"mathx","version":"0.10.0","dependencies":{}}\n' \
        > "$d/pkg/gwejh.json"
done
pub_case "pkg publish newer version" pkg publish pkg \
    --registry reg
pub_tree newer-version
pub_case "pkg publish custom index" pkg publish pkg \
    --registry custom.json
pub_tree custom-index
pub_case "pkg publish overlap" pkg publish pkg \
    --registry pkg/reg
pub_case "pkg publish remote" pkg publish pkg \
    --registry https://example.com/reg
pub_case "pkg publish no registry" pkg publish pkg
pub_case "pkg publish missing" pkg publish nope \
    --registry reg
for d in "$work/pub-rust" "$work/pub-gwc"; do
    mkdir -p "$d/empty" "$d/regbad" \
        "$d/regdiff/packages/mathx/0.10.0"
    printf '{"name":"empty","version":"1.0.0"}\n' \
        > "$d/empty/gwejh.json"
    printf 'not json' > "$d/regbad/registry.json"
    printf 'fn other() -> int = 1\n' \
        > "$d/regdiff/packages/mathx/0.10.0/other.gw"
done
pub_case "pkg publish empty" pkg publish empty --registry reg
pub_case "pkg publish bad index" pkg publish pkg \
    --registry regbad
pub_case "pkg publish dest differs" pkg publish pkg \
    --registry regdiff

echo "== lsp: initialize, diagnostics, hover, completion,"
echo "   definition, references, rename, symbols, semantic"
echo "   tokens, formatting, shutdown"
cat > "$work/lsp.py" <<'PY'
import json, subprocess, sys

def session(cmd, messages):
    proc = subprocess.Popen(cmd, stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE)
    replies = []
    for msg in messages:
        body = json.dumps(msg).encode()
        proc.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        proc.stdin.flush()
        if msg.get("method") == "exit":
            break
        if "id" in msg or msg["method"].startswith("textDocument/did"):
            header = b""
            while not header.endswith(b"\r\n\r\n"):
                chunk = proc.stdout.read(1)
                if not chunk:
                    raise SystemExit("lsp closed early: %r" % cmd)
                header += chunk
            length = int(header.split(b":")[1].split(b"\r")[0])
            replies.append(json.loads(proc.stdout.read(length)))
    return replies, proc.wait(timeout=60), proc.stderr.read().decode()

RICH = (
    "record Point { x: int, y: int }\n"
    "enum Color { Red, Green }\n"
    "const LIMIT: int = 10\n"
    "extern \"m\" fn sqrt(x: float) -> float\n"
    "fn count_it (x: int) -> int = x + LIMIT\n"
    "fn main() {\n"
    "    let p = Point{x: count_it(2), y: 3} // count_it\n"
    "    let s = \"count_it Point\"\n"
    "    print(count_it(p.x), len(s), LIMIT)\n"
    "}\n"
)
URI = "file:///tmp/rich.gw"

def req(i, method, line=0, char=0, extra=None):
    params = {"textDocument": {"uri": URI},
              "position": {"line": line, "character": char}}
    if extra:
        params.update(extra)
    return {"jsonrpc": "2.0", "id": i, "method": method,
            "params": params}

MESSAGES = [
    {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}},
    {"jsonrpc": "2.0", "method": "initialized", "params": {}},
    {"jsonrpc": "2.0", "method": "textDocument/didOpen",
     "params": {"textDocument": {"uri": "file:///tmp/ok.gw",
                "text": "fn main() { print(1) }\n"}}},
    {"jsonrpc": "2.0", "method": "textDocument/didOpen",
     "params": {"textDocument": {"uri": "file:///tmp/bad.gw",
                "text": "fn main() { let x: int = \"s\" }\n"}}},
    {"jsonrpc": "2.0", "method": "textDocument/didOpen",
     "params": {"textDocument": {"uri": "file:///tmp/parse.gw",
                "text": "fn main( {\n"}}},
    {"jsonrpc": "2.0", "method": "textDocument/didOpen",
     "params": {"textDocument": {"uri": URI, "text": RICH}}},
    req(10, "textDocument/hover", 8, 24),
    req(11, "textDocument/hover", 4, 4),
    req(12, "textDocument/hover", 0, 8),
    req(13, "textDocument/hover", 2, 7),
    req(14, "textDocument/hover", 5, 4),
    req(15, "textDocument/completion", 8, 4),
    req(16, "textDocument/definition", 8, 12),
    req(17, "textDocument/definition", 6, 13),
    req(18, "textDocument/definition", 3, 15),
    req(19, "textDocument/references", 4, 4),
    req(20, "textDocument/references", 2, 7),
    req(21, "textDocument/rename", 4, 4, {"newName": "tally"}),
    req(22, "textDocument/rename", 4, 4, {"newName": "fn"}),
    req(23, "textDocument/rename", 4, 4, {"newName": "bad-name"}),
    req(24, "textDocument/documentSymbol"),
    req(25, "textDocument/semanticTokens/full"),
    {"jsonrpc": "2.0", "id": 3, "method": "textDocument/formatting",
     "params": {"textDocument": {"uri": "file:///tmp/ok.gw"}}},
    {"jsonrpc": "2.0", "method": "textDocument/didChange",
     "params": {"textDocument": {"uri": URI},
                "contentChanges": [
                    {"text": "fn main() { print(1) }\n"}]}},
    req(26, "textDocument/documentSymbol"),
    {"jsonrpc": "2.0", "method": "textDocument/didClose",
     "params": {"textDocument": {"uri": "file:///tmp/ok.gw"}}},
    {"jsonrpc": "2.0", "id": 2, "method": "shutdown"},
    {"jsonrpc": "2.0", "method": "exit"},
]

rust, rust_rc, _ = session([sys.argv[1], "lsp"], MESSAGES)
gwc, gwc_rc, gwc_err = session([sys.argv[2], "lsp"], MESSAGES)
assert rust_rc == 0 and gwc_rc == 0, (rust_rc, gwc_rc, gwc_err)
assert len(rust) == len(gwc), (len(rust), len(gwc))
# Every reply matches the Rust server exactly: initialize
# capabilities, ok/type/parse diagnostics (range, code, and
# message), hover, completion, definition, references,
# rename (including refused names), document symbols,
# semantic tokens, formatting, didChange, didClose, shutdown.
for index in range(len(rust)):
    assert gwc[index] == rust[index], (index, gwc[index], rust[index])
# exit without shutdown fails on both.
_, rust_rc, _ = session([sys.argv[1], "lsp"],
                        [{"jsonrpc": "2.0", "method": "exit"}])
_, gwc_rc, _ = session([sys.argv[2], "lsp"],
                       [{"jsonrpc": "2.0", "method": "exit"}])
assert rust_rc == 1 and gwc_rc == 1, (rust_rc, gwc_rc)
print("ok lsp session")

# Diagnostics over every cases/*.gw document: single-document
# semantics on both sides (imports not followed), so the
# std: import collisions report nothing on either server.
import glob
docs = []
for path in sorted(glob.glob("selfhost/cases/*.gw")):
    with open(path) as f:
        docs.append(("/tmp/" + path.split("/")[-1], f.read()))
assert len(docs) > 0, len(docs)
messages = [{"jsonrpc": "2.0", "id": 1, "method": "initialize",
             "params": {}}]
for path, text in docs:
    messages.append(
        {"jsonrpc": "2.0", "method": "textDocument/didOpen",
         "params": {"textDocument": {"uri": "file://" + path,
                                     "text": text}}})
messages.append({"jsonrpc": "2.0", "id": 2, "method": "shutdown"})
messages.append({"jsonrpc": "2.0", "method": "exit"})
rust, rust_rc, _ = session([sys.argv[1], "lsp"], messages)
gwc, gwc_rc, gwc_err = session([sys.argv[2], "lsp"], messages)
assert rust_rc == 0 and gwc_rc == 0, (rust_rc, gwc_rc, gwc_err)
assert len(rust) == len(gwc) == len(docs) + 2, (len(rust), len(gwc))
for index in range(len(rust)):
    assert gwc[index] == rust[index], (index, gwc[index], rust[index])
print("ok lsp diagnostics %d/%d" % (len(docs), len(docs)))
PY
run_bounded python3 "$work/lsp.py" "$GW" "$GWC" \
    || fail "lsp comparison failed"

echo "check-tools ok: gwc fmt/pkg/bindgen/lsp match gw on the measured cases"
