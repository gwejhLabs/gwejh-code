#!/bin/sh
# Prove the self-hosted emitter's C builds and runs as a
# Windows .exe: stages 1-2 of the seed port (header/shim/
# random and socket semantics, selfhost/WINDOWS.md).
#
# The probe exercises hello/GC, rand_bytes/rand_int/
# rand_float (RtlGenRandom), file write, atomic write,
# make_dir, rename-over-existing, home/temp/cwd, JSON, a
# TCP loopback echo (WSAPoll readiness), the reactor with
# a nonblocking socket and dontwait send/recv, and
# spawn/await (thread-per-future on Windows). Its last
# operations name what is not ported yet: run_cmd returns
# the stage-3 named error and https_request the stage-4
# libssl error, so this script can never pass by pretending
# subprocesses or TLS work on Windows.
#
# Routes, same probe and assertions:
#   cross   On Linux with x86_64-w64-mingw32-gcc: gw runs
#           selfhost/emit.gw on the probe, the emitted C is
#           compiled and run on Linux first (byte-identical
#           to gw run, except the two named-error lines
#           where Linux really runs the subprocess and
#           rejects the http URL), then cross-linked into a
#           PE32+ .exe whose imports are asserted, and run
#           under Wine with exact stdout.
#   native  On Windows (Git Bash/MSYS2): gw.exe runs
#           emit.gw, MinGW-w64 gcc links the emitted C, and
#           the .exe runs directly.
#
# Link flags are the emitted runtime's Windows set:
# -pthread for winpthreads (the runtime is pthread-based;
# the Rust runtime is not, which is why its flags differ),
# statically linked so the .exe needs no libwinpthread DLL,
# plus -lws2_32 -ladvapi32 for Winsock and RtlGenRandom.
#
# GW_WINDOWS_EMIT_SEED=1 also cross-links the checked-in
# seed C into gwc.exe and, under Wine, has it emit
# selfhost/gwc.gw byte-identically to the seed (the fixed
# point, on Windows). That is slow (the seed is ~9 MB of
# C), so CI enables it explicitly. gwc check/build/run on
# Windows still fail with the stage-3 run_cmd error,
# because they spawn subprocesses; emit is in-process.
#
# No silent skips: with neither route available this exits
# 2 naming the missing tool, unless
# GW_WINDOWS_EMIT_ALLOW_SKIP=1. With
# GW_WINDOWS_EMIT_REQUIRE_RUN=1 (CI) a linked-but-not-run
# .exe is a failure, not a pass.
#
# Usage: sh selfhost/check-windows-emit.sh [path-to-gw]
#        GW_BIN=path sh selfhost/check-windows-emit.sh
set -eu
cd "$(dirname "$0")/.."

gw=${1:-${GW_BIN:-}}
if [ -z "$gw" ]; then
    for cand in target/release/gw.exe target/release/gw ./gw.exe ./gw; do
        if [ -f "$cand" ]; then gw=$cand; break; fi
    done
