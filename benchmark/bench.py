"""Bandingkan fungsi referensi, atau uji satu solusi AI dengan kasus yang sama."""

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
    # Hanya hapus anotasi pada tanda tangan; kedua versi Python berbagi badan.
    head = next(line for line in typed.splitlines() if line.startswith("def "))
    plain = re.sub(r"(?: -> |: )(?:list\[int\]|int|str)", "", head)
    return tests, {"gw": gw, "py": typed.replace(head, plain, 1), "py_typed": typed, "go": go}


# Setiap kasus adalah (tuple argumen, hasil yang diharapkan).
BASELINE = {
    "belanja": task(
        [((12000, 3, 2000), 34000), ((100, 0, 0), 0), ((75, 2, 150), 0)],
        """fn belanja(harga, jumlah, diskon: int) -> int = harga * jumlah - diskon
""",
        """def belanja(harga: int, jumlah: int, diskon: int) -> int:
    return harga * jumlah - diskon
""",
        """func belanja(harga, jumlah, diskon int) int {
\treturn harga*jumlah - diskon
}
""",
    ),
    "sisa": task(
        [((100, [30, 20]), 50), ((90, [90]), 0), ((80, [40, 50]), -10)],
        """fn sisa(tagihan: int, angsuran: [int]) -> int = tagihan - sum(angsuran)
""",
        """def sisa(tagihan: int, angsuran: list[int]) -> int:
    return tagihan - sum(angsuran)
""",
        """func sisa(tagihan int, angsuran []int) int {
\tfor _, x := range angsuran {
\t\ttagihan -= x
\t}
\treturn tagihan
}
""",
    ),
    "status": task(
        [((0,), "habis"), ((1,), "menipis"), ((4,), "menipis"), ((5,), "aman"), ((12,), "aman")],
        """fn status(stok: int) -> str {
    if stok == 0 {
        return "habis"
    }
    if stok < 5 {
        return "menipis"
    }
    return "aman"
}
""",
        """def status(stok: int) -> str:
    if stok == 0:
        return "habis"
    if stok < 5:
        return "menipis"
    return "aman"
""",
        """func status(stok int) string {
\tif stok == 0 {
\t\treturn "habis"
\t}
\tif stok < 5 {
\t\treturn "menipis"
\t}
\treturn "aman"
}
""",
    ),
    "pemasukan": task(
        [(([20, -3, 0, 7],), 27), (([-4, -2],), 0), (([5],), 5)],
        """fn pemasukan(mutasi: [int]) -> int {
    let s = 0
    for x in mutasi {
        if x > 0 {
            s = s + x
        }
    }
    return s
}
""",
        """def pemasukan(mutasi: list[int]) -> int:
    return sum(x for x in mutasi if x > 0)
""",
        """func pemasukan(mutasi []int) int {
\ts := 0
\tfor _, x := range mutasi {
\t\tif x > 0 {
\t\t\ts += x
\t\t}
\t}
\treturn s
}
""",
    ),
    "puncak": task(
        [(([20, -15, 8],), 20), (([-5, 10, 3, -1],), 8), (([-1, -9],), 0), (([7],), 7)],
        """fn puncak(mutasi: [int]) -> int {
    let saldo = 0
    let tinggi = 0
    for x in mutasi {
        saldo = saldo + x
        if saldo > tinggi {
            tinggi = saldo
        }
    }
    return tinggi
}
""",
        """def puncak(mutasi: list[int]) -> int:
    saldo = 0
    tinggi = 0
    for x in mutasi:
        saldo += x
        tinggi = max(tinggi, saldo)
    return tinggi
""",
        """func puncak(mutasi []int) int {
\tsaldo, tinggi := 0, 0
\tfor _, x := range mutasi {
\t\tsaldo += x
\t\ttinggi = max(tinggi, saldo)
\t}
\treturn tinggi
}
""",
    ),
}


