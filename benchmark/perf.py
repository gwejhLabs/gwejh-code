"""Runtime benchmark: Gwejh Code vs Go, Python, Node, Rust, PHP, Blood.

Each workload is the idiomatic version in every language and prints the
same checksum, which the harness verifies before timing. Timing is the
median of N runs of the whole process (startup included), after one
warmup run. Gwejh Code is measured twice: the default build (the
payload TinyCC for gwc) and `--release` (a system cc at -O3 when one
is present -- against the payload musl for gwc, so still static --
with the payload TinyCC as gwc's no-cc fallback). Rust has no regex in std and the Blood
std guide lists no regex either, so both are skipped for the regex
workload instead of hand-rolling a matcher. Blood builds a real
package per workload with `blood build --release` (needs `blood` on
PATH plus Clang 16+; BLOOD_CC may point at it). PHP runs the CLI
interpreter, its normal deployment shape.

Usage: python3 benchmark/perf.py [--runs 7] [--only fib,map] [--timeout 20]
       [--compile-runs 5]
Needs: ./gw, ./gwc, or target/release/gw (or GW_BIN=/path/to/gw[c]),
plus go, python3, node, rustc, php, blood on PATH for their columns.
Missing tools are reported and skipped, never faked.

Besides median whole-process time, the harness prints three more
tables for the same built programs: executable size in KiB (a dash
for the interpreted columns, whose script alone is not the runnable
artifact), peak RSS in MiB (median of 3 extra runs via GNU time), and
compile time in ms (median of --compile-runs rebuilds of the same
workload; the source gains a varying trailing comment per rebuild so
content-keyed build caches miss, and the Gwejh builds also run with
GW_NO_CACHE=1, so the number is a full check+emit+cc/link, while
Go's standard-library build cache stays warm as in normal use.
Interpreted columns get a dash: they have no compile step, and their
startup is already inside the runtime table).
The "startup" workload prints 1 and does nothing else, so its time is
process startup plus one line of output. A program that exceeds
--timeout seconds on a run is reported as DNF for that workload and
not retried, instead of hanging the harness; its size is still
printed and its RSS is skipped.
"""

import argparse
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
GW = Path(os.environ["GW_BIN"]) if os.environ.get("GW_BIN") else None
if GW is None:
    for _cand in (ROOT / "target/release/gw", ROOT / "gw", ROOT / "gwc"):
        if _cand.is_file():
            GW = _cand
            break
    else:
        GW = ROOT / "gw"

