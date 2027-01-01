#!/bin/sh
# Append a TinyCC/musl payload archive to a gwc binary.
#
# Usage: sh selfhost/payload-embed.sh GWC PAYLOAD_DIR OUTPUT
#        sh selfhost/payload-embed.sh --strip GWC OUTPUT
#
# OUTPUT is a copy of GWC with one appended archive:
#
#   [gwc ELF][gzip(ustar of PAYLOAD_DIR)][64-byte footer]
#
# Footer, all integers little-endian:
#   bytes  0..16  magic "GWC-PAYLOAD-1" plus three NUL bytes
#   bytes 16..24  gzip archive length (u64)
#   bytes 24..32  uncompressed tar length (u64)
#   bytes 32..64  SHA-256 of the gzip archive
#
# The ELF loader ignores the appended bytes. At build/run
# time gwc reads its own executable (the runtime self-exe
# helper: /proc/self/exe on Linux, _NSGetExecutablePath on
# macOS, argv[0] resolution as fallback),
# verifies the footer and the SHA-256, inflates the gzip
# with the pure-Gwejh-Code inflate in selfhost/gwc.gw (the
# self-hosting emitter has no gzip_decompress), extracts
# the tar atomically into its payload cache, and compiles
# through the extracted TinyCC/musl. Without a usable
# embedded archive it falls back to a companion
# gwc-payload/ beside the executable, then to a system cc.
# See selfhost/README.md for the backend order and the
# cache location. selfhost/payload-extract.sh is the
# inverse: it turns the embedded archive back into a
# payload directory, which is how a release gwc bootstraps
# the next one with no system cc (seed-build.sh --from-gwc).
#
# PAYLOAD_DIR is a directory built by
# selfhost/payload-build.sh; it is archived as-is, licences
# and unmodified source archives included, so the single
# OUTPUT file carries its sources. Its MANIFEST.sha256 is
# verified before archiving, so the footer archive SHA-256
# covers a manifest that covers every payload file; gwc
# re-verifies that manifest on extraction and on every
# cache reuse before executing the payload tcc. The tar
# is ustar with sorted names, zero owners, and epoch mtimes, and the gzip
# has no stored name or timestamp, so the same payload
# directory always produces the same archive and footer.
# GNU tar + gzip do that archiving when present; without
# them python3 does it instead (same ustar shape, sorted
# names, zero owners, epoch mtimes, gzip with no stored
# name or timestamp), so embedding needs neither a system
# cc nor gzip/tar -- only the payload directory itself,
# however it was obtained. The two archivers' bytes may
# differ from each other; each is deterministic, and gwc's
# reader plus the footer SHA-256 are the gate either way.
#
# If GWC already carries an embedded archive it is stripped
# first, so re-embedding a fresh payload replaces the old
# one instead of stacking archives. --strip writes just
# the plain gwc with any embedded archive removed (a plain
# input is copied unchanged). OUTPUT must not exist
# yet and must differ from GWC; it is assembled in a sibling
# temporary and renamed into place, so a failed run leaves
# nothing behind and GWC is never modified.
#
# Bounds: every heavy command runs under timeout + nice
# where GNU timeout exists (gtimeout accepted; stock macOS
# has neither, so there commands run under nice only, with
# a warning); GW_PAYLOAD_TIMEOUT_S bounds each command
# (default 900), shared with payload-build.sh.
set -eu
cd "$(dirname "$0")/.."

fail() { echo "payload-embed FAIL: $*" >&2; exit 1; }

strip_only=0
if [ "${1:-}" = "--strip" ]; then
    strip_only=1
    shift
    [ $# -eq 2 ] || {
        echo "usage: sh selfhost/payload-embed.sh --strip GWC OUTPUT" >&2
        exit 2
    }
    in=$1
    payload=""
    out=$2
else
    [ $# -eq 3 ] || {
        echo "usage: sh selfhost/payload-embed.sh GWC PAYLOAD_DIR OUTPUT" >&2
        exit 2
    }
    in=$1
    payload=$2
    out=$3
