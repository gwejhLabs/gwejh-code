#!/bin/sh
# Extract the TinyCC/musl payload embedded in a gwc binary.
#
# Usage: sh selfhost/payload-extract.sh GWC OUTPUT_DIR
#
# The inverse of selfhost/payload-embed.sh: GWC is a gwc
# carrying the appended payload archive
# ([gwc ELF][gzip(ustar of payload)][64-byte footer], as
# seed-build.sh --payload produces), and OUTPUT_DIR becomes
# that payload as a plain directory -- the companion form,
# usable as `seed-build.sh --no-cc --payload-dir
# OUTPUT_DIR`, as $GW_GWC_PAYLOAD, or beside a plain gwc.
# This is how a release gwc-seed file bootstraps the next
# gwc on a machine with no system cc: extract its payload
# once, then seed-build through that payload's TinyCC.
#
# Verification before anything is executed or trusted:
# the footer magic and lengths must be sane, the archive
# SHA-256 must match the footer, the gzip must inflate to
# exactly the footer's tar length, every tar member must
# be a plain file or directory with a relative path that
# stays inside OUTPUT_DIR (no absolute paths, no "..", no
# links or devices), and the extracted tree must verify
# against its own MANIFEST.sha256, the same contract gwc
# enforces on its extraction cache. OUTPUT_DIR must not
# exist yet; extraction lands in a sibling temporary and is
# renamed into place, so a failed run leaves nothing
# behind and GWC is never modified.
#
# Needs python3 (the footer, gzip, ustar, and SHA-256 work
# is one small standard-library program below); no cc, no
# gzip, no tar. Bounds: timeout + nice where GNU timeout
# exists, else nice only with a warning, like seed-build.sh.
# GW_PAYLOAD_TIMEOUT_S bounds the run (default 900, shared
# with payload-build.sh and payload-embed.sh).
set -eu
cd "$(dirname "$0")/.."

fail() { echo "payload-extract FAIL: $*" >&2; exit 1; }

