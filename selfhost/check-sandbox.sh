#!/bin/sh
# Sandbox stage 2 parity: --allow-fs=DIR, --allow-net=HOST:PORT,
# and --sandbox-os behave the same in gw (Rust) and gwc
# (self-hosted): same grants, same R012/E_CLI refusals, same
# exit codes. Expects ./gw and ./gwc in the repo root, like
# the other check-*.sh scripts. The Landlock case runs only
# where the kernel lists landlock in its LSMs; elsewhere
# --sandbox-os must refuse to run (fail-closed), which the
# script checks instead.
set -eu
cd "$(dirname "$0")/.."

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM
mkdir -p "$tmp/allowed" "$tmp/outside"
echo hi > "$tmp/allowed/ok.txt"
echo secret > "$tmp/outside/secret.txt"
ln -s ../outside/secret.txt "$tmp/allowed/link.txt"

cat > "$tmp/read.gw" <<'EOF'
fn main() { print(read_file(args()[0])) }
EOF
cat > "$tmp/net.gw" <<'EOF'
fn main() {
    let l = tcp_listen(0)
    let c = tcp_connect("127.0.0.1", tcp_port(l))
    let s = tcp_accept(l)
    print(tcp_send(c, bytes("hi")))
    print(str(tcp_recv(s, 10)))
    tcp_close(c) tcp_close(s) tcp_close(l)
}
EOF
cat > "$tmp/connect.gw" <<'EOF'
fn main() { print(tcp_connect("127.0.0.1", 9)) }
EOF
cat > "$tmp/forged.gw" <<'EOF'
fn main() { print(tcp_send(1, bytes("x"))) }
EOF
cat > "$tmp/ptr.gw" <<'EOF'
fn main() { ptr_free(str_ptr("x")) print("done") }
EOF
cat > "$tmp/cmd.gw" <<'EOF'
fn main() {
    let r = run_cmd(["/bin/cat", args()[0]], 5000, 4096)
    print(r[0])
    print(r[1])
    print(r[2])
}
EOF

fail() {
    echo "check-sandbox FAIL: $*" >&2
    exit 1
}

# run_case NAME EXPECTED_RC NEEDLE -- args...
# Runs the same argv under gw and gwc from $tmp and requires
# identical stdout, stderr, and exit code.
run_case() {
    name=$1; want_rc=$2; needle=$3; shift 3
    [ "$1" = "--" ] && shift
    set +e
    (cd "$tmp" && timeout 120 "$OLDPWD/gw" run "$@" \
        > gw.out 2> gw.err)
    gw_rc=$?
    (cd "$tmp" && timeout 120 "$OLDPWD/gwc" run "$@" \
        > gwc.out 2> gwc.err)
    gwc_rc=$?
    set -e
    [ "$gw_rc" = "$want_rc" ] \
        || fail "$name: gw rc $gw_rc != $want_rc ($(cat "$tmp/gw.err"))"
    [ "$gwc_rc" = "$want_rc" ] \
        || fail "$name: gwc rc $gwc_rc != $want_rc ($(cat "$tmp/gwc.err"))"
    cmp "$tmp/gw.out" "$tmp/gwc.out" \
        || fail "$name: stdout differs gw/gwc"
    cmp "$tmp/gw.err" "$tmp/gwc.err" \
        || fail "$name: stderr differs gw/gwc"
    if [ -n "$needle" ]; then
        grep -qF "$needle" "$tmp/gw.out" "$tmp/gw.err" \
            || fail "$name: missing '$needle'"
    fi
    echo "ok $name"
}

OLDPWD=$(pwd)
export OLDPWD

run_case fs-allowed 0 hi -- \
    --allow-fs=allowed read.gw -- allowed/ok.txt
run_case fs-outside 1 "fs path 'outside/secret.txt' not allowed" -- \
    --allow-fs=allowed read.gw -- outside/secret.txt
run_case fs-symlink 1 "fs path 'allowed/link.txt' not allowed" -- \
    --allow-fs=allowed read.gw -- allowed/link.txt
run_case net-loopback 0 hi -- \
    --allow-net=localhost:* --allow-net=127.0.0.1:* net.gw
run_case net-endpoint-denied 1 \
    "net endpoint '127.0.0.1:9' not allowed" -- \
    --allow-net=example.com:443 connect.gw
run_case forged-fd 1 "was not created by an allowed tcp operation" -- \
    --allow=net forged.gw
run_case ptr-denied 1 "process capability not allowed" -- \
    --allow=none ptr.gw
run_case ptr-granted 0 done -- \
    --allow=process ptr.gw
run_case cli-combine 1 "E_CLI --allow=fs cannot be combined" -- \
    --allow=fs --allow-fs=allowed read.gw -- allowed/ok.txt
run_case cli-none-then-grant 1 \
    "E_CLI --allow=none cannot be combined" -- \
    --allow=none --allow=fs read.gw -- allowed/ok.txt
run_case cli-bad-net 1 "E_CLI invalid port in --allow-net" -- \
    --allow-net=example.com:99999 read.gw -- allowed/ok.txt

if grep -q landlock /sys/kernel/security/lsm 2>/dev/null; then
    run_case os-allowed 0 hi -- \
        --allow-fs=allowed --allow=process --sandbox-os \
        cmd.gw -- allowed/ok.txt
    # The subprocess itself is confined: cat cannot read
    # outside the root even though process is granted.
    run_case os-subprocess-confined 0 "Permission denied" -- \
        --allow-fs=allowed --allow=process --sandbox-os \
        cmd.gw -- outside/secret.txt
else
    run_case os-unavailable-refuses 1 \
        "--sandbox-os needs Linux Landlock" -- \
        --allow-fs=allowed --sandbox-os read.gw -- allowed/ok.txt
fi

# stdin programs forward the restricted grant (gwc spawns
# itself for stdin; the forwarded flags must not conflict).
for bin in gw gwc; do
    out=$(cd "$tmp" && echo 'fn main() { print(read_file("allowed/ok.txt")) }' \
        | timeout 120 "$OLDPWD/$bin" run --allow-fs=allowed -)
    [ "$out" = "hi" ] || fail "stdin $bin: got '$out'"
    echo "ok stdin-$bin"
done

echo "check-sandbox: all ok"
