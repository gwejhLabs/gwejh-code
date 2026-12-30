#!/bin/sh
# Self-hosted tools proof (fmt, local pkg, basic lsp).
#
# Stage 0 is the only Rust step: ./gw runs emit.gw on gwc.gw and
# cc builds the gwc binary under test. ./gw then serves only as
# the expected-output oracle: every case runs the same command
# through gw and through gwc in twin scratch directories and
# compares stdout, stderr, exit code, and the resulting files.
# Known, deliberate differences are asserted as such instead of
# compared: the LSP initialize capabilities advertise only the
# implemented subset, a type-error diagnostic carries the
# checker subset's message at line 0 with code E_CHECK (the
# Rust server reports the precise range and code), and git or
# registry package sources are refused.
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
# Deliberate refusals: registry and git sources.
run_case "$work/app-gwc" "$GWC" pkg add onlyname
[ "$(cat "$work/app-gwc/.rc")" = 1 ] \
    || fail "pkg registry add was not refused"
grep -q "registry add is not supported" "$work/app-gwc/.err" \
    || fail "pkg registry add refusal is unclear"
run_case "$work/app-gwc" "$GWC" pkg search mid
[ "$(cat "$work/app-gwc/.rc")" = 1 ] \
    || fail "pkg search was not refused"
run_case "$work/app-gwc" "$GWC" pkg add gitpkg https://example.com/x.git
[ "$(cat "$work/app-gwc/.rc")" = 1 ] \
    || fail "pkg git source was not refused"
grep -q "local folders only" "$work/app-gwc/.err" \
    || fail "pkg git refusal is unclear"
echo "ok pkg registry/git refusals"

echo "== lsp: initialize, diagnostics, formatting, shutdown"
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
    {"jsonrpc": "2.0", "id": 3, "method": "textDocument/formatting",
     "params": {"textDocument": {"uri": "file:///tmp/ok.gw"}}},
    {"jsonrpc": "2.0", "method": "textDocument/didClose",
     "params": {"textDocument": {"uri": "file:///tmp/ok.gw"}}},
    {"jsonrpc": "2.0", "id": 2, "method": "shutdown"},
    {"jsonrpc": "2.0", "method": "exit"},
]

rust, rust_rc, _ = session([sys.argv[1], "lsp"], MESSAGES)
gwc, gwc_rc, gwc_err = session([sys.argv[2], "lsp"], MESSAGES)
assert rust_rc == 0 and gwc_rc == 0, (rust_rc, gwc_rc, gwc_err)
assert len(rust) == len(gwc) == 7, (len(rust), len(gwc))
# initialize: same serverInfo, capabilities are the subset.
assert gwc[0]["result"]["serverInfo"] == rust[0]["result"]["serverInfo"]
caps = gwc[0]["result"]["capabilities"]
assert caps == {"textDocumentSync": 1,
                "documentFormattingProvider": True}, caps
# didOpen ok, parse diagnostics, formatting, didClose, shutdown:
# byte-identical meaning.
for index in (1, 3, 4, 5, 6):
    assert gwc[index] == rust[index], (index, gwc[index], rust[index])
# Type error: same message/severity/source, subset range/code.
want = rust[2]["params"]["diagnostics"][0]
got = gwc[2]["params"]["diagnostics"][0]
assert got["message"] == want["message"], (got, want)
assert got["severity"] == want["severity"] == 1
assert got["source"] == want["source"] == "gwejh-code"
assert got["code"] == "E_CHECK", got
# exit without shutdown fails on both.
_, rust_rc, _ = session([sys.argv[1], "lsp"],
                        [{"jsonrpc": "2.0", "method": "exit"}])
_, gwc_rc, _ = session([sys.argv[2], "lsp"],
                       [{"jsonrpc": "2.0", "method": "exit"}])
assert rust_rc == 1 and gwc_rc == 1, (rust_rc, gwc_rc)
print("ok lsp session")
PY
run_bounded python3 "$work/lsp.py" "$GW" "$GWC" \
    || fail "lsp comparison failed"

echo "check-tools ok: gwc fmt/pkg/lsp match gw on the measured cases"
