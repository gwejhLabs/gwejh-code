#!/bin/sh
# Prove the self-hosted emitter's C builds and runs as a
# Windows .exe: stages 1-4 of the seed port (header/shim/
# random, socket semantics, subprocesses, and dynamic
# loading, selfhost/WINDOWS.md).
#
# The probe exercises hello/GC, rand_bytes/rand_int/
# rand_float (RtlGenRandom), file write, atomic write,
# make_dir, rename-over-existing, home/temp/cwd, JSON, a
# TCP loopback echo (WSAPoll readiness), the reactor with
# a nonblocking socket and dontwait send/recv, and
# spawn/await (thread-per-future on Windows). Its last
# operation is an https_request with a non-https URL,
# refused identically on both platforms now that the
# loader itself is ported.
#
# A second probe proves run_cmd itself (stage 3): it
# spawns itself as the child (GW_PROBE_SELF names the
# binary, in the spelling the host needs) and asserts
# argv quoting (spaces, a quote, a trailing backslash, an
# empty item, a tab), exit code with captured stderr,
# missing/empty programs (127/-2), stdin feeding, output
# caps, a 200 KB drain and a 200 KB stdin echo, an
# early-exiting child fed a large stdin, environment
# inheritance after setenv, a timeout with partial output
# (-1), and a timeout that kills a grandchild tree. The
# expected stdout is byte-identical on Linux and Windows.
#
# A third probe proves dynamic loading (stage 4): std:sql
# and std:https load their libraries at the first call
# through gw_dl_open/gw_dl_sym (dlopen/dlsym on POSIX,
# LoadLibraryA/GetProcAddress on Windows), never linked.
# With GW_LIBSSL/GW_LIBSQLITE3 naming libraries that do
# not exist, both platforms print the same named
# unavailable errors and stay alive. With stub libraries
# built here from one C source (a one-row sqlite3 and a
# plaintext libssl over the connected socket: the loader,
# symbol set, and https plumbing, not TLS crypto, which
# the real libssl proves on Linux in check-https-sql.sh),
# sql round-trips a bound value and https_get returns the
# stub server's body, byte-identical on Linux (env-named
# .so) and under Wine (env-named .dll, and again with no
# env at all, the stub DLLs beside the .exe under their
# default names libssl-3-x64.dll and sqlite3.dll).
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
# point, on Windows), check a good program (the checker
# subprocess) and refuse a bad one, and build/run a
# program when a Windows cc is reachable in the Wine
# PATH. That is slow (the seed is ~9 MB of C), so CI
# enables it explicitly. With no Windows cc under Wine
# (the usual cross setup: the MinGW gcc is a Linux ELF),
# build/run must fail naming gcc with exit 127 from the
# spawn, and the script says so instead of claiming the
# build; GW_WINDOWS_EMIT_REQUIRE_CC=1 turns that into a
# failure for hosts that do provide a Windows cc.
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
// Windows stages 1-4 probe for the self-hosted emitter:
// header/shim/random, socket semantics, subprocess spawn
// of a missing program, https URL refusal. Every line is
// asserted byte-identically by
// selfhost/check-windows-emit.sh on Linux and under Wine.
// run_cmd and dynamic loading have their own probes below.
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
let ran = run_cmd(["/no/such/prog-xyz"], 5000, 4096)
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
cat "$work/expected-body.txt" > "$work/expected-linux.txt"
cat >> "$work/expected-linux.txt" <<'EOF'
127