fi
[ -n "$gw" ] && [ -f "$gw" ] || {
    echo "check-windows-emit FAIL: gw binary not found (pass its path)" >&2
    exit 2
}
case "$gw" in /*) ;; *) gw=$PWD/$gw ;; esac

python3_bin=$(command -v python3 || command -v python || true)
[ -n "$python3_bin" ] || {
    echo "check-windows-emit FAIL: python3 needed for the PE check" >&2
    exit 2
}

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-winemit.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

cat > "$work/probe.gw" <<'EOF'
// Windows stages 1-2 probe for the self-hosted emitter:
// header/shim/random plus socket semantics. Every line is
// asserted by selfhost/check-windows-emit.sh on Linux and
// under Wine; only the run_cmd and https lines differ, and
// they differ by naming the stage that is not ported yet.
print("hello from emitted gw")
let total = 0
for i in range(100000) {
    total += len("item-" + str(i))
}
print(total)
print(len(rand_bytes(32)))
print(rand_int(1, 6) >= 1)
let f = rand_float()
print(f >= 0.0 && f < 1.0)
print(write_file("probe-data.txt", "file-ok"))
print(read_file("probe-data.txt"))
print(write_file_atomic("probe-data.txt", "atomic-ok", 420))
print(read_file("probe-data.txt"))
print(make_dir("probe-dir/sub"))
print(write_file("probe-dir/sub/x.txt", "nested"))
print(read_file("probe-dir/sub/x.txt"))
print(rename_file("probe-dir/sub/x.txt", "probe-data.txt"))
print(read_file("probe-data.txt"))
print(delete_file("probe-data.txt"))
print(len(home_dir()) > 0)
print(len(temp_dir()) > 0)
print(len(cwd()) > 0)
print(json_get_int("{\"n\": 42}", "n", -1))
let listener = tcp_listen(0)
let port = tcp_port(listener)
let client = tcp_connect_timeout("127.0.0.1", port, 5000)
let server = tcp_accept(listener)
print(tcp_send(client, bytes("ping-windows")))
print(str(tcp_recv_timeout(server, 64, 5000)))
print(tcp_send(server, bytes("pong-windows")))
print(str(tcp_recv_timeout(client, 64, 5000)))
let reactor = tcp_reactor_new()
print(reactor > 0)
print(tcp_set_nonblocking(server, true))
print(tcp_reactor_add(reactor, server, false))
print(tcp_send_nb(client, bytes("nb")))
let ready = tcp_reactor_wait(reactor, 5000)
print(len(ready) == 2 && ready[0] == server && ready[1] == 1)
print(tcp_recv_nb(server, 64))
print(tcp_recv_nb(server, 64))
print(tcp_reactor_del(reactor, server))
tcp_reactor_close(reactor)
tcp_close(client)
tcp_close(server)
tcp_close(listener)
let job = spawn(fn() -> int {
    sleep_ms(10)
    return 6 * 7
})
print(await job)
let ran = run_cmd(["echo", "subprocess"], 5000, 4096)
print(ran[0])
print(ran[2])
let https = https_request("GET", "http://127.0.0.1/", "", "", 1000, 4096)
print(https)
print("probe done")
EOF

# The shared body; the tail differs by platform, by design.
cat > "$work/expected-body.txt" <<'EOF'
hello from emitted gw
988890
32
true
true
true
file-ok
true
atomic-ok
true
true
nested
true
nested
true
true
true
true
42
12
ping-windows
12
pong-windows
true
true
true
2
true
[6e62]
[]
true
42
EOF
cat "$work/expected-body.txt" > "$work/expected-windows.txt"
cat >> "$work/expected-windows.txt" <<'EOF'
-2
run_cmd unavailable on Windows yet (subprocess port pending)
err(https unavailable: libssl not found (install OpenSSL or set GW_LIBSSL to a bundled libssl))
probe done
EOF
cat "$work/expected-body.txt" > "$work/expected-linux.txt"
cat >> "$work/expected-linux.txt" <<'EOF'
0

err(url must start with https://)
probe done
EOF

cat > "$work/pe_check.py" <<'EOF'
import struct, sys

data = open(sys.argv[1], "rb").read()
def fail(msg):
    print(f"pe-check FAIL: {msg}", file=sys.stderr); sys.exit(1)
if data[:2] != b"MZ":
    fail("missing MZ magic")
pe = struct.unpack_from("<I", data, 0x3C)[0]
if data[pe:pe + 4] != b"PE\0\0":
    fail("missing PE signature")
machine, nsec = struct.unpack_from("<HH", data, pe + 4)
if machine != 0x8664:
    fail(f"machine {machine:#x} is not x86-64 (0x8664)")
opt = pe + 24
if struct.unpack_from("<H", data, opt)[0] != 0x20B:
    fail("optional header is not PE32+")
imp_rva, imp_size = struct.unpack_from("<II", data, opt + 112 + 8)
if not imp_rva:
    fail("no import directory")
sec_off = opt + struct.unpack_from("<H", data, pe + 20)[0]
sections = []
for i in range(nsec):
    off = sec_off + 40 * i
    vsize, vaddr, rawsize, rawptr = struct.unpack_from("<IIII", data, off + 8)
    sections.append((vaddr, max(vsize, rawsize), rawptr))
def rva_to_off(rva):
    for vaddr, size, rawptr in sections:
        if vaddr <= rva < vaddr + size:
            return rawptr + (rva - vaddr)
    fail(f"RVA {rva:#x} outside all sections")
dlls = []
off = rva_to_off(imp_rva)
while True:
    fields = struct.unpack_from("<IIIII", data, off)
    if not any(fields):
        break
    name_off = rva_to_off(fields[3])
    end = data.index(b"\0", name_off)
    dlls.append(data[name_off:end].decode("ascii", "replace"))
    off += 20
print("pe-check imports:", ", ".join(dlls))
lower = [d.lower() for d in dlls]
for need in ("ws2_32.dll", "advapi32.dll", "kernel32.dll"):
    if need not in lower:
        fail(f"{need} not in import table")
if "libwinpthread-1.dll" in lower:
    fail("libwinpthread-1.dll imported; winpthreads must link statically")
print(f"pe-check ok: PE32+ x86-64, {len(data)} bytes")
EOF

run_bounded() {
    if command -v timeout > /dev/null 2>&1; then
        timeout -k 5 600 "$@"
    else
        "$@"
    fi
}

check_output() {
    # $1 = label, $2 = expected file, rest = command; the
    # probe writes files, so each run gets a fresh directory.
    label=$1; expected=$2; shift 2
    run_dir=$work/run-$label
    mkdir -p "$run_dir"
    (cd "$run_dir" && run_bounded "$@" > actual.txt 2> stderr.txt) || {
        echo "check-windows-emit FAIL: $label exited nonzero" >&2
        cat "$run_dir/stderr.txt" >&2
        exit 1
    }
    if ! cmp -s "$expected" "$run_dir/actual.txt"; then
        echo "check-windows-emit FAIL: $label output mismatch" >&2
        diff "$expected" "$run_dir/actual.txt" >&2 || true
        cat "$run_dir/stderr.txt" >&2
        exit 1
    fi
    echo "check-windows-emit $label run ok (exact stdout)"
}

link_flags="-lm -pthread -Wl,-Bstatic -lwinpthread -Wl,-Bdynamic -lws2_32 -ladvapi32"

mingw=$(command -v x86_64-w64-mingw32-gcc || true)
uname_s=$(uname -s 2>/dev/null || echo unknown)

if [ -n "$mingw" ]; then
    echo "check-windows-emit route: cross ($mingw)"
    "$mingw" --version | head -1
    # Linux parity first: gw run, then the emitted C under cc,
    # both byte-identical to the Linux expectation.
    check_output linux-gw "$work/expected-linux.txt" \
        "$gw" run "$work/probe.gw"
    run_bounded "$gw" run selfhost/emit.gw -- "$work/probe.gw" \
        > "$work/probe.c"
    run_bounded cc -O1 -w -o "$work/probe-linux" "$work/probe.c" -lm
    check_output linux-c "$work/expected-linux.txt" "$work/probe-linux"
    # shellcheck disable=SC2086
    run_bounded "$mingw" -std=c99 -w -O1 "$work/probe.c" \
        -o "$work/probe.exe" $link_flags
    echo "check-windows-emit cross link ok: probe.exe"
    "$python3_bin" "$work/pe_check.py" "$work/probe.exe"
    wine_bin=$(command -v wine || command -v wine64 || true)
    if [ -n "$wine_bin" ]; then
        "$wine_bin" --version || true
        check_output wine "$work/expected-windows.txt" \
            "$wine_bin" "$work/probe.exe"
    elif [ "${GW_WINDOWS_EMIT_REQUIRE_RUN:-0}" = 1 ]; then
        echo "check-windows-emit FAIL: .exe linked but wine missing;" >&2
        echo "  GW_WINDOWS_EMIT_REQUIRE_RUN=1 refuses link-only proof" >&2
        exit 1
    else
        echo "check-windows-emit: no wine; .exe linked + PE-checked" \
             "but NOT run (set GW_WINDOWS_EMIT_REQUIRE_RUN=1 to fail)"
    fi
    if [ "${GW_WINDOWS_EMIT_SEED:-0}" = 1 ]; then
        [ -n "$wine_bin" ] || {
            echo "check-windows-emit FAIL: seed proof needs wine" >&2
            exit 1
        }
        gzip -dc selfhost/seed/gwc-seed.c.gz > "$work/seed.c"
        # shellcheck disable=SC2086
        run_bounded "$mingw" -std=c99 -w -O1 "$work/seed.c" \
            -o "$work/gwc.exe" $link_flags
        echo "check-windows-emit cross link ok: gwc.exe (seed C)"
        run_bounded "$wine_bin" "$work/gwc.exe" \
            emit selfhost/gwc.gw > "$work/seed-regen.c"
        cmp -s "$work/seed.c" "$work/seed-regen.c" || {
            echo "check-windows-emit FAIL: Windows gwc emit of" >&2
            echo "  gwc.gw differs from the seed C" >&2
            exit 1
        }
        echo "check-windows-emit wine gwc.exe emit ok" \
             "(seed fixed point byte-identical on Windows)"
    fi
    exit 0
fi

case "$uname_s" in
MINGW*|MSYS*|CYGWIN*)
    echo "check-windows-emit route: native ($uname_s, CC=${CC:-gcc})"
    command -v "${CC:-gcc}" > /dev/null 2>&1 || {
        echo "check-windows-emit FAIL: ${CC:-gcc} not found;" >&2
        echo "  install MinGW-w64 gcc (MSVC cl is not supported)" >&2
        exit 2
    }
    "${CC:-gcc}" --version | head -1
    run_bounded "$gw" run selfhost/emit.gw -- "$work/probe.gw" \
        > "$work/probe.c"
    # shellcheck disable=SC2086
    run_bounded "${CC:-gcc}" -std=c99 -w -O1 "$work/probe.c" \
        -o "$work/probe.exe" $link_flags
    echo "check-windows-emit native link ok: probe.exe"
    "$python3_bin" "$work/pe_check.py" "$work/probe.exe"
    check_output native "$work/expected-windows.txt" "$work/probe.exe"
    exit 0
    ;;
esac

echo "check-windows-emit: no Windows proof route on this host" >&2
echo "  missing: x86_64-w64-mingw32-gcc (cross) and not Windows" >&2
echo "  Ubuntu 24.04: apt install gcc-mingw-w64-x86-64 wine64" >&2
if [ "${GW_WINDOWS_EMIT_ALLOW_SKIP:-0}" = 1 ]; then
    echo "check-windows-emit SKIP (GW_WINDOWS_EMIT_ALLOW_SKIP=1):" \
         "emitted .exe link/run NOT proven here"
    exit 0
fi
exit 2
