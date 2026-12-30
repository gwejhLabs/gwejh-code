#!/usr/bin/env python3
"""Cross-platform smoke test for a built `gw` binary.

Usage: python3 tools/smoke.py [--gw PATH] [--mode auto|native|frontend]

`native` (Linux/macOS) exercises check/fmt/lsp/wasm/emit-c plus
run/eval/build/--release. `frontend` (Windows) exercises the same
frontend commands and asserts run/build fail with a clear E_BUILD
instead of crashing. `auto` picks frontend on Windows, native
elsewhere. Standard library only; every command is time-bounded.
"""

import argparse
import json
import os
import platform
import subprocess
import sys
import tempfile
from pathlib import Path

HELLO = """\
record User {
    name: str,
    age: int = 0,
    fn greet() -> str = "hello " + self.name
}
let user = User{name: "Rina", age: 20}
print(user.greet())
print(sum(x * x for x in range(1, 5)))
fn risky(n: int) -> int {
    if n < 0 { throw "negative" }
    return n * 2
}
try {
    print(risky(-1))
} catch (e) {
    print("caught:", e)
}
let total = 0
for i in range(3000000) {
    total += len("item-" + str(i))
}
print(total)
"""
# The loop allocates enough short-lived strings to run the
# collector (stack scan) and the throw exercises the runtime's
# own setjmp/longjmp: the two riskiest native-port pieces.
HELLO_OUT = "hello Rina\n30\ncaught: negative\n34888890\n"

WASM = """\
fn fib(n: int) -> int {
    if n < 2 { return n }
    return fib(n - 1) + fib(n - 2)
}
print(fib(20))
"""

FAILURES = []


def run(args, cwd, env, timeout=60, stdin=None):
    return subprocess.run(
        args,
        cwd=cwd,
        env=env,
        input=stdin,
        capture_output=True,
        text=True,
        timeout=timeout,
    )


def check(name, condition, detail=""):
    status = "ok" if condition else "FAIL"
    print(f"smoke {status}: {name}")
    if not condition:
        FAILURES.append(name)
        if detail:
            print(f"  {detail[:2000]}")


def expect(name, proc, stdout=None, code=0, stderr_has=None):
    ok = proc.returncode == code
    if stdout is not None:
        ok = ok and proc.stdout == stdout
    if stderr_has is not None:
        ok = ok and stderr_has in proc.stderr
    check(
        name,
        ok,
        f"exit={proc.returncode} stdout={proc.stdout!r} stderr={proc.stderr!r}",
    )