err(url must start with https://)
probe done
EOF
cp "$work/expected-linux.txt" "$work/expected-windows.txt"


# The dynamic-loading probes (stage 4). dlmissing never
# reaches a server: the loader fails first on both
# platforms. dlprobe serves one plaintext HTTP response
# from a spawned thread; the stub libssl passes it through
# the connected socket, so ok(hello) proves the loader,
# the symbol set, and the request/response plumbing.
cat > "$work/dlmissing.gw" <<'EOF'
import "std:https"
import "std:sql"
print(https_get("https://127.0.0.1:1/", 1000, 4096))
print(sql_open(":memory:"))
print("dl missing done")
EOF
cat > "$work/expected-dlmissing.txt" <<'EOF'
err(https unavailable: libssl not found (install OpenSSL or set GW_LIBSSL to a bundled libssl))
err(sql unavailable: libsqlite3 not found (install SQLite or set GW_LIBSQLITE3 to a bundled libsqlite3))
dl missing done
EOF
cat > "$work/dlprobe.gw" <<'EOF'
import "std:https"
import "std:sql"
let listener = tcp_listen(0)
let port = tcp_port(listener)
let server = spawn(fn() -> bool {
    let conn = tcp_accept(listener)
    let req = tcp_recv_timeout(conn, 4096, 5000)
    print(len(req) > 0)
    print(tcp_send(conn, bytes("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello")))
    tcp_close(conn)
    return true
})
print(https_get("https://127.0.0.1:" + str(port) + "/", 5000, 4096))
print(await server)
tcp_close(listener)
let opened = sql_open(":memory:")
if ok db = opened {
    print(db.exec("create table t (x text)"))
    print(db.exec_params("insert into t values (?)", ["halo"]))
    print(db.query("select x from t"))
    db.close()
    print("closed")
} else { print(opened) }
print("dl probe done")
EOF
cat > "$work/expected-dlprobe.txt" <<'EOF'
true
62
ok(hello)
true
true
true
[[halo]]
closed
dl probe done
EOF
cat > "$work/dl-stub.c" <<'EOF'
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <winsock2.h>
#else
#include <sys/socket.h>
#endif
/* sqlite3 stub: one in-memory row, the last bound text. */
static char stub_row[256] = "";
typedef struct { char sql[512]; int stepped; } StubStmt;
int sqlite3_open(const char *name, void **db) {
    (void)name; *db = (void *)1; return 0; }
int sqlite3_exec(void *db, const char *sql, void *cb,
        void *arg, char **err) {
    (void)db; (void)sql; (void)cb; (void)arg; (void)err;
    return 0; }
int sqlite3_close(void *db) { (void)db; return 0; }
int sqlite3_prepare_v2(void *db, const char *sql, int n,
        void **stmt, const char **tail) {
    StubStmt *st = calloc(1, sizeof(*st));
    (void)db; (void)n; (void)tail;
    strncpy(st->sql, sql, sizeof(st->sql) - 1);
    *stmt = st; return 0; }
int sqlite3_step(void *stmt) {
    StubStmt *st = stmt;
    if (strstr(st->sql, "select") && !st->stepped) {
        st->stepped = 1; return 100; }
    return 101; }
int sqlite3_column_count(void *stmt) { (void)stmt; return 1; }
const unsigned char *sqlite3_column_text(void *stmt, int i) {
    (void)stmt; (void)i;
    return (const unsigned char *)stub_row; }
int sqlite3_finalize(void *stmt) { free(stmt); return 0; }
int sqlite3_bind_text(void *stmt, int i, const char *text,
        int n, void *d) {
    (void)stmt; (void)i; (void)d;
    if (n < 0) n = (int)strlen(text);
    if (n > 255) n = 255;
    memcpy(stub_row, text, n); stub_row[n] = 0; return 0; }
int sqlite3_bind_parameter_count(void *stmt) {
    StubStmt *st = stmt; int c = 0;
    for (const char *p = st->sql; *p; p++) if (*p == '?') c++;
    return c; }
long long sqlite3_last_insert_rowid(void *db) {
    (void)db; return 1; }
/* libssl stub: plaintext over the connected socket. Proves
 * the loader, symbol set, and https plumbing, not TLS. */
typedef struct { long long fd; } StubSsl;
const void *TLS_client_method(void) { return (const void *)1; }
void *SSL_CTX_new(const void *m) { (void)m; return calloc(1, 8); }
void SSL_CTX_free(void *ctx) { free(ctx); }
int SSL_CTX_set_default_verify_paths(void *ctx) {
    (void)ctx; return 1; }
void SSL_CTX_set_verify(void *ctx, int mode, void *cb) {
    (void)ctx; (void)mode; (void)cb; }
void *SSL_new(void *ctx) {
    (void)ctx; return calloc(1, sizeof(StubSsl)); }
void SSL_free(void *ssl) { free(ssl); }
int SSL_set_fd(void *ssl, int fd) {
    ((StubSsl *)ssl)->fd = fd; return 1; }
long SSL_ctrl(void *ssl, int cmd, long larg, void *parg) {
    (void)ssl; (void)cmd; (void)larg; (void)parg; return 1; }
int SSL_set1_host(void *ssl, const char *host) {
    (void)ssl; (void)host; return 1; }
int SSL_connect(void *ssl) { (void)ssl; return 1; }
int SSL_read(void *ssl, void *buf, int len) {
    return (int)recv((long long)((StubSsl *)ssl)->fd,
        buf, len, 0); }
int SSL_write(void *ssl, const void *buf, int len) {
    return (int)send((long long)((StubSsl *)ssl)->fd,
        buf, len, 0); }
int SSL_shutdown(void *ssl) { (void)ssl; return 1; }
EOF

# The run_cmd probe: the program is its own child, so the
# same source asserts the same stdout on Linux and
# Windows. GW_PROBE_SELF is set per route by check_output
# through $probe_self (a Windows path under Wine).
cat > "$work/runcmd.gw" <<'EOF'
extern fn gwejh_gw_write_stderr(text: str) -> void
extern fn setenv(name: str, value: str, overwrite: int) -> int

fn show(label: str, result: (int, str, str)) {
    print(label, result[0], "[" + result[1] + "]",
        "[" + result[2] + "]")
}

fn main() {
    let argv = args()
    if len(argv) > 0 {
        let mode = argv[0]
        if mode == "child-args" {
            print(join(slice(argv, 1, len(argv)), "|"))
            return
        }
        if mode == "child-exit3" {
            print("out")
            gwejh_gw_write_stderr("err\n")
            exit(3)
        }
        if mode == "child-cat" {
            while true {
                let line = input()
                if line == "" { break }
                print(line)
            }
            return
        }
        if mode == "child-sleep" {
            write_str("before\n")
            sleep_ms(5000)
            print("after")
            return
        }
        if mode == "child-spawn-sleeper" {
            print("spawning")
            let self = env("GW_PROBE_SELF")
            let r = run_cmd([self, "child-sleep"], 60000, 1024)
            print("spawned", r[0])
            return
        }
        if mode == "child-env" {
            print(env("GW_PROBE_MARKER"))
            return
        }
        if mode == "child-big" {
            print(repeat("y", 200000))
            return
        }
        if mode == "child-exit0" {
            print("early")
            return
        }
    }
    let self = env("GW_PROBE_SELF")
    show("args", run_cmd([self, "child-args", "hi; rm -rf /",
        "a b", "a\"b", "a\\", "", "tab\there"], 5000, 4096))
    show("exit3", run_cmd([self, "child-exit3"], 5000, 4096))
    show("missing", run_cmd(["/no/such/prog-xyz"], 5000, 4096))
    show("missing-bare", run_cmd(["no-such-prog-xyz-213"],
        5000, 4096))
    let empty: [str] = []
    show("empty", run_cmd(empty, 5000, 4096))
    show("empty-prog", run_cmd([""], 5000, 4096))
    show("input", run_cmd_input([self, "child-cat"],
        "hello stdin\nsecond line\n", 5000, 4096))
    show("trunc", run_cmd([self, "child-args", "abcdefghij"],
        5000, 4))
    let big = run_cmd([self, "child-big"], 10000, 300000)
    print("big", big[0], len(big[1]), len(big[2]))
    let bigcap = run_cmd([self, "child-big"], 10000, 1000)
    print("bigcap", bigcap[0], len(bigcap[1]))
    let payload = repeat(repeat("x", 999) + "\n", 200)
    let echoed = run_cmd_input([self, "child-cat"], payload,
        10000, 300000)
    print("catbig", echoed[0], len(echoed[1]),
        echoed[1] == payload)
    let early = run_cmd_input([self, "child-exit0"], payload,
        10000, 4096)
    print("early", early[0], "[" + trim(early[1]) + "]")
    setenv("GW_PROBE_MARKER", "marker-42", 1)
    show("env", run_cmd([self, "child-env"], 5000, 4096))
    let started = now_ms()
    show("timeout", run_cmd([self, "child-sleep"], 300, 4096))
    print("timeout-elapsed-lt-3000", now_ms() - started < 3000)
    let started2 = now_ms()
    show("tree-timeout", run_cmd([self, "child-spawn-sleeper"],
        300, 4096))
    print("tree-elapsed-lt-3000", now_ms() - started2 < 3000)
    print("probe done")
}
EOF
cat > "$work/expected-runcmd.txt" <<'EOF'
args 0 [hi; rm -rf /|a b|a"b|a\||tab	here
] []
exit3 3 [out
] [err
]
missing 127 [] []
missing-bare 127 [] []
empty -2 [] [argv must have 1..256 items]
empty-prog 127 [] []
input 0 [hello stdin
second line
] []
trunc 0 [abcd] []
big 0 200001 0
bigcap 0 1000
catbig 0 200000 true
early 0 [early]
env 0 [marker-42
] []
timeout -1 [before
] [timeout]
timeout-elapsed-lt-3000 true
tree-timeout -1 [spawning
] [timeout]
tree-elapsed-lt-3000 true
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
    (cd "$run_dir" && GW_PROBE_SELF=${probe_self:-} \
        GW_LIBSSL=${probe_libssl:-} \
        GW_LIBSQLITE3=${probe_libsqlite:-} \
        run_bounded "$@" > actual.txt 2> stderr.txt) || {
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
    # run_cmd probe: Linux parity first, then the .exe.
    run_bounded "$gw" run selfhost/emit.gw -- "$work/runcmd.gw" \
        > "$work/runcmd.c"
    run_bounded cc -O1 -w -o "$work/runcmd" "$work/runcmd.c" -lm
    probe_self=$work/runcmd
    check_output linux-runcmd "$work/expected-runcmd.txt" \
        "$work/runcmd"
    probe_self=
    # shellcheck disable=SC2086
    run_bounded "$mingw" -std=c99 -w -O1 "$work/runcmd.c" \
        -o "$work/runcmd.exe" $link_flags
    echo "check-windows-emit cross link ok: runcmd.exe"
    # No PE import assert here: this probe uses no sockets
    # or random, so the linker drops WS2_32/ADVAPI32.
    # Dynamic loading (stage 4): stub libraries from one
    # source, a Linux .so and the two default-name DLLs.
    run_bounded cc -std=c99 -w -O1 -shared -fPIC \
        -o "$work/libdl-stub.so" "$work/dl-stub.c"
    run_bounded "$mingw" -std=c99 -w -O1 -shared \
        -o "$work/libssl-3-x64.dll" "$work/dl-stub.c" -lws2_32
    run_bounded "$mingw" -std=c99 -w -O1 -shared \
        -o "$work/sqlite3.dll" "$work/dl-stub.c" -lws2_32
    echo "check-windows-emit stub libraries ok" \
         "(.so + libssl-3-x64.dll + sqlite3.dll)"
    run_bounded "$gw" run selfhost/emit.gw -- \
        "$work/dlmissing.gw" > "$work/dlmissing.c"
    run_bounded cc -O1 -w -o "$work/dlmissing" \
        "$work/dlmissing.c" -lm
    probe_libssl=$work/no-such-libssl.so
    probe_libsqlite=$work/no-such-libsqlite3.so
    check_output linux-dlmissing \
        "$work/expected-dlmissing.txt" "$work/dlmissing"
    probe_libssl= probe_libsqlite=
    run_bounded "$gw" run selfhost/emit.gw -- \
        "$work/dlprobe.gw" > "$work/dlprobe.c"
    run_bounded cc -O1 -w -o "$work/dlprobe" \
        "$work/dlprobe.c" -lm
    probe_libssl=$work/libdl-stub.so
    probe_libsqlite=$work/libdl-stub.so
    check_output linux-dlprobe \
        "$work/expected-dlprobe.txt" "$work/dlprobe"
    probe_libssl= probe_libsqlite=
    # shellcheck disable=SC2086
    run_bounded "$mingw" -std=c99 -w -O1 "$work/dlmissing.c" \
        -o "$work/dlmissing.exe" $link_flags
    # shellcheck disable=SC2086
    run_bounded "$mingw" -std=c99 -w -O1 "$work/dlprobe.c" \
        -o "$work/dlprobe.exe" $link_flags
    echo "check-windows-emit cross link ok:" \
         "dlmissing.exe + dlprobe.exe"
    wine_bin=$(command -v wine || command -v wine64 || true)
    if [ -n "$wine_bin" ]; then
        "$wine_bin" --version || true
        check_output wine "$work/expected-windows.txt" \
            "$wine_bin" "$work/probe.exe"
        probe_self=$(printf '%s' "$work/runcmd.exe" | \
            sed 's|/|\\|g; s|^\\|Z:\\|')
        check_output wine-runcmd "$work/expected-runcmd.txt" \
            "$wine_bin" "$work/runcmd.exe"
        probe_self=
        win_work=$(printf '%s' "$work" | \
            sed 's|/|\\|g; s|^\\|Z:\\|')
        probe_libssl="$win_work\\no-such-libssl-3-x64.dll"
        probe_libsqlite="$win_work\\no-such-sqlite3.dll"
        check_output wine-dlmissing \
            "$work/expected-dlmissing.txt" \
            "$wine_bin" "$work/dlmissing.exe"
        probe_libssl="$win_work\\libssl-3-x64.dll"
        probe_libsqlite="$win_work\\sqlite3.dll"
        check_output wine-dlprobe-env \
            "$work/expected-dlprobe.txt" \
            "$wine_bin" "$work/dlprobe.exe"
        # No env: the default DLL name lists must find the
        # stub DLLs beside the .exe.
        probe_libssl= probe_libsqlite=
        check_output wine-dlprobe-default \
            "$work/expected-dlprobe.txt" \
            "$wine_bin" "$work/dlprobe.exe"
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
        # gwc check spawns the checker subprocess through
        # run_cmd: a good program passes, a bad one is
        # refused with its diagnostic on stderr.
        printf 'print("hello from gwc build")\n' \
            > "$work/hello.gw"
        printf 'let x: int = "s"\nprint(x)\n' > "$work/bad.gw"
        (cd "$work" && GW_NO_CACHE=1 run_bounded \
            "$wine_bin" "$work/gwc.exe" check hello.gw \
            > gwc-check.out 2> gwc-check.err) || {
            echo "check-windows-emit FAIL: gwc.exe check" \
                 "hello.gw under Wine" >&2
            cat "$work/gwc-check.err" >&2
            exit 1
        }
        echo "check-windows-emit wine gwc.exe check ok" \
             "(checker subprocess through run_cmd)"
        if (cd "$work" && GW_NO_CACHE=1 run_bounded \
            "$wine_bin" "$work/gwc.exe" check bad.gw \
            > gwc-check-bad.out 2> gwc-check-bad.err); then
            echo "check-windows-emit FAIL: gwc.exe check" \
                 "bad.gw passed under Wine" >&2
            exit 1
        fi
        grep -q E211 "$work/gwc-check-bad.err" || {
            echo "check-windows-emit FAIL: gwc.exe check" \
                 "bad.gw diagnostic not on stderr" >&2
            cat "$work/gwc-check-bad.out" >&2
            cat "$work/gwc-check-bad.err" >&2
            exit 1
        }
        echo "check-windows-emit wine gwc.exe check refusal ok"
        # gwc build/run spawn a cc. With a Windows cc in
        # the Wine PATH they must build and run the
        # program; without one (the cross setup) they must
        # fail naming gcc with the spawn's 127, which this
        # script reports as the unproven remainder instead
        # of claiming the build.
        build_rc=0
        (cd "$work" && GW_NO_CACHE=1 run_bounded \
            "$wine_bin" "$work/gwc.exe" build hello.gw \
            -o hello-built.exe \
            > gwc-build.out 2> gwc-build.err) || build_rc=$?
        if [ "$build_rc" = 0 ]; then
            (cd "$work" && run_bounded "$wine_bin" \
                "$work/hello-built.exe" \
                > hello-built.out 2> hello-built.err) || {
                echo "check-windows-emit FAIL: built" \
                     "hello-built.exe under Wine" >&2
                cat "$work/hello-built.err" >&2
                exit 1
            }
            grep -qx 'hello from gwc build' \
                "$work/hello-built.out" || {
                echo "check-windows-emit FAIL: built program" \
                     "output mismatch" >&2
                cat "$work/hello-built.out" >&2
                exit 1
            }
            (cd "$work" && GW_NO_CACHE=1 run_bounded \
                "$wine_bin" "$work/gwc.exe" run hello.gw \
                > gwc-run.out 2> gwc-run.err) || {
                echo "check-windows-emit FAIL: gwc.exe run" \
                     "hello.gw under Wine" >&2
                cat "$work/gwc-run.err" >&2
                exit 1
            }
            grep -qx 'hello from gwc build' \
                "$work/gwc-run.out" || {
                echo "check-windows-emit FAIL: gwc run" \
                     "output mismatch" >&2
                cat "$work/gwc-run.out" >&2
                exit 1
            }
            echo "check-windows-emit wine gwc.exe build+run ok"
        elif [ "${GW_WINDOWS_EMIT_REQUIRE_CC:-0}" = 1 ]; then
            echo "check-windows-emit FAIL: gwc.exe build" \
                 "failed and GW_WINDOWS_EMIT_REQUIRE_CC=1" >&2
            cat "$work/gwc-build.err" >&2
            exit 1
        else
            grep -q gcc "$work/gwc-build.err" && \
                grep -q 127 "$work/gwc-build.err" || {
                echo "check-windows-emit FAIL: gwc.exe build" \
                     "failed without naming the missing cc" >&2
                cat "$work/gwc-build.out" >&2
                cat "$work/gwc-build.err" >&2
                exit 1
            }
            echo "check-windows-emit wine gwc.exe build" \
                 "reached the cc spawn and failed naming" \
                 "gcc (exit 127): no Windows cc in the" \
                 "Wine PATH, build/run NOT proven here"
        fi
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
    run_bounded "$gw" run selfhost/emit.gw -- "$work/runcmd.gw" \
        > "$work/runcmd.c"
    # shellcheck disable=SC2086
    run_bounded "${CC:-gcc}" -std=c99 -w -O1 "$work/runcmd.c" \
        -o "$work/runcmd.exe" $link_flags
    echo "check-windows-emit native link ok: runcmd.exe"
    # No PE import assert here: this probe uses no sockets
    # or random, so the linker drops WS2_32/ADVAPI32.
    if command -v cygpath > /dev/null 2>&1; then
        probe_self=$(cygpath -w "$work/runcmd.exe")
    else
        probe_self=$work/runcmd.exe
    fi
    check_output native-runcmd "$work/expected-runcmd.txt" \
        "$work/runcmd.exe"
    probe_self=
    # Dynamic loading (stage 4): stub DLLs under their
    # default names beside the .exe, and the missing-env
    # errors. The env-named success route is proven under
    # Wine; a Git Bash path is not a LoadLibrary path.
    run_bounded "${CC:-gcc}" -std=c99 -w -O1 -shared \
        -o "$work/libssl-3-x64.dll" "$work/dl-stub.c" -lws2_32
    run_bounded "${CC:-gcc}" -std=c99 -w -O1 -shared \
        -o "$work/sqlite3.dll" "$work/dl-stub.c" -lws2_32
    run_bounded "$gw" run selfhost/emit.gw -- \
        "$work/dlmissing.gw" > "$work/dlmissing.c"
    # shellcheck disable=SC2086
    run_bounded "${CC:-gcc}" -std=c99 -w -O1 \
        "$work/dlmissing.c" -o "$work/dlmissing.exe" $link_flags
    probe_libssl=no-such-libssl-3-x64.dll
    probe_libsqlite=no-such-sqlite3.dll
    check_output native-dlmissing \
        "$work/expected-dlmissing.txt" "$work/dlmissing.exe"
    probe_libssl= probe_libsqlite=
    run_bounded "$gw" run selfhost/emit.gw -- \
        "$work/dlprobe.gw" > "$work/dlprobe.c"
    # shellcheck disable=SC2086
    run_bounded "${CC:-gcc}" -std=c99 -w -O1 \
        "$work/dlprobe.c" -o "$work/dlprobe.exe" $link_flags
    check_output native-dlprobe-default \
        "$work/expected-dlprobe.txt" "$work/dlprobe.exe"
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
