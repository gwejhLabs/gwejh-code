#!/usr/bin/env python3
"""Differential CLI test: Rust `gw` vs self-hosted `gwc`.

Runs the same argv (and stdin) against both compilers in a
scratch directory and compares exit code, stdout, and stderr
after normalizing scratch paths. Intentional surface
differences (gwc-only commands/flags, help text) are listed
as KNOWN with a reason; anything else that differs is a DIFF
and fails the run. Every invocation is bounded by a timeout;
run/build success paths are kept to a handful because they
invoke a C compiler.

Usage: python3 tools/cli-diff.py [GW] [GWC]
Defaults: ./target/release/gw and ./gwc (or ./gw).
"""
import os
import subprocess
import sys
import tempfile

TIMEOUT = 20

FIXTURES = {
    "ok.gw": 'fn main() {\n    print("hi")\n}\n',
    "lib.gw": "fn add(a: int, b: int) -> int {\n    return a + b\n}\n",
    "bad.gw": 'fn main() {\n    let x: int = "s"\n    print(x)\n}\n',
    "parse.gw": "fn main( {\n",
    "empty.gw": "",
    "bom.gw": "\ufeff" + 'fn main() {\n    print("hi")\n}\n',
    "unfmt.gw": 'fn main() { print("hi") }\n',
    "testok.gw": "fn main() {\n    assert_eq(1, 1)\n}\n",
    "testbad.gw": "fn main() {\n    assert_eq(1, 2)\n}\n",
    "args.gw": "fn main() {\n    print(args())\n}\n",
    "hdr.h": "int add(int a, int b);\n",
    "comp.wat": "(component)\n",
    "tri.gw": 'fn main() {\n    print("a??/b ??= c??(d")\n}\n',
    "fs.gw": 'fn main() {\n    print(write_file("o.txt", "hi"))\n'
             '    print(read_file("o.txt"))\n}\n',
}

# Checker programs: unknown-typed holes and match coverage.
# Compared through `check` and `check --json`.
CHECK_PROGRAMS = {
    "match-enum-missing": """
enum Color { Red, Blue }
fn main() {
    let c = Color.Red
    match c {
        case Color.Red { print("r") }
    }
}
""",
    "match-enum-dup": """
enum Color { Red, Blue }
fn main() {
    let c = Color.Red
    match c {
        case Color.Red { print("r") }
        case Color.Red { print("r2") }
        case Color.Blue { print("b") }
    }
}
""",
    "match-bool-missing": """
fn main() {
    match true {
        case true { print("t") }
    }
}
""",
    "match-optional-missing": """
fn main() {
    let x: int? = 3
    match x {
        case some(v) { print(v) }
    }
}
""",
    "match-wrong-enum": """
enum Color { Red, Blue }
enum Size { Small, Big }
fn main() {
    let c = Color.Red
    match c {
        case Size.Small { print("s") }
        else { print("e") }
    }
}
""",
    "match-int-literal": """
fn main() {
    match 3 {
        case 3 { print("three") }
        else { print("other") }
    }
}
""",
    "unknown-lambda-param": """
fn main() {
    let f = fn(x: int) -> int { return x + 1 }
    print(f("s"))
}
""",
    "unknown-generic-never-called": """
fn id[T](x: T) -> T {
    return x + 1
}
fn main() {
    print("hi")
}
""",
    "unknown-generic-called-str": """
fn id[T](x: T) -> T {
    return x + 1
}
fn main() {
    print(id("s"))
}
""",
    "unknown-field-of-call": """
fn make() {
    return 3
}
fn main() {
    print(make().field)
}
""",
    "unknown-index-of-int": """
fn main() {
    let x = 3
    print(x[0])
}
""",
    "unknown-call-of-int": """
fn main() {
    let x = 3
    print(x())
}
""",
    "unknown-await-int": """
async fn main() {
    let x = await 3
    print(x)
}
""",
    "unknown-destructure-int": """
fn main() {
    let [a, b] = 3
    print(a)
}
""",
    "unknown-method-of-int": """
fn main() {
    let x = 3
    print(x.frobnicate())
}
""",
    "unknown-compare-mixed": """
fn main() {
    print(1 < "s")
}
""",
    "unknown-assign-through-index": """
fn main() {
    let xs = [1, 2]
    xs[0] = "s"
    print(xs)
}
""",
    "unknown-map-value-mixed": """
fn main() {
    let m = {"a": 1}
    m["b"] = "s"
    print(m)
}
""",
    "match-result-missing": """
fn main() {
    let x: int! = ok(3)
    match x {
        case ok(v) { print(v) }
    }
}
""",
    "match-optional-none-only": """
fn main() {
    let x: int? = none
    match x {
        case none { print("n") }
    }
}
""",
    "match-else-only": """
fn main() {
    match 3 {
        else { print("e") }
    }
}
""",
    "match-float": """
fn main() {
    match 1.5 {
        case 1.5 { print("f") }
        else { print("e") }
    }
}
""",
    "unknown-optional-arith": """
fn main() {
    let x: int? = 3
    print(x + 1)
}
""",
    "unknown-record-missing-field": """
record P { x: int, y: int }
fn main() {
    let p = P{x: 1}
    print(p.x)
}
""",
    "unknown-record-extra-field": """
record P { x: int }
fn main() {
    let p = P{x: 1, z: 2}
    print(p.x)
}
""",
    "unknown-enum-payload-type": """
enum E { A(int), B }
fn main() {
    let e = E.A("s")
    print(e)
}
""",
    "unknown-return-through-lambda": """
fn main() {
    let f = fn(x: int) -> int { return "s" }
    print(f(1))
}
""",
}

