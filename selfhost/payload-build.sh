#!/bin/sh
# Build the TinyCC/musl payload for gwc, offline, from the
# vendored source archives in vendor/.
#
# Usage: sh selfhost/payload-build.sh [OUTPUT_DIR]
#        (default: ./gwc-payload)
#
# This directory is the payload in both of its forms: kept
# beside the gwc executable as a companion gwc-payload/
# (or named by $GW_GWC_PAYLOAD), or archived and appended
# to the gwc binary itself by selfhost/payload-embed.sh
# (what seed-build.sh --payload produces), in which case
# gwc verifies, inflates, and extracts it into its payload
# cache at build/run time. Either way `gwc build`/`run`
# compile the emitted C with the payload's TinyCC against
# the payload's musl, producing a static musl executable
# with no system cc involved. This script builds the
# directory:
#
#   gwc-payload/
#     bin/tcc                  TinyCC, static musl binary
#     include/                 musl headers
#     include/gw-tcc-compat.h  overflow-builtin fallbacks and
#                              the __x86_64__ asm guard the
#                              emitted runtime needs under tcc
#     lib/crt1.o crti.o crtn.o libc.a (+ empty stub archives
#                              libm/libpthread/libdl/...)
#     lib/tcc/libtcc1.a        TinyCC runtime support
#     lib/tcc/include/         TinyCC's own headers
#     licenses/                TinyCC.COPYING, musl.COPYRIGHT
#     source/                  the vendored archives and
#                              SHA256SUMS, unmodified
#     MANIFEST.sha256          SHA-256 of every other file
#                              in the payload, sorted by path
#     README.md                layout, patch, rebuild notes
#
# MANIFEST.sha256 is the verified-cache contract: gwc
# re-hashes every listed file before it executes or reads
# the payload (on extraction, on every embedded-cache
# reuse, and for a companion directory that carries one),
# and payload-embed.sh verifies it before archiving, so
# the archive SHA-256 in the embedded footer covers the
# manifest and the manifest covers every payload byte. A
# cache entry that fails is re-extracted from the verified
# archive, never executed as found. This stands in for a
# libtcc linked into gwc, which would still need include/
# and lib/ as files on disk (libtcc takes pathnames for
# headers, libraries, and objects; it has no in-memory
# filesystem) and would break the cc-only seed build and
# gwc building itself through the payload; see
# gwc_payload_manifest_ok in selfhost/gwc.gw.
#
# Building the payload needs a system cc, make, and tar (with
# gzip and bzip2) once, on the packager's machine; using it
# needs none of those. Linux x86-64 only: the payload tcc
# and musl are built for the host that runs this script, so
# build it on the architecture it will run on. (The seed
# itself is no longer Linux-only by construction; see
# selfhost/seed/README.md.)
#
# One patch is applied to the extracted TinyCC, and only
# there (vendor/tcc.tar.bz2 stays unmodified; the patch is
# the sed below and is recorded in the payload README):
# tccelf.c gains a __data_start linker symbol at the start
# of the data section. tcc already defines _etext/_edata/
# _end, but the emitted runtime's GC scans roots from
# __data_start to _end, and without the symbol the link
# fails; with it the scan covers every writable global.
#
# The output directory must not exist yet; the payload is
# assembled in a sibling temporary and renamed into place,
# so a failed run leaves nothing behind. Bounds: every
# command runs under timeout + nice; GW_PAYLOAD_TIMEOUT_S
# bounds each command (default 900). NUM_JOBS caps make
# parallelism (default 2, max 4), like tools/native.sh.
set -eu
cd "$(dirname "$0")/.."