def lsp_roundtrip(gw, cwd, env):
    messages = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}},
        {"jsonrpc": "2.0", "id": 2, "method": "shutdown", "params": None},
        {"jsonrpc": "2.0", "method": "exit"},
    ]
    payload = b""
    for message in messages:
        body = json.dumps(message).encode()
        payload += b"Content-Length: %d\r\n\r\n%s" % (len(body), body)
    proc = subprocess.run(
        [str(gw), "lsp"],
        cwd=cwd,
        env=env,
        input=payload,
        capture_output=True,
        timeout=30,
    )
    out = proc.stdout.decode("utf-8", "replace")
    check(
        "lsp initialize/shutdown",
        proc.returncode == 0 and "capabilities" in out and "gwejh-code" in out,
        f"exit={proc.returncode} stdout={out!r} stderr={proc.stderr!r}",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gw", default=None, help="path to the gw binary")
    parser.add_argument(
        "--mode",
        choices=["auto", "native", "frontend"],
        default="auto",
        help="native runs programs; frontend asserts E_BUILD (Windows)",
    )
    args = parser.parse_args()

    if args.gw:
        gw = Path(args.gw).resolve()
    else:
        gw = Path("target/release") / ("gw.exe" if os.name == "nt" else "gw")
        gw = gw.resolve()
    if not gw.is_file():
        print(f"smoke FAIL: gw binary not found at {gw}")
        return 1
    mode = args.mode
    if mode == "auto":
        mode = "frontend" if platform.system() == "Windows" else "native"
    print(f"smoke: gw={gw} mode={mode} platform={platform.platform()}")

    env = dict(os.environ)
    with tempfile.TemporaryDirectory(prefix="gw-smoke-") as tmp:
        work = Path(tmp)
        env["GW_CACHE_DIR"] = str(work / "cache")
        (work / "hello.gw").write_text(HELLO)
        (work / "wasm.gw").write_text(WASM)

        proc = run([str(gw), "--version"], work, env)
        check(
            "--version",
            proc.returncode == 0 and proc.stdout.startswith("Gwejh Code "),
            f"exit={proc.returncode} stdout={proc.stdout!r}",
        )
        proc = run([str(gw), "--help"], work, env)
        check(
            "--help",
            proc.returncode == 0 and "gw check" in proc.stdout,
            f"exit={proc.returncode} stdout={proc.stdout!r}",
        )
        expect("check", run([str(gw), "check", "hello.gw"], work, env), stdout="")
        expect(
            "check --json",
            run([str(gw), "check", "hello.gw", "--json"], work, env),
            stdout='{"ok":true}\n',
        )
        # fmt in place, then --check must agree the file is formatted.
        (work / "fmt.gw").write_text("fn main() { print( 1+2 ) }\n")
        expect("fmt", run([str(gw), "fmt", "fmt.gw"], work, env))
        expect(
            "fmt --check",
            run([str(gw), "fmt", "fmt.gw", "--check"], work, env),
        )
        expect("check formatted", run([str(gw), "check", "fmt.gw"], work, env))

        proc = run([str(gw), "wasm", "wasm.gw"], work, env)
        check(
            "wasm emits WAT",
            proc.returncode == 0 and "(module" in proc.stdout,
            f"exit={proc.returncode} stdout={proc.stdout[:500]!r} "
            f"stderr={proc.stderr!r}",
        )
        proc = run([str(gw), "emit-c", "hello.gw"], work, env)
        check(
            "emit-c emits C",
            proc.returncode == 0
            and "int main(int argc" in proc.stdout
            and "gc_init(argc, argv)" in proc.stdout,
            f"exit={proc.returncode} stderr={proc.stderr!r}",
        )
        proc = run([str(gw), "signatures", "hello.gw"], work, env)
        check(
            "signatures",
            proc.returncode == 0 and '"name"' in proc.stdout,
            f"exit={proc.returncode} stdout={proc.stdout!r}",
        )
        lsp_roundtrip(gw, work, env)

        if mode == "native":
            expect(
                "run",
                run([str(gw), "run", "hello.gw"], work, env),
                stdout=HELLO_OUT,
            )
            expect(
                "eval",
                run([str(gw), "eval", "sum(x * x for x in range(1, 5))"], work, env),
                stdout="30\n",
            )
            expect(
                "build",
                run([str(gw), "build", "hello.gw", "-o", "hello-bin"], work, env),
            )
            expect(
                "built binary runs",
                run([str(work / "hello-bin")], work, env),
                stdout=HELLO_OUT,
            )
            expect(
                "build --release",
                run(
                    [str(gw), "build", "hello.gw", "--release", "-o", "hello-rel"],
                    work,
                    env,
                    timeout=180,
                ),
            )
            expect(
                "release binary runs",
                run([str(work / "hello-rel")], work, env),
                stdout=HELLO_OUT,
            )
        else:
            for action in (["run", "hello.gw"], ["build", "hello.gw", "-o", "x"]):
                proc = run([str(gw), *action], work, env)
                check(
                    f"{action[0]} reports E_BUILD",
                    proc.returncode != 0 and "E_BUILD" in proc.stderr,
                    f"exit={proc.returncode} stdout={proc.stdout!r} "
                    f"stderr={proc.stderr!r}",
                )

    if FAILURES:
        print(f"smoke: {len(FAILURES)} failure(s): {', '.join(FAILURES)}")
        return 1
    print("smoke: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