# workload -> {lang: source}. All print one identical checksum line.
WORKLOADS = {
    "fib": {  # recursive fib(32)
        "gw": """fn fib(n: int) -> int = n < 2 ? n : fib(n - 1) + fib(n - 2)
print(fib(32))
""",
        "go": """package main
import "fmt"
func fib(n int) int { if n < 2 { return n }; return fib(n-1) + fib(n-2) }
func main() { fmt.Println(fib(32)) }
""",
        "py": """def fib(n):
    return n if n < 2 else fib(n - 1) + fib(n - 2)
print(fib(32))
""",
        "js": """function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
console.log(fib(32));
""",
        "rs": """fn fib(n: i64) -> i64 { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }
fn main() { println!("{}", fib(32)); }
""",
    },
    "append": {  # append 500k ints, then sum
        "gw": """let xs: [int] = []
for i in range(500000) { xs = append(xs, i) }
print(sum(xs))
""",
        "go": """package main
import "fmt"
func main() {
	var xs []int
	for i := 0; i < 500000; i++ { xs = append(xs, i) }
	s := 0
	for _, x := range xs { s += x }
	fmt.Println(s)
}
""",
        "py": """xs = []
for i in range(500000):
    xs.append(i)
print(sum(xs))
""",
        "js": """const xs = [];
for (let i = 0; i < 500000; i++) xs.push(i);
let s = 0;
for (const x of xs) s += x;
console.log(s);
""",
        "rs": """fn main() {
    let mut xs: Vec<i64> = Vec::new();
    for i in 0..500000 { xs.push(i); }
    println!("{}", xs.iter().sum::<i64>());
}
""",
    },
    "concat": {  # build a 1 MB string by repeated concatenation
        "gw": """let s = ""
for i in range(100000) { s = s + "abcdefghij" }
print(len(s))
""",
        # Go: strings.Builder is the idiomatic growable buffer; naive
        # s += ... copies the whole string every iteration (quadratic).
        "go": """package main
import ("fmt"; "strings")
func main() {
	var b strings.Builder
	for i := 0; i < 100000; i++ { b.WriteString("abcdefghij") }
	fmt.Println(len(b.String()))
}
""",
        # Python: join is the idiomatic builder; module-level += copies.
        "py": """s = "".join("abcdefghij" for _ in range(100000))
print(len(s))
""",
        "js": """let s = "";
for (let i = 0; i < 100000; i++) s += "abcdefghij";
console.log(s.length);
""",
        "rs": """fn main() {
    let mut s = String::new();
    for _ in 0..100000 { s.push_str("abcdefghij"); }
    println!("{}", s.len());
}
""",
    },
    "regex": {  # find-all over ~63 KB text, 30 passes; total match length
        "gw": """let text = ""
for i in range(3000) { text = text + "abc123 def456 ghi789 " }
let total = 0
for r in range(30) {
    for hit in regex_find_all("[a-z]+[0-9]+", text) { total += len(hit[0]) }
}
print(total)
""",
        "go": """package main
import ("fmt"; "regexp"; "strings")
func main() {
	text := strings.Repeat("abc123 def456 ghi789 ", 3000)
	re := regexp.MustCompile(`[a-z]+[0-9]+`)
	total := 0
	for r := 0; r < 30; r++ {
		for _, m := range re.FindAllString(text, -1) { total += len(m) }
	}
	fmt.Println(total)
}
""",
        "py": """import re
text = "abc123 def456 ghi789 " * 3000
pat = re.compile(r"[a-z]+[0-9]+")
total = 0
for _ in range(30):
    for m in pat.findall(text):
        total += len(m)
print(total)
""",
        "js": """const text = "abc123 def456 ghi789 ".repeat(3000);
const re = /[a-z]+[0-9]+/g;
let total = 0;
for (let r = 0; r < 30; r++) {
  for (const m of text.matchAll(re)) total += m[0].length;
}
console.log(total);
""",
        # rs: no regex in std; skipped on purpose.
    },
    "map": {  # insert 100k string keys, then look every key up
        "gw": """let m: {str: int} = {}
for i in range(100000) { m["k" + str(i)] = i }
let total = 0
for i in range(100000) { total += map_get(m, "k" + str(i), -1) }
print(total)
""",
        "go": """package main
import ("fmt"; "strconv")
func main() {
	m := map[string]int{}
	for i := 0; i < 100000; i++ { m["k"+strconv.Itoa(i)] = i }
	total := 0
	for i := 0; i < 100000; i++ { total += m["k"+strconv.Itoa(i)] }
	fmt.Println(total)
}
""",
        "py": """m = {}
for i in range(100000):
    m["k" + str(i)] = i
total = 0
for i in range(100000):
    total += m.get("k" + str(i), -1)
print(total)
""",
        "js": """const m = new Map();
for (let i = 0; i < 100000; i++) m.set("k" + i, i);
let total = 0;
for (let i = 0; i < 100000; i++) total += m.get("k" + i) ?? -1;
console.log(total);
""",
        "rs": """use std::collections::HashMap;
fn main() {
    let mut m: HashMap<String, i64> = HashMap::new();
    for i in 0..100000 { m.insert(format!("k{}", i), i); }
    let mut total: i64 = 0;
    for i in 0..100000 { total += m.get(&format!("k{}", i)).copied().unwrap_or(-1); }
    println!("{}", total);
}
""",
    },
    "startup": {  # print 1; process startup + one line of output
        "gw": "print(1)\n",
        "go": "package main\nimport \"fmt\"\nfunc main() { fmt.Println(1) }\n",
        "py": "print(1)\n",
        "js": "console.log(1);\n",
        "rs": "fn main() { println!(\"{}\", 1); }\n",
    },
}