out=${1:-./gwc-payload}
case $out in
    /*) ;;
    *) out=$(pwd)/$out ;;
esac
[ ! -e "$out" ] || {
    echo "payload-build FAIL: output '$out' already exists" >&2
    exit 1
}
[ -d "$(dirname "$out")" ] || {
    echo "payload-build FAIL: output directory '$(dirname "$out")' does not exist" >&2
    exit 1
}

fail() { echo "payload-build FAIL: $*" >&2; exit 1; }

timeout_s=${GW_PAYLOAD_TIMEOUT_S:-900}
case $timeout_s in
    ''|*[!0-9]*) fail "GW_PAYLOAD_TIMEOUT_S must be a positive integer, got '$timeout_s'" ;;
esac
[ "$timeout_s" -gt 0 ] || fail "GW_PAYLOAD_TIMEOUT_S must be positive"

jobs=${NUM_JOBS:-2}
case $jobs in
    ''|*[!0-9]*) fail "NUM_JOBS must be a positive integer, got '$jobs'" ;;
esac
[ "$jobs" -gt 0 ] || fail "NUM_JOBS must be positive"
if [ "$jobs" -gt 4 ]; then jobs=4; fi

cc=${CC:-cc}
for tool in "$cc" make tar gzip timeout sha256sum find sort xargs; do
    command -v "$tool" > /dev/null 2>&1 \
        || fail "'$tool' not found on PATH"
done
[ -f vendor/tcc.tar.bz2 ] && [ -f vendor/musl.tar.gz ] \
    || fail "vendored archives missing under vendor/"

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-payload.XXXXXX")
stage=$(dirname "$out")/.gwc-payload.tmp.$$
trap 'rm -rf "$work" "$stage"' EXIT INT TERM

run_bounded() { timeout -k 5 "$timeout_s" nice -n 10 "$@"; }

echo "== payload: verify vendored archives"
(cd vendor && run_bounded sha256sum -c SHA256SUMS) \
    || fail "vendor SHA256SUMS does not verify"

mkdir -p "$work/musl" "$work/tcc" "$work/sysroot"
run_bounded tar xzf vendor/musl.tar.gz --strip-components=1 \
    -C "$work/musl" || fail "cannot extract vendor/musl.tar.gz"
run_bounded tar xjf vendor/tcc.tar.bz2 -C "$work/tcc" \
    || fail "cannot extract vendor/tcc.tar.bz2"

echo "== payload: build musl (static, into a staging sysroot)"
(
    cd "$work/musl"
    run_bounded ./configure --prefix="$work/sysroot" \
        --disable-shared CC="$cc" \
        CFLAGS='-Os -ffunction-sections -fdata-sections -fno-unwind-tables -fno-asynchronous-unwind-tables' \
        > "$work/musl-configure.log" 2>&1 \
        || { cat "$work/musl-configure.log" >&2; exit 1; }
    run_bounded make -s -j"$jobs" install \
        > "$work/musl-make.log" 2>&1 \
        || { cat "$work/musl-make.log" >&2; exit 1; }
) || fail "musl build failed (logs above)"

echo "== payload: patch TinyCC (__data_start) and build it static"
grep -q 'set_global_sym(s1, "_edata", data_section, -1);' \
    "$work/tcc/tccelf.c" \
    || fail "tccelf.c does not have the expected _edata line; patch anchor gone"
sed -i 's|set_global_sym(s1, "_edata", data_section, -1);|set_global_sym(s1, "_edata", data_section, -1);\n    set_global_sym(s1, "__data_start", data_section, 0);|' \
    "$work/tcc/tccelf.c"
grep -q 'set_global_sym(s1, "__data_start", data_section, 0);' \
    "$work/tcc/tccelf.c" || fail "TinyCC __data_start patch did not apply"
(
    cd "$work/tcc"
    run_bounded ./configure --prefix=/gwc-payload \
        --cc="$work/sysroot/bin/musl-gcc -static" \
        --config-musl \
            --extra-cflags='-Os -ffunction-sections -fdata-sections' \
            --extra-ldflags='-Wl,--gc-sections' \
        --config-bcheck=no --config-backtrace=no \
        > "$work/tcc-configure.log" 2>&1 \
        || { cat "$work/tcc-configure.log" >&2; exit 1; }
    run_bounded make -s -j"$jobs" tcc libtcc1.a \
        > "$work/tcc-make.log" 2>&1 \
        || { cat "$work/tcc-make.log" >&2; exit 1; }
) || fail "TinyCC build failed (logs above)"
[ -x "$work/tcc/tcc" ] || fail "TinyCC build produced no tcc binary"

echo "== payload: assemble $out"
mkdir -p "$stage/bin" "$stage/lib/tcc/include" \
    "$stage/licenses" "$stage/source"
cp "$work/tcc/tcc" "$stage/bin/tcc"
chmod 755 "$stage/bin/tcc"
cp "$work/tcc/libtcc1.a" "$stage/lib/tcc/libtcc1.a"
cp "$work"/tcc/include/*.h "$stage/lib/tcc/include/"
cp -r "$work/sysroot/include" "$stage/include"
for f in crt1.o crti.o crtn.o libc.a libm.a libpthread.a \
        libdl.a librt.a libcrypt.a libresolv.a libutil.a \
        libxnet.a; do
    [ -f "$work/sysroot/lib/$f" ] \
        || fail "musl install is missing lib/$f"
    cp "$work/sysroot/lib/$f" "$stage/lib/$f"
done
cp vendor/TinyCC.COPYING vendor/musl.COPYRIGHT "$stage/licenses/"
cp vendor/tcc.tar.bz2 vendor/musl.tar.gz vendor/SHA256SUMS \
    "$stage/source/"

# Compat header, force-included before the emitted C when
# gwc compiles through the payload. Two gaps between the
# emitted runtime and TinyCC: the __builtin_*_overflow
# checks (implemented here for the long long the runtime
# uses, with the same wrap-and-report contract), and the
# x86-64 sqrtsd inline asm in gw_sqrt, whose "x" constraint
# tcc does not know; undefining __x86_64__ selects the
# runtime's portable Newton fallback for that one function
# (it is the only __x86_64__ use in the emitted C; the musl
# headers installed here do not key off it).
cat > "$stage/include/gw-tcc-compat.h" <<'COMPAT_EOF'
/* gw-tcc-compat.h: force-included by gwc when it compiles
 * emitted C through the gwc-payload TinyCC. See
 * selfhost/payload-build.sh for why each piece exists. */