# (name, argv, stdin, known-reason or None)
# {f} placeholders are fixture names substituted with paths.
CASES = [
    ("no-args", [], None, "help text differs by design"),
    ("help", ["--help"], None, "help text differs by design"),
    ("help-short", ["-h"], None, "help text differs by design"),
    ("help-word", ["help"], None, "gwc-only help word"),
    ("help-extra", ["--help", "x"], None, None),
    ("version", ["--version"], None, None),
    ("version-short", ["-V"], None, None),
    ("version-extra", ["--version", "x"], None, None),
    ("licenses", ["--licenses"], None, None),
    ("licenses-extra", ["--licenses", "x"], None, None),
    ("guide", ["guide"], None, None),
    ("guide-mini", ["guide", "--mini"], None, None),
    ("guide-bad", ["guide", "--bogus"], None, None),
    ("guide-extra", ["guide", "--mini", "x"], None, None),
    ("unknown-cmd", ["frobnicate"], None, None),
    ("unknown-cmd-file", ["frobnicate", "{ok.gw}"], None, None),
    ("empty-cmd", [""], None, None),
    ("dash-cmd", ["-"], None, None),
    ("lsp-extra", ["lsp", "x"], None, None),
    ("lex", ["lex", "{ok.gw}"], None, "gwc-only lex command"),
    ("emit", ["emit", "{ok.gw}"], None, "gwc-only emit command"),
    ("emit-wasm", ["emit-wasm", "{ok.gw}"], None, "gwc-only emit-wasm command"),
]

for cmd in ["check", "run", "test", "build", "emit-c", "ast",
            "signatures", "wasm", "fmt", "fuzz"]:
    CASES += [
        (f"{cmd}-missing-input", [cmd], None, None),
        (f"{cmd}-missing-file", [cmd, "nope.gw"], None, None),
        (f"{cmd}-dir-input", [cmd, "."], None, None),
        (f"{cmd}-bogus-flag", [cmd, "--bogus", "{ok.gw}"], None, None),
        (f"{cmd}-extra", [cmd, "{ok.gw}", "extra"], None,
         "gwc-only positional build output" if cmd == "build"
         else None),
    ]