fi
case $in in /*) ;; *) in=$(pwd)/$in ;; esac
case $payload in /*|'') ;; *) payload=$(pwd)/$payload ;; esac
case $out in /*) ;; *) out=$(pwd)/$out ;; esac
[ -f "$in" ] || fail "gwc '$in' is not a file"
[ -x "$in" ] || fail "gwc '$in' is not executable"
[ "$strip_only" = 1 ] || [ -d "$payload" ] \
    || fail "payload '$payload' is not a directory"
[ ! -e "$out" ] || fail "output '$out' already exists"
[ -d "$(dirname "$out")" ] \
    || fail "output directory '$(dirname "$out")' does not exist"
if [ "$strip_only" = 0 ]; then
    for f in bin/tcc include/gw-tcc-compat.h lib/crt1.o \
            lib/crti.o lib/crtn.o lib/libc.a lib/tcc/libtcc1.a \
            licenses/TinyCC.COPYING licenses/musl.COPYRIGHT \
            source/SHA256SUMS MANIFEST.sha256; do
        [ -f "$payload/$f" ] \
            || fail "payload '$payload' is missing $f (build it with selfhost/payload-build.sh)"
    done
fi

timeout_s=${GW_PAYLOAD_TIMEOUT_S:-900}
case $timeout_s in
    ''|*[!0-9]*) fail "GW_PAYLOAD_TIMEOUT_S must be a positive integer, got '$timeout_s'" ;;
esac
[ "$timeout_s" -gt 0 ] || fail "GW_PAYLOAD_TIMEOUT_S must be positive"

for tool in od head cat wc tr; do
    command -v "$tool" > /dev/null 2>&1 \
        || fail "'$tool' not found on PATH"
done
timeout_cmd=""
if command -v timeout > /dev/null 2>&1; then
    timeout_cmd=timeout
elif command -v gtimeout > /dev/null 2>&1; then
    timeout_cmd=gtimeout
else
    echo "warning: no timeout/gtimeout on PATH; commands" >&2
    echo "  run unbounded under nice (stock macOS)" >&2
fi
# Archiver selection: GNU tar (sorted ustar) + gzip when
# both exist, else python3. The archive must be
# reproducible and parseable by the small ustar reader in
# gwc.gw either way.
archive_with=""
sha_cmd=""
if [ "$strip_only" = 0 ]; then
    if command -v sha256sum > /dev/null 2>&1; then
        sha_cmd="sha256sum"
    elif command -v shasum > /dev/null 2>&1; then
        sha_cmd="shasum -a 256"
    else
        fail "no SHA-256 tool found (need sha256sum or shasum)"
    fi
    if command -v tar > /dev/null 2>&1 \
        && command -v gzip > /dev/null 2>&1 \
        && tar --help 2>/dev/null | grep -q -- '--sort'; then
        archive_with="tar"
    elif command -v python3 > /dev/null 2>&1; then
        archive_with="python3"
    else
        fail "need GNU tar + gzip, or python3, to archive" \
            "the payload; none found on PATH"
    fi
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-payload-embed.XXXXXX")
stage=$(dirname "$out")/.gwc-embed.tmp.$$
trap 'rm -rf "$work" "$stage"' EXIT INT TERM
run_bounded() {
    if [ -n "$timeout_cmd" ]; then
        "$timeout_cmd" -k 5 "$timeout_s" nice -n 10 "$@"
    else
        nice -n 10 "$@"
    fi
}
size_of() { wc -c < "$1" | tr -d ' '; }

# Strip an archive this script appended earlier, if any:
# the footer magic is the last word on the file. A magic
# with impossible lengths is a hard error, not a second
# archive stacked on a corrupt first one.
in_size=$(size_of "$in")
base_size=$in_size
if [ "$in_size" -ge 64 ]; then
    magic=$(run_bounded od -An -tx1 -j $((in_size - 64)) -N 16 "$in" \
        | tr -d ' \n')
    if [ "$magic" = "4757432d5041594c4f41442d31000000" ]; then
        gz_old=$(run_bounded od -An -tu1 -j $((in_size - 48)) \
            -N 8 "$in")
        old_len=0
        place=1
        for byte in $gz_old; do
            old_len=$((old_len + byte * place))
            place=$((place * 256))
        done
        [ "$old_len" -gt 0 ] && [ $((old_len + 64)) -lt "$in_size" ] \
            || fail "'$in' has a payload footer with an impossible archive length $old_len"
        base_size=$((in_size - 64 - old_len))
        echo "payload-embed: stripping previous embedded archive ($old_len gzip bytes)"
    fi
fi
run_bounded head -c "$base_size" "$in" > "$work/gwc-base" \
    || fail "cannot read '$in'"

if [ "$strip_only" = 1 ]; then
    cat "$work/gwc-base" > "$stage" \
        || fail "cannot assemble '$out'"
    chmod 755 "$stage"
    mv "$stage" "$out"
    trap 'rm -rf "$work"' EXIT INT TERM
    echo "payload-embed ok: $out is the plain gwc"
    if [ "$base_size" -lt "$in_size" ]; then
        echo "  ($base_size bytes, embedded archive removed)"
    else
        echo "  ($base_size bytes, no embedded archive)"
    fi
    exit 0
fi

echo "== payload-embed: verify $payload/MANIFEST.sha256"
# $sha_cmd is intentionally word-split (shasum -a 256).
# shellcheck disable=SC2086
(cd "$payload" && run_bounded $sha_cmd -c \
        MANIFEST.sha256 > /dev/null) \
    || fail "payload '$payload' does not verify against its MANIFEST.sha256 (rebuild it with selfhost/payload-build.sh)"
echo "== payload-embed: archive $payload (ustar + gzip -9, via $archive_with)"
if [ "$archive_with" = "tar" ]; then
    run_bounded tar --sort=name --format=ustar --owner=0 \
        --group=0 --numeric-owner --mtime='@0' \
        -cf "$work/payload.tar" -C "$payload" . \
        || fail "tar cannot archive '$payload' as ustar (a path may exceed the ustar name limit)"
    run_bounded gzip -9 -n -c "$work/payload.tar" \
        > "$work/payload.tar.gz" || fail "gzip failed"
else
    # The python3 archiver: the same deterministic ustar
    # shape GNU tar produces above (./-prefixed sorted
    # names, directory entries included, zero owners,
    # epoch mtimes, modes from disk), gzip level 9 with no
    # stored name or timestamp. Links and special files
    # are refused, as payload-extract.sh refuses them.
    run_bounded python3 - "$payload" "$work/payload.tar" \
            "$work/payload.tar.gz" <<'PYEOF' \
        || fail "python3 cannot archive '$payload' as ustar"
import gzip
import io
import os
import sys
import tarfile

root, tar_path, gz_path = sys.argv[1], sys.argv[2], sys.argv[3]
entries = []
for dirpath, dirnames, filenames in os.walk(root):
    dirnames.sort()
    for name in sorted(dirnames + filenames):
        full = os.path.join(dirpath, name)
        rel = os.path.relpath(full, root)
        entries.append((rel, full))
entries.sort(key=lambda item: item[0])
with open(tar_path, "wb") as tar_file:
    with tarfile.open(fileobj=tar_file, mode="w",
                      format=tarfile.USTAR_FORMAT) as bundle:
        def add(rel, full):
            info = tarfile.TarInfo("./" + rel if rel else "./")
            info.mtime = 0
            info.uid = 0
            info.gid = 0
            info.uname = ""
            info.gname = ""
            if os.path.islink(full):
                sys.stderr.write(
                    "payload-embed FAIL: payload member "
                    "'%s' is a link; refusing to archive\n" % rel)
                sys.exit(1)
            if os.path.isdir(full):
                info.type = tarfile.DIRTYPE
                info.mode = os.stat(full).st_mode & 0o777
                info.size = 0
                bundle.addfile(info)
            elif os.path.isfile(full):
                info.type = tarfile.REGTYPE
                info.mode = os.stat(full).st_mode & 0o777
                info.size = os.path.getsize(full)
                with open(full, "rb") as handle:
                    bundle.addfile(info, handle)
            else:
                sys.stderr.write(
                    "payload-embed FAIL: payload member "
                    "'%s' is not a plain file or directory; "
                    "refusing to archive\n" % rel)
                sys.exit(1)
        add("", root)
        for rel, full in entries:
            add(rel, full)
with open(tar_path, "rb") as tar_file:
    tar_bytes = tar_file.read()
buffer = io.BytesIO()
with gzip.GzipFile(filename="", mode="wb", compresslevel=9,
                   fileobj=buffer, mtime=0) as gz_file:
    gz_file.write(tar_bytes)
with open(gz_path, "wb") as gz_file:
    gz_file.write(buffer.getvalue())
PYEOF
fi
tar_size=$(size_of "$work/payload.tar")
gz_size=$(size_of "$work/payload.tar.gz")
# shellcheck disable=SC2086
gz_sha=$(run_bounded $sha_cmd "$work/payload.tar.gz" \
    | awk '{print $1}')
case $gz_sha in
    *[!0-9a-f]*|'') fail "malformed SHA-256 from $sha_cmd" ;;
esac
[ "${#gz_sha}" -eq 64 ] || fail "malformed SHA-256 from $sha_cmd"

# Footer: magic, u64le lengths, raw SHA-256. printf octal
# escapes keep this in plain sh with no xxd dependency.
{
    printf 'GWC-PAYLOAD-1\000\000\000'
    n=$gz_size
    i=0
    while [ $i -lt 8 ]; do
        printf "\\$(printf '%03o' $((n % 256)))"
        n=$((n / 256))
        i=$((i + 1))
    done
    n=$tar_size
    i=0
    while [ $i -lt 8 ]; do
        printf "\\$(printf '%03o' $((n % 256)))"
        n=$((n / 256))
        i=$((i + 1))
    done
    rest=$gz_sha
    while [ -n "$rest" ]; do
        pair=$(printf '%s' "$rest" | cut -c1-2)
        rest=$(printf '%s' "$rest" | cut -c3-)
        printf "\\$(printf '%03o' "0x$pair")"
    done
} > "$work/footer"
[ "$(size_of "$work/footer")" -eq 64 ] \
    || fail "internal error: footer is not 64 bytes"

cat "$work/gwc-base" "$work/payload.tar.gz" "$work/footer" \
    > "$stage" || fail "cannot assemble '$out'"
chmod 755 "$stage"
mv "$stage" "$out"
trap 'rm -rf "$work"' EXIT INT TERM
echo "payload-embed ok: $out"
echo "  gwc base $base_size bytes, payload tar $tar_size bytes,"
echo "  gzip $gz_size bytes, footer 64 bytes, total $(size_of "$out") bytes"
echo "  payload gzip sha256 $gz_sha"