#ifndef GW_TCC_COMPAT_H
#define GW_TCC_COMPAT_H
static int gw_tcc_add_overflow(long long a, long long b,
                               long long *r) {
    *r = a + b;
    if (b > 0 && a > 9223372036854775807LL - b) return 1;
    if (b < 0 && a < (-9223372036854775807LL - 1LL) - b)
        return 1;
    return 0;
}
static int gw_tcc_sub_overflow(long long a, long long b,
                               long long *r) {
    *r = a - b;
    if (b < 0 && a > 9223372036854775807LL + b) return 1;
    if (b > 0 && a < (-9223372036854775807LL - 1LL) + b)
        return 1;
    return 0;
}
static int gw_tcc_mul_overflow(long long a, long long b,
                               long long *r) {
    *r = a * b;
    if (a == 0 || b == 0) return 0;
    if (a == -1 && b == (-9223372036854775807LL - 1LL))
        return 1;
    if (b == -1 && a == (-9223372036854775807LL - 1LL))
        return 1;
    return *r / a != b;
}
#define __builtin_add_overflow(a, b, r) \
    gw_tcc_add_overflow((a), (b), (r))
#define __builtin_sub_overflow(a, b, r) \
    gw_tcc_sub_overflow((a), (b), (r))
#define __builtin_mul_overflow(a, b, r) \
    gw_tcc_mul_overflow((a), (b), (r))
#undef __x86_64__
#endif
COMPAT_EOF

cat > "$stage/README.md" <<'README_EOF'
# gwc-payload: TinyCC/musl payload for gwc

This directory is the payload in both of its forms. Kept
beside the `gwc` executable (or pointed at by
`GW_GWC_PAYLOAD`), it is the companion payload. Archived
and appended to the `gwc` binary by
`selfhost/payload-embed.sh` -- what `seed-build.sh
--payload` produces -- it is the embedded payload: gwc
verifies the archive SHA-256, inflates it, and extracts
it atomically into its payload cache
(`$GW_GWC_PAYLOAD_CACHE`, else beside the build cache)
under a directory named by that SHA-256, marker file
`.gwc-payload-sha256` included, so one gwc file alone
needs nothing beside it. When `gwc build`/`run` uses
either form, the emitted C is compiled with `bin/tcc`
against the musl headers and archives here, producing a
static musl executable; no system `cc` is needed at use
time. The order is `$GW_GWC_PAYLOAD`, an explicit cc, the
embedded payload, a companion beside the executable, then
a system `cc` (`$CC`, else `cc`; `--static` prefers
`$GW_MUSL_CC` / a probed `musl-gcc`). A corrupt embedded
archive falls back to the companion, then the system cc,
with a note on stderr. `GW_NO_PAYLOAD=1` disables both
payload forms, and an explicit `$CC`/`$GW_MUSL_CC` also
wins over both. Programs that link a non-libc extern library
(`/* gw-link: NAME */` beyond the musl stubs) fall back to
the system cc with a note on stderr, because the payload
cannot provide that library. Before any of that, the
payload is verified against `MANIFEST.sha256` in its
root, which lists the SHA-256 of every other payload
file: gwc re-hashes every listed file on extraction, on
every embedded-cache reuse, and for a companion directory
carrying a manifest, and an embedded cache entry that
fails is moved aside and re-extracted from the archive
whose SHA-256 the gwc footer carries, never executed as
found.