def compact(name, gw, typed=None, go=None):
    # Pertahankan kasus dan solusi lama yang sudah ringkas.
    tests, old = BASELINE[name]
    return task(tests, gw, typed or old["py_typed"], go or old["go"])


TASKS = {
    "belanja": compact(
        "belanja", "fn belanja(harga, jumlah, diskon: int) = harga * jumlah - diskon\n",
    ),
    "sisa": compact(
        "sisa", "fn sisa(tagihan: int, angsuran: [int]) = tagihan - sum(angsuran)\n",
    ),
    "status": compact(
        "status",
        'fn status(stok: int) = stok == 0 ? "habis" : stok < 5 ? "menipis" : "aman"\n',
        typed='''def status(stok: int) -> str:
    return "habis" if stok == 0 else "menipis" if stok < 5 else "aman"
''',
    ),
    "pemasukan": compact(
        "pemasukan",
        "fn pemasukan(mutasi: [int]) = sum(x for x in mutasi if x > 0)\n",
        go="""func pemasukan(mutasi []int) int {
\ts := 0
\tfor _, x := range mutasi {
\t\ts += max(x, 0)
\t}
\treturn s
}
""",
    ),
    "puncak": compact(
        "puncak",
        "fn puncak(mutasi: [int]) = max(0, max(cumsum(mutasi)))\n",
        typed="""from itertools import accumulate


def puncak(mutasi: list[int]) -> int:
    return max(accumulate(mutasi, initial=0))
""",
    ),
}


def report(tasks, label, count):
    totals = dict.fromkeys(("gw", "py", "py_typed", "go"), 0)
    print(f"\n{label}")
    print(f"{'fungsi':12}" + "".join(f"{lang:>10}" for lang in totals))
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
            sys.exit("Kompiler tidak ditemukan: perlu ./target/release/gw atau ./gw")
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
        print(f"GAGAL {lang}/{name}: exit {result.returncode}, perlu {expected!r}, dapat {result.stdout!r}")
        print(result.stderr, file=sys.stderr)
        return False
    print(f"OK {lang}/{name} ({len(tests)} kasus)")
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--test", nargs=2, metavar=("TUGAS", "FILE"), help="uji fungsi di .gw, .py atau .go")
    mode.add_argument("--check", nargs="?", const="core", choices=("core", "all", "gw", "py", "go"),
                      help="uji referensi; core = Gwejh Code + Python; all = core + Go")
    parser.add_argument("--baseline", action="store_true", help="pakai fungsi acuan awal, bukan versi ringkas")
    parser.add_argument("--tiktoken", action="store_true",
                        help="pakai tiktoken; izinkan unduhan data resmi jika belum di cache")
    args = parser.parse_args()
    if args.test:
        if args.tiktoken or args.baseline:
            parser.error("--tiktoken dan --baseline hanya untuk fungsi referensi, bukan --test")
        name, filename = args.test
        path = Path(filename)
        if name not in TASKS or path.suffix not in (".gw", ".py", ".go"):
            parser.error(f"tugas: {', '.join(TASKS)}; ekstensi: .gw, .py, .go")
        return not check(name, path.suffix[1:], path.read_text(encoding="utf-8"))

    tasks = BASELINE if args.baseline else TASKS
    print("Profil: baseline" if args.baseline else "Profil: ringkas (termasuk impor yang diperlukan)")
    report(tasks, "Byte UTF-8", lambda s: len(s.encode()))
    if args.tiktoken:
        from importlib.metadata import version

        try:
            import tiktoken
        except ImportError:
            parser.error("--tiktoken memerlukan paket tiktoken yang sudah terpasang")
        print(f"\ntiktoken {version('tiktoken')}")
        for name in ("o200k_base", "cl100k_base"):
            enc = tiktoken.get_encoding(name)
            report(tasks, f"Token {name}", lambda s: len(enc.encode_ordinary(s)))
    else:
        report(tasks, "Estimasi kasar (byte/4, dibulatkan ke atas), BUKAN jumlah token model",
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
        sys.exit(f"Tidak bisa menjalankan uji: {exc}")