# PHP and Blood sources, same checksums as above.
WORKLOADS['fib']["php"] = '<?php\nfunction fib($n) { return $n < 2 ? $n : fib($n - 1) + fib($n - 2); }\necho fib(32), "\\n";\n'
WORKLOADS['append']["php"] = '<?php\n$xs = [];\nfor ($i = 0; $i < 500000; $i++) $xs[] = $i;\necho array_sum($xs), "\\n";\n'
WORKLOADS['concat']["php"] = '<?php\n$s = "";\nfor ($i = 0; $i < 100000; $i++) $s .= "abcdefghij";\necho strlen($s), "\\n";\n'
WORKLOADS['regex']["php"] = '<?php\n$text = str_repeat("abc123 def456 ghi789 ", 3000);\n$total = 0;\nfor ($r = 0; $r < 30; $r++) {\n    preg_match_all("/[a-z]+[0-9]+/", $text, $m);\n    foreach ($m[0] as $hit) $total += strlen($hit);\n}\necho $total, "\\n";\n'
WORKLOADS['map']["php"] = '<?php\n$m = [];\nfor ($i = 0; $i < 100000; $i++) $m["k" . $i] = $i;\n$total = 0;\nfor ($i = 0; $i < 100000; $i++) $total += $m["k" . $i] ?? -1;\necho $total, "\\n";\n'
WORKLOADS['fib']["blood"] = 'namespace bench\npub fn fib(n: i64) -> i64 {\n    if n < 2 { n } else { fib(n - 1) + fib(n - 2) }\n}\npub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {\n    std.sys.Stdio.write_out("${fib(32)}\\n")?\n}\n'
WORKLOADS['append']["blood"] = 'namespace bench\npub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {\n    let xs = Vec.new<i64>()\n    for i in 0..500000 { xs.push(i.to_i64()) }\n    let total: i64 = 0\n    for x in xs { total = total + x }\n    std.sys.Stdio.write_out("${total}\\n")?\n}\n'
WORKLOADS['concat']["blood"] = 'namespace bench\npub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {\n    let s = ""\n    for i in 0..100000 { s.push("abcdefghij") }\n    std.sys.Stdio.write_out("${s.len()}\\n")?\n}\n'
WORKLOADS['map']["blood"] = 'namespace bench\npub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {\n    let m = Map.new<str, i64>()\n    for i in 0..100000 { m.insert("k${i}", i.to_i64()) }\n    let total: i64 = 0\n    for i in 0..100000 { total = total + (m.get("k${i}") ?? 0) }\n    std.sys.Stdio.write_out("${total}\\n")?\n}\n'
WORKLOADS['startup']["php"] = '<?php\necho 1, "\\n";\n'
WORKLOADS['startup']["blood"] = 'namespace bench\npub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {\n    std.sys.Stdio.write_out("1\\n")?\n}\n'

LANGS = ["gw", "gw-release", "go", "py", "js", "rs", "php", "blood"]