CASES += [
    ("check-ok", ["check", "{ok.gw}"], None, None),
    ("check-bad", ["check", "{bad.gw}"], None, None),
    ("check-parse", ["check", "{parse.gw}"], None, None),
    ("check-empty", ["check", "{empty.gw}"], None, None),
    ("check-bom", ["check", "{bom.gw}"], None, None),
    ("check-lib-nomain", ["check", "{lib.gw}"], None, None),
    ("check-lib-flag", ["check", "--lib", "{lib.gw}"], None, None),
    ("check-lib-after", ["check", "{lib.gw}", "--lib"], None, None),
    ("check-json-ok", ["check", "--json", "{ok.gw}"], None, None),
    ("check-json-bad", ["check", "--json", "{bad.gw}"], None, None),
    ("check-json-missing", ["check", "--json", "nope.gw"], None, None),
    ("check-json-noinput", ["check", "--json"], None, None),
    ("check-json-bogus", ["check", "--json", "--bogus"], None, None),
    ("check-json-repeat", ["check", "--json", "--json", "{ok.gw}"], None, None),
    ("check-lib-repeat", ["check", "--lib", "--lib", "{lib.gw}"], None, None),
    ("check-strict", ["check", "--strict-effects", "{ok.gw}"], None, None),
    ("check-strict-repeat",
     ["check", "--strict-effects", "--strict-effects", "{ok.gw}"], None, None),
    ("check-release-flag", ["check", "--release", "{ok.gw}"], None, None),
    ("check-allow-flag", ["check", "--allow=none", "{ok.gw}"], None, None),
    ("check-stdin", ["check", "-"], FIXTURES["ok.gw"], None),
    ("check-stdin-bad", ["check", "-"], FIXTURES["bad.gw"], None),
    ("check-stdin-empty", ["check", "-"], "", None),
    ("ast-ok", ["ast", "{ok.gw}"], None, None),
    ("ast-bad", ["ast", "{parse.gw}"], None, None),
    ("ast-stdin", ["ast", "-"], FIXTURES["ok.gw"], None),
    ("signatures-ok", ["signatures", "{lib.gw}"], None, None),
    ("signatures-bad", ["signatures", "{parse.gw}"], None, None),
    ("wasm-ok", ["wasm", "{ok.gw}"], None,
     "gwc WAT is a superset (exception globals)"),
    ("wasm-bad", ["wasm", "{bad.gw}"], None,
     "wasm error wording differs (checker vs subset)"),
    ("emit-c-stdout", ["emit-c", "{ok.gw}"], None, "C text differs by design"),
    ("emit-c-bad", ["emit-c", "{bad.gw}"], None, None),
    ("emit-c-o-missing", ["emit-c", "{ok.gw}", "-o"], None, None),
    ("emit-c-json-flag", ["emit-c", "--json", "{ok.gw}"], None, None),
    ("fmt-check-ok", ["fmt", "--check", "{ok.gw}"], None, None),
    ("fmt-check-unfmt", ["fmt", "--check", "{unfmt.gw}"], None, None),
    ("fmt-check-after", ["fmt", "{unfmt.gw}", "--check"], None, None),
    ("fmt-parse-bad", ["fmt", "--check", "{parse.gw}"], None, None),
    ("fmt-repeat-check", ["fmt", "--check", "--check", "{ok.gw}"], None, None),
    ("fuzz-small", ["fuzz", "{ok.gw}", "20"], None, "mutation engines differ"),
    ("fuzz-zero", ["fuzz", "{ok.gw}", "0"], None, None),
    ("fuzz-negative", ["fuzz", "{ok.gw}", "-5"], None, None),
    ("fuzz-nonnum", ["fuzz", "{ok.gw}", "abc"], None, None),
    ("fuzz-extra", ["fuzz", "{ok.gw}", "5", "6"], None, None),
    ("eval-ok", ["eval", "1 + 2"], None, None),
    ("eval-str", ["eval", '"hi"'], None, None),
    ("eval-bad", ["eval", "1 +"], None, None),
    ("eval-type-bad", ["eval", '1 + "s"'], None, None),
    ("eval-empty", ["eval", ""], None, None),
    ("eval-missing", ["eval"], None, None),
    ("eval-dash-expr", ["eval", "-3 + 1"], None, None),
    ("eval-args", ["eval", "args()", "--", "a", "b"], None, None),
    ("eval-strict", ["eval", "--strict-effects", "1 + 2"], None, None),
    ("eval-bogus-flag", ["eval", "--bogus", "1"], None, None),
    ("test-ok", ["test", "{testok.gw}"], None, None),
    ("test-bad", ["test", "{testbad.gw}"], None, None),
    ("test-args", ["test", "{args.gw}", "--", "x"], None, None),
    ("run-ok", ["run", "{ok.gw}"], None, None),
    ("run-bad", ["run", "{bad.gw}"], None, None),
    ("run-args", ["run", "{args.gw}", "--", "a", "--bogus"], None, None),
    ("run-bare-extra", ["run", "{ok.gw}", "extra"], None, None),
    ("run-allow-none", ["run", "--allow=none", "{ok.gw}"], None, None),
    ("run-allow-space", ["run", "--allow", "none", "{ok.gw}"], None, None),
    ("run-allow-bogus", ["run", "--allow=bogus", "{ok.gw}"], None, None),
    ("run-allow-empty", ["run", "--allow=", "{ok.gw}"], None, None),
    ("run-allow-none-mix", ["run", "--allow=none,fs", "{ok.gw}"], None, None),
    ("run-allow-missing-val", ["run", "{ok.gw}", "--allow"], None, None),
    ("run-release-flag", ["run", "--release", "{ok.gw}"], None, None),
    ("run-no-check", ["run", "--no-check", "{ok.gw}"], None,
     "gwc-only --no-check flag"),
    ("run-static", ["run", "--static", "{ok.gw}"], None,
     "gwc-only --static flag"),
    ("build-compiler-entry",
     ["build", "--compiler-entry", "{ok.gw}", "-o", "ce-bin"],
     None, "gwc-only --compiler-entry flag"),
    ("run-compiler-entry",
     ["run", "--compiler-entry", "{ok.gw}"], None, None),
    ("build-o-missing", ["build", "{ok.gw}", "-o"], None, None),
    ("build-target-missing", ["build", "{ok.gw}", "--target"], None, None),
    ("build-target-bogus", ["build", "{ok.gw}", "--target", "bogus"], None, None),
    ("build-target-eq", ["build", "{ok.gw}", "--target=aarch64"], None, None),
    ("build-release-repeat",
     ["build", "--release", "--release", "{ok.gw}"], None, None),
    ("build-allow-flag", ["build", "--allow=none", "{ok.gw}"], None, None),
    ("build-json-flag", ["build", "--json", "{ok.gw}"], None, None),
    ("build-positional-out", ["build", "{ok.gw}", "out-bin"], None,
     "gwc-only positional build output"),
    ("bindgen-missing", ["bindgen"], None, None),
    ("bindgen-missing-file", ["bindgen", "nope.wit"], None, None),
    ("bindgen-header", ["bindgen", "{hdr.h}"], None, None),
    ("bindgen-validate-ok", ["bindgen", "--validate", "{comp.wat}"], None, None),
    ("bindgen-validate-missing", ["bindgen", "--validate"], None, None),
    ("bindgen-bogus-flag", ["bindgen", "--bogus", "{hdr.h}"], None, None),
    ("pkg-noargs", ["pkg"], None, None),
    ("pkg-bogus", ["pkg", "frobnicate"], None, None),
    ("pkg-list", ["pkg", "list"], None, None),
    ("pkg-search", ["pkg", "search"], None, None),
    ("pkg-init-extra", ["pkg", "init", "a", "b"], None, None),
    ("pkg-publish-noreg", ["pkg", "publish"], None, None),
    ("build-ok-o", ["build", "{ok.gw}", "-o", "out-bin"], None,
     "payload builds announce success; gw is silent"),
    ("build-bad-o", ["build", "{bad.gw}", "-o", "out-bin"], None, None),
    ("fmt-inplace", ["fmt", "{unfmt.gw}"], None, None),
    ("fmt-inplace-bad", ["fmt", "{parse.gw}"], None, None),
    ("pkg-init", ["pkg", "init"], None, None),
    ("pkg-add-missing", ["pkg", "add"], None, None),
    ("check-json-lib", ["check", "--json", "--lib", "{lib.gw}"], None, None),
    ("check-json-lib-bad", ["check", "--json", "--lib", "{bad.gw}"], None, None),
    ("run-stdin", ["run", "-"], FIXTURES["ok.gw"], None),
    ("signatures-stdin", ["signatures", "-"], FIXTURES["lib.gw"], None),
    ("bindgen-component", ["bindgen", "--component", "{hdr.h}"], None, None),
    ("bindgen-o-missing", ["bindgen", "{hdr.h}", "-o"], None, None),
    ("eval-sep-only", ["eval", "--", "1"], None, None),
    ("check-sep", ["check", "--", "{ok.gw}"], None, None),
    ("trigraph-run", ["run", "{tri.gw}"], None, None),
    ("trigraph-check", ["check", "{tri.gw}"], None, None),
]