[ $# -eq 2 ] || {
    echo "usage: sh selfhost/payload-extract.sh GWC OUTPUT_DIR" >&2
    exit 2
}
in=$1
out=$2
case $in in /*) ;; *) in=$(pwd)/$in ;; esac
case $out in /*) ;; *) out=$(pwd)/$out ;; esac
[ -f "$in" ] || fail "gwc '$in' is not a file"
[ ! -e "$out" ] || fail "output '$out' already exists"
[ -d "$(dirname "$out")" ] || \
    fail "output directory '$(dirname "$out")' does not exist"
command -v python3 > /dev/null 2>&1 || \
    fail "python3 not found on PATH (payload-extract.sh needs it)"

timeout_s=${GW_PAYLOAD_TIMEOUT_S:-900}
case $timeout_s in
    ''|*[!0-9]*) fail "GW_PAYLOAD_TIMEOUT_S must be a positive integer, got '$timeout_s'" ;;
esac
[ "$timeout_s" -gt 0 ] || fail "GW_PAYLOAD_TIMEOUT_S must be positive"

timeout_cmd=""
if command -v timeout > /dev/null 2>&1; then
    timeout_cmd=timeout
elif command -v gtimeout > /dev/null 2>&1; then
    timeout_cmd=gtimeout
else
    echo "warning: no timeout/gtimeout on PATH; commands" >&2
    echo "  run unbounded under nice (stock macOS)" >&2
fi
run_bounded() {
    if [ -n "$timeout_cmd" ]; then
        "$timeout_cmd" -k 5 "$timeout_s" nice -n 10 "$@"
    else
        nice -n 10 "$@"
    fi
}

stage=$(dirname "$out")/.gwc-payload-extract.tmp.$$
trap 'rm -rf "$stage"' EXIT INT TERM
mkdir -p "$stage"

run_bounded python3 - "$in" "$stage" <<'PYEOF'
import gzip
import hashlib
import io
import os
import struct
import sys
import tarfile

src, stage = sys.argv[1], sys.argv[2]


def fail(message):
    sys.stderr.write("payload-extract FAIL: %s\n" % message)
    sys.exit(1)


with open(src, "rb") as handle:
    data = handle.read()
if len(data) < 64:
    fail("'%s' is too small to carry an embedded payload" % src)
magic, gz_len, tar_len, want_sha = struct.unpack(
    "<16sQQ32s", data[-64:])
if magic != b"GWC-PAYLOAD-1\0\0\0":
    fail("'%s' carries no embedded payload (no GWC-PAYLOAD-1 "
         "footer); build one with seed-build.sh --payload" % src)
if gz_len == 0 or gz_len + 64 >= len(data):
    fail("'%s' has a payload footer with an impossible "
         "archive length %d" % (src, gz_len))
archive = data[len(data) - 64 - gz_len:len(data) - 64]
got_sha = hashlib.sha256(archive).digest()
if got_sha != want_sha:
    fail("embedded payload archive SHA-256 mismatch in '%s' "
         "(got %s, footer says %s); refusing to extract"
         % (src, got_sha.hex(), want_sha.hex()))
try:
    tar_bytes = gzip.decompress(archive)
except Exception as error:
    fail("embedded payload archive does not inflate: %s" % error)
if len(tar_bytes) != tar_len:
    fail("embedded payload inflates to %d bytes, footer "
         "claims %d; refusing to extract"
         % (len(tar_bytes), tar_len))

count = 0
try:
    bundle = tarfile.open(fileobj=io.BytesIO(tar_bytes),
                          mode="r:")
    members = bundle.getmembers()
except Exception as error:
    fail("embedded payload is not a readable ustar: %s" % error)
for member in members:
    name = member.name
    while name.startswith("./"):
        name = name[2:]
    if name in ("", "."):
        continue
    parts = name.split("/")
    if name.startswith("/") or ".." in parts or "" in parts:
        fail("payload member '%s' escapes the output "
             "directory; refusing to extract" % member.name)
    dest = os.path.join(stage, *parts)
    if member.isdir():
        os.makedirs(dest, exist_ok=True)
        continue
    if not member.isfile():
        fail("payload member '%s' is not a plain file or "
             "directory; refusing to extract" % member.name)
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    source = bundle.extractfile(member)
    if source is None:
        fail("payload member '%s' cannot be read" % member.name)
    with open(dest, "wb") as handle:
        while True:
            chunk = source.read(65536)
            if not chunk:
                break
            handle.write(chunk)
    os.chmod(dest, member.mode & 0o777)
    count += 1
if count == 0:
    fail("embedded payload archive holds no files")

# The manifest is the trust contract: every extracted byte
# must hash to the value the payload itself lists, exactly
# as gwc verifies its extraction cache before running tcc.
manifest = os.path.join(stage, "MANIFEST.sha256")
if not os.path.isfile(manifest):
    fail("extracted payload has no MANIFEST.sha256; "
         "refusing to trust it")
listed = 0
with open(manifest, "r", encoding="utf-8") as handle:
    for line in handle:
        line = line.rstrip("\n")
        if not line:
            continue
        want, sep, rel = line.partition("  ")
        if not sep or len(want) != 64 or rel.startswith("/") \
                or ".." in rel.split("/"):
            fail("malformed MANIFEST.sha256 line: %r" % line)
        path = os.path.join(stage, *rel.split("/"))
        if not os.path.isfile(path):
            fail("payload is missing manifest file '%s'" % rel)
        digest = hashlib.sha256()
        with open(path, "rb") as payload_file:
            while True:
                chunk = payload_file.read(65536)
                if not chunk:
                    break
                digest.update(chunk)
        if digest.hexdigest() != want:
            fail("payload file '%s' does not match "
                 "MANIFEST.sha256; refusing to trust it" % rel)
        listed += 1
if listed == 0:
    fail("MANIFEST.sha256 lists no files")
print("payload-extract: %d files, MANIFEST.sha256 verified "
      "(%d listed), archive sha256 %s"
      % (count, listed, got_sha.hex()))
PYEOF

mv "$stage" "$out"
trap - EXIT INT TERM
echo "payload-extract ok: $out"