def build_all(workload, sources, tmp, compile_runs=5):
    """Return ({lang: argv}, {lang: exe_size}, {lang: compile_ms}).

    Compiled languages are rebuilt compile_runs times (varying trailing
    comment, Gwejh cache disabled) and the median rebuild time is the
    compile column; the last rebuild is the program that gets timed.
    """
    cmds, sizes, compile_ms = {}, {}, {}
    env = dict(os.environ, GOTOOLCHAIN="local", GOPROXY="off", GO111MODULE="off")
    gw_env = dict(os.environ, GW_NO_CACHE="1")

    def timed_build(name, src, ext, argv_for, build_env=None):
        times, exe = [], None
        for i in range(max(1, compile_runs)):
            variant = tmp / f"{workload}-{name}-c{i}.{ext}"
            variant.write_text(src + f"\n// bench compile {i}\n",
                               encoding="utf-8")
            exe = tmp / f"{workload}-{name}-c{i}"
            t0 = time.perf_counter()
            r = subprocess.run(argv_for(variant, exe), capture_output=True,
                               text=True, env=build_env)
            times.append((time.perf_counter() - t0) * 1000)
            if r.returncode != 0:
                print(f"skip {name}/{workload}: build failed\n{r.stderr}")
                return None
        cmds[name] = [str(exe)]
        sizes[name] = exe.stat().st_size
        compile_ms[name] = statistics.median(times)
        return exe

    for lang, src in sources.items():
        ext = {"gw": "gw", "go": "go", "py": "py", "js": "js", "rs": "rs", "php": "php", "blood": "blood"}[lang]
        path = tmp / f"{workload}.{ext}"
        path.write_text(src, encoding="utf-8")
        if lang == "gw":
            if not GW.is_file():
                print("skip gw: compiler not found (./gw, ./gwc, target/release/gw, or GW_BIN)")
                continue
            for name, extra in (("gw", []), ("gw-release", ["--release"])):
                timed_build(name, src, ext,
                            lambda v, e, extra=extra: [str(GW), "build", str(v),
                                                       "-o", str(e), *extra],
                            gw_env)
        elif lang == "go" and shutil.which("go"):
            timed_build("go", src, ext,
                        lambda v, e: ["go", "build", "-o", str(e), str(v)], env)
        elif lang == "rs" and shutil.which("rustc"):
            timed_build("rs", src, ext,
                        lambda v, e: ["rustc", "-O", "-o", str(e), str(v)])
        elif lang == "py":
            cmds["py"] = [sys.executable, "-I", str(path)]
        elif lang == "js" and shutil.which("node"):
            cmds["js"] = ["node", str(path)]
        elif lang == "php" and shutil.which("php"):
            cmds["php"] = ["php", str(path)]
        elif lang == "blood" and shutil.which("blood"):
            pkg = tmp / f"{workload}-blood-pkg"
            pkg.mkdir()
            (pkg / "package.blood").write_text(
                'Package {\n    name: "bench"\n    version: "0.1.0"\n'
                '    entry: "bench.main"\n}\n', encoding="utf-8")
            (pkg / "main.blood").write_text(src, encoding="utf-8")
            r = subprocess.run(["blood", "build", "--release"], cwd=pkg,
                               capture_output=True, text=True, env=os.environ)
            exe = pkg / "bench"
            if r.returncode == 0 and exe.is_file():
                cmds["blood"] = [str(exe)]
                sizes["blood"] = exe.stat().st_size
            else:
                print(f"skip blood/{workload}: build failed\n{r.stdout}{r.stderr}")
    return cmds, sizes, compile_ms


def time_cmd(argv, runs, timeout=20):
    """(median_ms, stdout) after one warmup; raises on nonzero exit.

    Returns (None, None) when a run exceeds timeout seconds: the
    workload is DNF for this language, reported as such, not retried.
    """
    out = None
    times = []
    for i in range(runs + 1):
        t0 = time.perf_counter()
        try:
            r = subprocess.run(argv, capture_output=True, text=True,
                               timeout=timeout)
        except subprocess.TimeoutExpired:
            return None, None
        dt = (time.perf_counter() - t0) * 1000
        if r.returncode != 0:
            raise RuntimeError(f"{argv} exit {r.returncode}: {r.stderr[:300]}")
        out = r.stdout.strip()
        if i > 0:
            times.append(dt)
    return statistics.median(times), out


