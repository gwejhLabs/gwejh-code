#!/bin/sh
# Refresh the checked-in C seed after gwc.gw (or anything it
# imports) changes. Maintainer tool; seed-build.sh is the
# user/release path and fails its fixed-point step while the
# seed is stale, which is the signal to run this.
#
# Usage:
#   sh selfhost/update-seed.sh /path/to/gwc
#       Preferred, Rust-free: an existing gwc (for example the
#       one seed-build.sh just produced, or the previous
#       release's) emits the candidate seed C. If the .gw
#       sources changed in ways the old gwc cannot emit, this
#       fails and the stage-0 form below is the fallback.
#   sh selfhost/update-seed.sh --from-gw /path/to/gw
#       Stage 0 through the Rust compiler: gw runs emit.gw on
#       gwc.gw. Only needed when no gwc can emit the new
#       sources yet.
#
# Either way the candidate is not trusted on arrival: cc
# builds it (with -DGW_COMPILER_ENTRY, as seed-build.sh
# builds gwc-seed, so the candidate compiler scrubs an
# inherited GW_SANDBOX_ALLOW marker instead of being
# sandboxed by it), the built compiler must check
# gwc.gw and emit C byte-identical to the candidate (the fixed point), and
# only then are selfhost/seed/gwc-seed.c.gz, its two SHA-256
# files, and the provenance numbers in selfhost/seed/README.md
# replaced. A failure anywhere leaves the old seed untouched.
# Commit the seed, both sum files, and the README together,
# then prove the result with sh selfhost/seed-build.sh.
#
# Refuses to run with uncommitted changes under selfhost/
# (the provenance commit in the README would not describe
# the seed); GW_SEED_ALLOW_DIRTY=1 overrides, for preparing
# a seed in the same commit as the source change -- the
# recorded commit is then the parent, so say so in the
# commit message.
#
# Bounds: GW_SEED_TIMEOUT_S per command (default 900), like
# seed-build.sh.
set -eu
cd "$(dirname "$0")/.."

fail() { echo "update-seed FAIL: $*" >&2; exit 1; }

mode=gwc
case ${1:-} in
    --from-gw) mode=gw; shift ;;
    '') echo "usage: sh selfhost/update-seed.sh [--from-gw] /path/to/compiler" >&2; exit 2 ;;