# An inherited GW_SANDBOX_ALLOW marker (the grant a parent
# program was run under) must never sandbox the compiler
# itself, empty, partial, or invalid -- gw ignores it and
# a compiler-entry gwc scrubs it before main -- while the
# program the compiler runs stays confined by exactly the
# --allow grant (or unrestricted without one, the marker
# cleared), never by the inherited value.
ENV_CASES = [
    ("marker-empty-version", ["--version"],
     {"GW_SANDBOX_ALLOW": ""}, None),
    ("marker-fs-check", ["check", "ok.gw"],
     {"GW_SANDBOX_ALLOW": "fs"}, None),
    ("marker-bogus-version", ["--version"],
     {"GW_SANDBOX_ALLOW": "bogus"}, None),
    ("marker-bogus-check", ["check", "ok.gw"],
     {"GW_SANDBOX_ALLOW": "bogus"}, None),
    ("marker-full-check", ["check", "ok.gw"],
     {"GW_SANDBOX_ALLOW": "fs,net,env,process"}, None),
    ("marker-empty-run-plain", ["run", "fs.gw"],
     {"GW_SANDBOX_ALLOW": ""}, None),
    ("marker-fs-run-allow-none",
     ["run", "--allow=none", "fs.gw"],
     {"GW_SANDBOX_ALLOW": "fs"}, None),
    ("marker-empty-run-allow-fs",
     ["run", "--allow=fs", "fs.gw"],
     {"GW_SANDBOX_ALLOW": ""}, None),
]


