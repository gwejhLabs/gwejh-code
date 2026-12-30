"""Compare reference functions, or test one AI solution on the same cases."""

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory


HERE = Path(__file__).resolve().parent
GW = HERE.parent / "target/release/gw"
if not GW.is_file() and (HERE.parent / "gw").is_file():
    GW = HERE.parent / "gw"


def task(tests, gw, typed, go):
    # Only strip annotations from the signature; both Python versions share the body.
    head = next(line for line in typed.splitlines() if line.startswith("def "))
    plain = re.sub(r"(?: -> |: )(?:list\[int\]|int|str)", "", head)
    return tests, {"gw": gw, "py": typed.replace(head, plain, 1), "py_typed": typed, "go": go}


# Each case is (argument tuple, expected result).
BASELINE = {
    "shopping": task(
        [((12000, 3, 2000), 34000), ((100, 0, 0), 0), ((75, 2, 150), 0)],
        """fn shopping(price, quantity, discount: int) -> int = price * quantity - discount
""",
        """def shopping(price: int, quantity: int, discount: int) -> int:
    return price * quantity - discount
""",
        """func shopping(price, quantity, discount int) int {
\treturn price*quantity - discount
}
""",
    ),
    "remaining": task(
        [((100, [30, 20]), 50), ((90, [90]), 0), ((80, [40, 50]), -10)],
        """fn remaining(bill: int, installments: [int]) -> int = bill - sum(installments)
""",
        """def remaining(bill: int, installments: list[int]) -> int:
    return bill - sum(installments)
""",
        """func remaining(bill int, installments []int) int {
\tfor _, x := range installments {
\t\tbill -= x
\t}
\treturn bill
}
""",
    ),
    "status": task(
        [((0,), "out"), ((1,), "low"), ((4,), "low"), ((5,), "ok"), ((12,), "ok")],
        """fn status(stock: int) -> str {
    if stock == 0 {
        return "out"
    }
    if stock < 5 {
        return "low"
    }
    return "ok"
}
""",
        """def status(stock: int) -> str:
    if stock == 0:
        return "out"
    if stock < 5:
        return "low"
    return "ok"
""",
        """func status(stock int) string {
\tif stock == 0 {
\t\treturn "out"
\t}
\tif stock < 5 {
\t\treturn "low"
\t}
\treturn "ok"
}
""",
    ),
    "income": task(
        [(([20, -3, 0, 7],), 27), (([-4, -2],), 0), (([5],), 5)],
        """fn income(changes: [int]) -> int {
    let s = 0
    for x in changes {
        if x > 0 {
            s = s + x
        }
    }
    return s
}
""",
        """def income(changes: list[int]) -> int:
    return sum(x for x in changes if x > 0)
""",
        """func income(changes []int) int {
\ts := 0
\tfor _, x := range changes {
\t\tif x > 0 {
\t\t\ts += x
\t\t}
\t}
\treturn s
}
""",
    ),
    "peak": task(
        [(([20, -15, 8],), 20), (([-5, 10, 3, -1],), 8), (([-1, -9],), 0), (([7],), 7)],
        """fn peak(changes: [int]) -> int {
    let balance = 0
    let highest = 0
    for x in changes {
        balance = balance + x
        if balance > highest {
            highest = balance
        }
    }
    return highest
}
""",
        """def peak(changes: list[int]) -> int:
    balance = 0
    highest = 0
    for x in changes:
        balance += x
        highest = max(highest, balance)
    return highest
""",
        """func peak(changes []int) int {
\tbalance, highest := 0, 0
\tfor _, x := range changes {
\t\tbalance += x
\t\thighest = max(highest, balance)
\t}
\treturn highest
}
""",
    ),
}


def compact(name, gw, typed=None, go=None):
    # Keep the cases and the already-compact old solutions.
    tests, old = BASELINE[name]
    return task(tests, gw, typed or old["py_typed"], go or old["go"])


TASKS = {
    "shopping": compact(
        "shopping", "fn shopping(price, quantity, discount: int) = price * quantity - discount\n",
    ),
    "remaining": compact(
        "remaining", "fn remaining(bill: int, installments: [int]) = bill - sum(installments)\n",
    ),
    "status": compact(
        "status",
        'fn status(stock: int) = stock == 0 ? "out" : stock < 5 ? "low" : "ok"\n',
        typed='''def status(stock: int) -> str:
    return "out" if stock == 0 else "low" if stock < 5 else "ok"
''',
    ),
    "income": compact(
        "income",
        "fn income(changes: [int]) = sum(x for x in changes if x > 0)\n",
        go="""func income(changes []int) int {
\ts := 0
\tfor _, x := range changes {
\t\ts += max(x, 0)
\t}
\treturn s
}
""",
    ),
    "peak": compact(
        "peak",
        "fn peak(changes: [int]) = max(0, max(cumsum(changes)))\n",
        typed="""from itertools import accumulate


def peak(changes: list[int]) -> int:
    return max(accumulate(changes, initial=0))
""",
    ),
}


