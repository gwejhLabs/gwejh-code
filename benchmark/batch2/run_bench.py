#!/usr/bin/env python3
"""Benchmark adil Gwejh vs Python vs Go (batch2).

Metode:
- Input, pola, dan checksum stdout identik di semua bahasa (diverifikasi).
- Waktu = wall clock proses penuh (termasuk startup), diukur perf_counter.
- RSS puncak dari /usr/bin/time -v (Maximum resident set size).
- Urutan varian dirotasi antar repetisi supaya beban tetangga VPS tidak
  menimpa satu varian saja. Pin CPU (BENCH_CPU=8) dicoba dan dibuang:
  di VPS bersama ini pin justru memperparah antrean (concat Go 3,2 dtk
  terpin vs 0,5 dtk bebas pada probe awal).
- Laporan median + min; VPS bersama lagi ramai, jadi min = estimasi
  paling bersih, median = kondisi nyata saat pengukuran.
"""
import json
import os
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
GW = os.path.join(REPO, "gw")
BIN = os.path.join(HERE, "bin")
CPU = os.environ.get("BENCH_CPU", "8")

# nama workload -> (repetisi, timeout detik per run)
WORKLOADS = {
    "hello": (15, 10),
    "regex": (9, 30),
    "regex_evil": (5, 8),
    "concat_naive": (9, 30),
    "concat_idiomatic": (9, 30),
    "append_int": (9, 30),
}
VARIANTS = ["gw-release", "gw-tcc", "python", "go"]


def build():
    os.makedirs(BIN, exist_ok=True)
    sizes = {}
    for name in WORKLOADS:
        rel = os.path.join(BIN, name + "_gw_release")
        tcc = os.path.join(BIN, name + "_gw_tcc")
        go = os.path.join(BIN, name + "_go")
        subprocess.run([GW, "build", "--release", os.path.join(HERE, name + ".gw"),
                        "-o", rel], check=True, capture_output=True)
        subprocess.run([GW, "build", os.path.join(HERE, name + ".gw"),
                        "-o", tcc], check=True, capture_output=True)
        subprocess.run(["go", "build", "-o", go,
                        os.path.join(HERE, name + "_go.go")],
                       check=True, capture_output=True)
        sizes[name] = {
            "gw-release": os.path.getsize(rel),
            "gw-tcc": os.path.getsize(tcc),
            "go": os.path.getsize(go),
            "python-src": os.path.getsize(os.path.join(HERE, name + "_py.py")),
        }
    return sizes


def command(name, variant):
    if variant == "gw-release":
        return [os.path.join(BIN, name + "_gw_release")]
    if variant == "gw-tcc":
        return [os.path.join(BIN, name + "_gw_tcc")]
    if variant == "go":
        return [os.path.join(BIN, name + "_go")]
    return [sys.executable, os.path.join(HERE, name + "_py.py")]


def run_once(name, variant, timeout):
    """Return (wall_detik, rss_kb, stdout) atau ('timeout', None, '')."""
    timefile = os.path.join(BIN, ".time.txt")
    pin = [] if CPU == "none" else ["taskset", "-c", CPU]
    cmd = pin + ["/usr/bin/time", "-v", "-o", timefile] \
        + command(name, variant)
    start = time.perf_counter()
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True,
                              timeout=timeout)
    except subprocess.TimeoutExpired:
        return ("timeout", None, "")
    wall = time.perf_counter() - start
    rss = None
    with open(timefile) as f:
        for line in f:
            if "Maximum resident set size" in line:
                rss = int(line.rsplit(" ", 1)[1])
    if proc.returncode != 0:
        raise RuntimeError(f"{name}/{variant} exit {proc.returncode}: "
                           f"{proc.stderr[:400]}")
    return (wall, rss, proc.stdout)


def main():
    only = sys.argv[1:] or list(WORKLOADS)
    sizes = build()
    results = {"cpu_pin": CPU, "sizes": sizes, "workloads": {}}
    for name in only:
        reps, timeout = WORKLOADS[name]
        # Verifikasi checksum: stdout semua varian harus identik.
        expected = None
        for variant in VARIANTS:
            wall, rss, out = run_once(name, variant, timeout)
            if wall == "timeout":
                print(f"[cek] {name}/{variant}: TIMEOUT >{timeout}s",
                      file=sys.stderr)
                continue
            if expected is None:
                expected = out
            elif out != expected:
                raise RuntimeError(
                    f"checksum beda {name}/{variant}: {out!r} != {expected!r}")
        print(f"[cek] {name}: stdout identik = {expected!r}", file=sys.stderr)

        samples = {v: [] for v in VARIANTS}
        rss_samples = {v: [] for v in VARIANTS}
        timeouts = {v: 0 for v in VARIANTS}
        for rep in range(reps):
            order = VARIANTS[rep % len(VARIANTS):] + VARIANTS[:rep % len(VARIANTS)]
            for variant in order:
                if timeouts[variant] >= 2:
                    continue  # sudah terbukti timeout, jangan bakar waktu
                wall, rss, out = run_once(name, variant, timeout)
                if wall == "timeout":
                    timeouts[variant] += 1
                    continue
                samples[variant].append(wall)
                rss_samples[variant].append(rss)
        entry = {}
        for variant in VARIANTS:
            if samples[variant]:
                entry[variant] = {
                    "n": len(samples[variant]),
                    "median_s": statistics.median(samples[variant]),
                    "min_s": min(samples[variant]),
                    "max_s": max(samples[variant]),
                    "rss_median_kb": statistics.median(rss_samples[variant]),
                    "timeouts": timeouts[variant],
                }
            else:
                entry[variant] = {"n": 0, "timeouts": timeouts[variant],
                                  "timeout_s": timeout}
        results["workloads"][name] = entry

    with open(os.path.join(HERE, "results.json"), "w") as f:
        json.dump(results, f, indent=2)

    for name in only:
        print(f"\n### {name}")
        print("| varian | median | min | RSS median | ukuran |")
        print("|---|---:|---:|---:|---:|")
        for variant in VARIANTS:
            e = results["workloads"][name][variant]
            size = sizes[name].get(variant, sizes[name]["python-src"])
            if e["n"] == 0:
                print(f"| {variant} | >{e['timeout_s']}s timeout | - | - "
                      f"| {size} B |")
            else:
                print(f"| {variant} | {e['median_s']*1000:.1f} ms "
                      f"| {e['min_s']*1000:.1f} ms "
                      f"| {e['rss_median_kb']/1024:.1f} MB | {size} B |")


if __name__ == "__main__":
    main()