def run_one(binary, argv, stdin, cwd, extra_env=None):
    try:
        proc = subprocess.run(
            [binary] + argv, input=stdin, capture_output=True,
            text=True, timeout=TIMEOUT, cwd=cwd,
            env={**{k: v for k, v in os.environ.items()
                    if k != "GW_SANDBOX_ALLOW"},
                 **(extra_env or {})})
        return proc.returncode, proc.stdout, proc.stderr
    except subprocess.TimeoutExpired:
        return "timeout", "", ""


def normalize(text, cwd):
    return text.replace(cwd + "/", "").replace(cwd, ".")


def main():
    gw = os.path.abspath(sys.argv[1]) if len(sys.argv) > 1 \
        else os.path.abspath("target/release/gw")
    gwc = os.path.abspath(sys.argv[2]) if len(sys.argv) > 2 \
        else os.path.abspath("gwc")
    diffs = []
    known = 0
    total = 0
    with tempfile.TemporaryDirectory(prefix="gw-cli-diff-") as root:
        # Each compiler gets its own scratch copy so in-place
        # commands (fmt, build -o, pkg init) cannot interfere.
        cwds = {}
        for tag in ("gw", "gwc"):
            cwd = os.path.join(root, tag)
            os.mkdir(cwd)
            cwds[tag] = cwd
            for name, text in FIXTURES.items():
                with open(os.path.join(cwd, name), "w") as fh:
                    fh.write(text)
            for name, src in CHECK_PROGRAMS.items():
                with open(os.path.join(cwd, f"chk-{name}.gw"), "w") as fh:
                    fh.write(src)
        cases = list(CASES)
        for name in CHECK_PROGRAMS:
            fname = f"chk-{name}.gw"
            cases.append((f"check-{name}", ["check", fname], None, None))
            cases.append((f"check-json-{name}",
                          ["check", "--json", fname], None, None))
        for name, argv, env, reason in ENV_CASES:
            cases.append((name, argv, None, reason, env))
        for case in cases:
            name, argv, stdin, reason = case[:4]
            extra_env = case[4] if len(case) > 4 else None
            argv = [a[1:-1] if a.startswith("{") and a.endswith("}")
                    else a for a in argv]
            total += 1
            got_gw = run_one(gw, argv, stdin, cwds["gw"], extra_env)
            got_gwc = run_one(gwc, argv, stdin, cwds["gwc"], extra_env)
            norm = lambda r: (r[0], normalize(r[1], root),
                              normalize(r[2], root))
            if norm(got_gw) == norm(got_gwc):
                continue
            if reason:
                known += 1
                continue
            diffs.append((name, argv, norm(got_gw), norm(got_gwc)))
    for name, argv, a, b in diffs:
        print(f"DIFF {name}: {argv}")
        print(f"  gw : exit={a[0]} stdout={a[1][:300]!r} "
              f"stderr={a[2][:300]!r}")
        print(f"  gwc: exit={b[0]} stdout={b[1][:300]!r} "
              f"stderr={b[2][:300]!r}")
    print(f"{total} cases: {total - known - len(diffs)} match, "
          f"{known} known-different, {len(diffs)} diff")
    return 1 if diffs else 0


if __name__ == "__main__":
    sys.exit(main())