esac
compiler=${1:-}
[ -n "$compiler" ] || { echo "usage: sh selfhost/update-seed.sh [--from-gw] /path/to/compiler" >&2; exit 2; }
case $compiler in /*) ;; *) compiler=$(pwd)/$compiler ;; esac
[ -x "$compiler" ] || fail "compiler '$compiler' not executable"

timeout_s=${GW_SEED_TIMEOUT_S:-900}
case $timeout_s in
    ''|*[!0-9]*) fail "GW_SEED_TIMEOUT_S must be a positive integer, got '$timeout_s'" ;;
esac
[ "$timeout_s" -gt 0 ] || fail "GW_SEED_TIMEOUT_S must be positive"

cc=${CC:-cc}
command -v "$cc" > /dev/null 2>&1 || fail "cc '$cc' not found on PATH (set CC)"
command -v gzip > /dev/null 2>&1 || fail "gzip not found on PATH"
# GNU timeout bounds every command where it exists (Linux,
# Git Bash); stock macOS has none, so gtimeout (coreutils)
# is accepted and, failing both, commands run under nice
# only with a loud warning instead of not running at all.
timeout_cmd=""
if command -v timeout > /dev/null 2>&1; then
    timeout_cmd=timeout
elif command -v gtimeout > /dev/null 2>&1; then
    timeout_cmd=gtimeout
else
    echo "warning: no timeout/gtimeout on PATH; commands" >&2
    echo "  run unbounded under nice (stock macOS)" >&2
fi

sha256_of() {
    if command -v sha256sum > /dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum > /dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        fail "no SHA-256 tool found (need sha256sum or shasum)"
    fi
}

source_commit=unknown
if command -v git > /dev/null 2>&1 && git rev-parse HEAD > /dev/null 2>&1; then
    source_commit=$(git rev-parse HEAD)
    if [ "${GW_SEED_ALLOW_DIRTY:-}" != "1" ] \
            && [ -n "$(git status --porcelain -- selfhost)" ]; then
        fail "uncommitted changes under selfhost/; commit them first or set GW_SEED_ALLOW_DIRTY=1"
    fi
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-seed-update.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM
run_bounded() {
    if [ -n "$timeout_cmd" ]; then
        "$timeout_cmd" -k 5 "$timeout_s" nice -n 10 "$@"
    else
        nice -n 10 "$@"
    fi
}

# In gwc mode, prove no Rust sneaks in, like seed-build.sh.
if [ "$mode" = gwc ]; then
    mkdir -p "$work/shim"
    for tool in gw cargo rustc rustup; do
        printf '#!/bin/sh\necho "update-seed FAIL: %s invoked; use --from-gw for the Rust stage 0" >&2\nexit 99\n' \
            "$tool" > "$work/shim/$tool"
        chmod +x "$work/shim/$tool"
    done
    PATH="$work/shim:$PATH"
    export PATH
fi

echo "== candidate: $compiler emits selfhost/gwc.gw (mode: $mode)"
if [ "$mode" = gwc ]; then
    run_bounded "$compiler" emit selfhost/gwc.gw > "$work/candidate.c" 2> "$work/emit.err" \
        || { cat "$work/emit.err" >&2; fail "gwc failed to emit gwc.gw (try --from-gw)"; }
else
    run_bounded "$compiler" run selfhost/emit.gw -- selfhost/gwc.gw \
        > "$work/candidate.c" 2> "$work/emit.err" \
        || { cat "$work/emit.err" >&2; fail "gw run emit.gw failed on gwc.gw"; }
fi
[ -s "$work/candidate.c" ] || fail "candidate C is empty"
grep -q 'int main' "$work/candidate.c" || fail "candidate C has no main"

echo "== candidate: cc builds it; it must re-emit itself exactly"
run_bounded "$cc" -O1 -w -DGW_COMPILER_ENTRY=1 \
    -o "$work/gwc-candidate" "$work/candidate.c" -lm \
    || fail "cc failed to build the candidate C"
run_bounded "$work/gwc-candidate" check selfhost/gwc.gw > "$work/check.out" 2>&1 \
    || { cat "$work/check.out" >&2; fail "candidate gwc rejects gwc.gw"; }
[ ! -s "$work/check.out" ] || fail "candidate check gwc.gw was not silent"
run_bounded "$work/gwc-candidate" emit selfhost/gwc.gw > "$work/regen.c" 2> "$work/emit2.err" \
    || { cat "$work/emit2.err" >&2; fail "candidate gwc failed to emit gwc.gw"; }
cmp -s "$work/candidate.c" "$work/regen.c" \
    || fail "candidate is not a fixed point: it emits different C than itself"
echo "fixed point ok: candidate C re-emits byte-identically"

# gzip -n: no stored name/timestamp, so the same C always
# produces the same seed file and the same sums.
run_bounded gzip -9 -n -c "$work/candidate.c" > "$work/gwc-seed.c.gz" \
    || fail "gzip failed"
c_bytes=$(wc -c < "$work/candidate.c" | tr -d ' ')
gz_bytes=$(wc -c < "$work/gwc-seed.c.gz" | tr -d ' ')
c_sha=$(sha256_of "$work/candidate.c")
gz_sha=$(sha256_of "$work/gwc-seed.c.gz")
printf '%s  %s\n' "$c_sha" "gwc-seed.c" > "$work/gwc-seed.c.sha256"
printf '%s  %s\n' "$gz_sha" "gwc-seed.c.gz" > "$work/gwc-seed.c.gz.sha256"

# Provenance numbers in the seed README, rewritten in place
# so the documented hashes can never drift from the files.
awk -v c_bytes="$c_bytes" -v gz_bytes="$gz_bytes" \
    -v c_sha="$c_sha" -v gz_sha="$gz_sha" -v commit="$source_commit" '
    /^- Seed C bytes:/        { print "- Seed C bytes: " c_bytes; next }
    /^- Seed C SHA-256:/      { print "- Seed C SHA-256: `" c_sha "`"; next }
    /^- Seed gzip bytes:/     { print "- Seed gzip bytes: " gz_bytes; next }
    /^- Seed gzip SHA-256:/   { print "- Seed gzip SHA-256: `" gz_sha "`"; next }
    /^- Source commit:/       { print "- Source commit: `" commit "`"; next }
    { print }
' selfhost/seed/README.md > "$work/README.md"

mkdir -p selfhost/seed
cp "$work/gwc-seed.c.gz" selfhost/seed/gwc-seed.c.gz.tmp
cp "$work/gwc-seed.c.sha256" selfhost/seed/gwc-seed.c.sha256.tmp
cp "$work/gwc-seed.c.gz.sha256" selfhost/seed/gwc-seed.c.gz.sha256.tmp
cp "$work/README.md" selfhost/seed/README.md.tmp
mv selfhost/seed/gwc-seed.c.gz.tmp selfhost/seed/gwc-seed.c.gz
mv selfhost/seed/gwc-seed.c.sha256.tmp selfhost/seed/gwc-seed.c.sha256
mv selfhost/seed/gwc-seed.c.gz.sha256.tmp selfhost/seed/gwc-seed.c.gz.sha256
mv selfhost/seed/README.md.tmp selfhost/seed/README.md

echo "update-seed ok: seed C $c_bytes bytes, gzipped $gz_bytes bytes"
echo "  C    sha256 $c_sha"
echo "  gzip sha256 $gz_sha"
echo "  source commit $source_commit"
echo "commit selfhost/seed/ together, then run: sh selfhost/seed-build.sh"