def peak_rss_kb(argv, reps=3):
    """Median peak RSS (KiB) over reps runs.

    Measured through GNU time (/usr/bin/time -f %M) when present: a
    direct fork+wait4 from this Python process would inherit the
    parent's ru_maxrss high-water mark across exec and report the
    harness's own footprint as a floor for every small program.
    Without GNU time, fall back to fork+wait4 and accept that floor.
    """
    vals = []
    gnu_time = "/usr/bin/time" if os.path.isfile("/usr/bin/time") else None
    for _ in range(reps):
        if gnu_time:
            r = subprocess.run([gnu_time, "-f", "%M", *argv],
                               capture_output=True, text=True, timeout=300)
            if r.returncode != 0:
                raise RuntimeError(f"{argv} failed during RSS run: {r.stderr[:300]}")
            vals.append(int(r.stderr.strip().splitlines()[-1]))
        else:
            pid = os.fork()
            if pid == 0:  # child: silence output, then exec
                devnull = os.open(os.devnull, os.O_WRONLY)
                os.dup2(devnull, 1)
                os.dup2(devnull, 2)
                os.execvp(argv[0], argv)
            _, status, ru = os.wait4(pid, 0)
            if not os.WIFEXITED(status) or os.WEXITSTATUS(status) != 0:
                raise RuntimeError(f"{argv} failed during RSS run: status {status}")
            vals.append(ru.ru_maxrss)
    return statistics.median(vals)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--runs", type=int, default=7)
    ap.add_argument("--only", default="", help="comma list, e.g. fib,map")
    ap.add_argument("--timeout", type=float, default=20,
                    help="per-run timeout in seconds; slower is DNF")
    ap.add_argument("--compile-runs", type=int, default=5,
                    help="rebuilds per compiled workload for the "
                         "compile-time median")
    args = ap.parse_args()
    only = [w for w in args.only.split(",") if w] or list(WORKLOADS)
    for tool in ("go", "node", "rustc", "php", "blood"):
        print(f"{tool}: {shutil.which(tool) or 'not installed'}")
    print(f"gw: {GW} | python: {sys.version.split()[0]} | median of {args.runs} runs, ms")
    print(f"{'workload':9}" + "".join(f"{lang:>12}" for lang in LANGS) + "   checksum")
    with tempfile.TemporaryDirectory(prefix="gw-perf-") as td:
        tmp = Path(td)
        all_sizes, all_rss, all_compile = {}, {}, {}
        for name in only:
            cmds, sizes, compile_ms = build_all(
                name, WORKLOADS[name], tmp, args.compile_runs)
            row, checks = {}, set()
            for lang in LANGS:
                if lang not in cmds:
                    continue
                ms, out = time_cmd(cmds[lang], args.runs, args.timeout)
                row[lang] = ms
                if out is not None:
                    checks.add(out)
            if len(checks) != 1:
                print(f"{name}: CHECKSUM MISMATCH {checks}", file=sys.stderr)
                return 1
            print(f"{name:9}" + "".join(
                f"{row[lang]:12.1f}" if row.get(lang) is not None
                else f"{'DNF':>12}" if lang in row else f"{'-':>12}"
                for lang in LANGS)
                + f"   {checks.pop() if checks else 'no finisher'}")
            all_sizes[name] = sizes
            all_compile[name] = compile_ms
            all_rss[name] = {lang: peak_rss_kb(cmds[lang])
                             for lang in LANGS
                             if lang in cmds and row.get(lang) is not None}
        print("\nexecutable size, KiB (dash = interpreted, no standalone binary)")
        print(f"{'workload':9}" + "".join(f"{lang:>12}" for lang in LANGS))
        for name in only:
            print(f"{name:9}" + "".join(
                f"{all_sizes[name][lang] / 1024:12.1f}"
                if lang in all_sizes[name] else f"{'-':>12}"
                for lang in LANGS))
        print(f"\ncompile time, ms (median of {args.compile_runs} rebuilds, "
              "source varied per rebuild, gw cache disabled; "
              "dash = interpreted, no compile step)")
        print(f"{'workload':9}" + "".join(f"{lang:>12}" for lang in LANGS))
        for name in only:
            print(f"{name:9}" + "".join(
                f"{all_compile[name][lang]:12.1f}"
                if lang in all_compile[name] else f"{'-':>12}"
                for lang in LANGS))
        print("\npeak RSS, MiB (median of 3 runs, GNU time %M)")
        print(f"{'workload':9}" + "".join(f"{lang:>12}" for lang in LANGS))
        for name in only:
            print(f"{name:9}" + "".join(
                f"{all_rss[name][lang] / 1024:12.1f}"
                if lang in all_rss[name] else f"{'-':>12}"
                for lang in LANGS))
    return 0


if __name__ == "__main__":
    sys.exit(main())