Payload builds are always static musl, with or without
`--static`. TinyCC does not optimize, garbage-collect
sections, or strip like a system cc (`-O2` only defines
`__OPTIMIZE__`, `-s` is ignored, `-Wl,--gc-sections` is
an error), so gwc prunes unreachable runtime functions
from the emitted C before TinyCC runs and strips a
`--release` payload build afterwards. A `--release`
payload build with a system cc present instead compiles
the emitted C with that cc at `-O3` against this musl
(still static; `build` says `(payload, cc -O3)`), and
falls back to the pruned, stripped TinyCC build when
there is no usable cc or the cc build fails. Static musl
also means `dlopen` of shared libraries is unavailable in payload-built programs.

## Contents and licences

- `bin/tcc`, `lib/tcc/` -- TinyCC 0.9.27 (snapshot
  62c30a4a), mostly LGPL-2.1-or-later; see
  `licenses/TinyCC.COPYING`. Built as a static musl binary.
  One patch was applied to the extracted source at payload
  build time (the archive in `source/` is unmodified):
  `tccelf.c` defines a `__data_start` linker symbol at the
  start of the data section, which the emitted runtime's
  GC root scan requires and stock TinyCC does not provide.
- `include/`, `lib/*.o`, `lib/*.a` -- musl 1.2.6, MIT with
  details in `licenses/musl.COPYRIGHT`. The parts a program
  uses end up in the executables gwc builds; include the
  musl notice when distributing those.
- `include/gw-tcc-compat.h` -- small compatibility header
  force-included before the emitted C (overflow-builtin
  fallbacks, one asm guard); part of Gwejh Code.
- `source/` -- the unmodified vendored archives and their
  SHA-256 sums, so the payload can be audited and rebuilt.
- `MANIFEST.sha256` -- the SHA-256 of every other file
  here, sorted by path; gwc verifies it before use (see
  above), and `payload-embed.sh` verifies it before
  archiving, so the embedded archive hash covers it.

## Rebuilding

From a Gwejh Code checkout, on Linux x86-64 with a system
cc, make, and tar:

```sh
sh selfhost/payload-build.sh ./gwc-payload
sh selfhost/payload-embed.sh ./gwc ./gwc-payload ./gwc-embedded
```

That verifies `vendor/SHA256SUMS`, builds musl and TinyCC
offline from `vendor/`, applies the `__data_start` patch
above, and assembles this directory. To relink TinyCC with
a modified version, replace `vendor/tcc.tar.bz2`, refresh
`vendor/SHA256SUMS`, and rebuild, as `vendor/README.md`
describes for the Rust build.
README_EOF

echo "== payload: write MANIFEST.sha256 (every payload file)"
# Sorted relative paths, sha256sum format ("<hash>  <path>"),
# the manifest itself excluded. Paths with spaces or
# backslashes would make the format ambiguous for the
# reader in gwc.gw, so they fail the build instead of
# producing a manifest gwc cannot verify exactly.
(cd "$stage" && run_bounded find . -type f \
        ! -name MANIFEST.sha256 -print) \
    | LC_ALL=C sort > "$work/manifest-paths" \
    || fail "cannot list payload files for MANIFEST.sha256"
: > "$work/manifest-files"
while IFS= read -r found; do
    rel=${found#./}
    case $rel in
        ''|*' '*|*'\\'*)
            fail "payload path '$rel' cannot go in MANIFEST.sha256" ;;
    esac
    printf '%s\n' "$rel" >> "$work/manifest-files"
done < "$work/manifest-paths"
[ -s "$work/manifest-files" ] \
    || fail "no payload files to list in MANIFEST.sha256"
(cd "$stage" && run_bounded xargs -a "$work/manifest-files" \
        sha256sum) > "$stage/MANIFEST.sha256" \
    || fail "cannot hash payload files for MANIFEST.sha256"
(cd "$stage" && run_bounded sha256sum -c MANIFEST.sha256 \
        > /dev/null) \
    || fail "MANIFEST.sha256 does not verify against the payload"
echo "manifest ok: $(wc -l < "$stage/MANIFEST.sha256" | tr -d ' ') files listed"

mv "$stage" "$out"
trap 'rm -rf "$work"' EXIT INT TERM
echo "payload-build ok: $out"
du -sh "$out" | awk '{print "payload size: " $1 " (" $2 ")"}'
ls -lh "$out/bin/tcc" "$out/lib/libc.a" | awk '{print "  " $5 " " $9}'
