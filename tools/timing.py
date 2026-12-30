"""Measure wall time, including process startup. No model or network needed."""
import argparse
import statistics
import subprocess
import tempfile
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--gw", type=Path, default=ROOT / "gw")
parser.add_argument("--repeat", type=int, default=25)
parser.add_argument("--release", action="store_true", help="compare optional system CC")
args = parser.parse_args()
if args.repeat < 1:
    parser.error("--repeat must be positive")
gw = args.gw.resolve(strict=True)


def measure(label, cmd, expected=b""):
    elapsed = []
    for _ in range(args.repeat + 1):
        start = time.perf_counter_ns()
        result = subprocess.run(cmd, check=True, stdout=subprocess.PIPE)
        elapsed.append((time.perf_counter_ns() - start) / 1e6)
        if result.stdout != expected:
            raise SystemExit(f"Unexpected output for {label}: {result.stdout!r}")
    print(f"{label:24} {statistics.median(elapsed[1:]):8.3f} ms")


print(f"{gw}: {gw.stat().st_size} B; median of {args.repeat}, 1 warm-up")
with tempfile.TemporaryDirectory() as tmp:
    source = Path(tmp) / "hello.gw"
    source.write_text('print("Hello World!")\n', encoding="utf-8")
    app = Path(tmp) / "hello"
    measure("check", [gw, "check", source])
    measure("run (build + execute)", [gw, "run", source], b"Hello World!\n")
    for mode in ([[], ["--release"]] if args.release else [[]]):
        backend = "cc -O2" if mode else "TinyCC"
        measure(f"build ({backend})", [gw, "build", source, "-o", app, *mode])
        measure(f"app ({backend})", [app], b"Hello World!\n")
        print(f"{backend} ELF: {app.stat().st_size} B")