def report(tasks, label, count):
    totals = dict.fromkeys(("gw", "py", "py_typed", "go"), 0)
    print(f"\n{label}")
    print(f"{'function':12}" + "".join(f"{lang:>10}" for lang in totals))
    for name, (_, sources) in tasks.items():
        row = {lang: count(src) for lang, src in sources.items()}
        for lang, value in row.items():
            totals[lang] += value
        print(f"{name:12}" + "".join(f"{n:10}" for n in row.values()))
    print(f"{'total':12}" + "".join(f"{n:10}" for n in totals.values()))


def check(name, lang, source):
    tests, _ = TASKS[name]
    expected = "".join(f"{value}\n" for _, value in tests)
    ext = "py" if lang == "py_typed" else lang

    def literal(arg):
        if ext == "go" and isinstance(arg, list):
            return "[]int{" + ", ".join(map(str, arg)) + "}"
        return str(arg)

    calls = [f"{name}({', '.join(map(literal, args))})" for args, _ in tests]
    env = None
    if ext == "go":
        env = dict(os.environ, GOTOOLCHAIN="local", GOPROXY="off", GO111MODULE="off")
        prints = "".join(f"\tfmt.Println({call})\n" for call in calls)
        program = f'package main\nimport "fmt"\n{source}\nfunc main() {{\n{prints}}}\n'
        cmd = ["go", "run"]
    else:
        if ext == "gw" and not GW.is_file():
            sys.exit("Compiler not found: need ./target/release/gw or ./gw")
        program = source + "\n" + "".join(f"print({call})\n" for call in calls)
        cmd = [str(GW), "run"] if ext == "gw" else [sys.executable, "-I"]
    with TemporaryDirectory(dir=HERE) as tmp:
        path = Path(tmp) / f"main.{ext}"
        path.write_text(program, encoding="utf-8")
        result = subprocess.run(
            [*cmd, str(path)], cwd=tmp, env=env, stdin=subprocess.DEVNULL,
            capture_output=True, text=True, timeout=30,
        )
    if result.returncode != 0 or result.stdout != expected:
        print(f"FAIL {lang}/{name}: exit {result.returncode}, expected {expected!r}, got {result.stdout!r}")
        print(result.stderr, file=sys.stderr)
        return False
    print(f"OK {lang}/{name} ({len(tests)} cases)")
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--test", nargs=2, metavar=("TASK", "FILE"), help="test a function in .gw, .py or .go")
    mode.add_argument("--check", nargs="?", const="core", choices=("core", "all", "gw", "py", "go"),
                      help="test references; core = Gwejh Code + Python; all = core + Go")
    parser.add_argument("--baseline", action="store_true", help="use the first reference functions, not the compact versions")
    parser.add_argument("--tiktoken", action="store_true",
                        help="use tiktoken; allow downloading official data if not cached")
    args = parser.parse_args()
    if args.test:
        if args.tiktoken or args.baseline:
            parser.error("--tiktoken and --baseline are only for reference functions, not --test")
        name, filename = args.test
        path = Path(filename)
        if name not in TASKS or path.suffix not in (".gw", ".py", ".go"):
            parser.error(f"tasks: {', '.join(TASKS)}; extensions: .gw, .py, .go")
        return not check(name, path.suffix[1:], path.read_text(encoding="utf-8"))

    tasks = BASELINE if args.baseline else TASKS
    print("Profile: baseline" if args.baseline else "Profile: compact (including required imports)")
    report(tasks, "UTF-8 bytes", lambda s: len(s.encode()))
    if args.tiktoken:
        from importlib.metadata import version

        try:
            import tiktoken
        except ImportError:
            parser.error("--tiktoken needs the tiktoken package installed")
        print(f"\ntiktoken {version('tiktoken')}")
        for name in ("o200k_base", "cl100k_base"):
            enc = tiktoken.get_encoding(name)
            report(tasks, f"Token {name}", lambda s: len(enc.encode_ordinary(s)))
    else:
        report(tasks, "Rough estimate (bytes/4, rounded up), NOT a model token count",
               lambda s: (len(s.encode()) + 3) // 4)
    if args.check:
        failed = False
        for name, (_, sources) in tasks.items():
            for lang, src in sources.items():
                group = "py" if lang == "py_typed" else lang
                if args.check in ("all", group) or (args.check == "core" and group != "go"):
                    failed |= not check(name, lang, src)
        return failed


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, subprocess.TimeoutExpired) as exc:
        sys.exit(f"Cannot run test: {exc}")
