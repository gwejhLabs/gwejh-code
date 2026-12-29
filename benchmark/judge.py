"""Uji satu fungsi yang sudah ditinjau. Batas proses ini bukan sandbox."""

import json
import math
import os
import re
import resource
import signal
import subprocess
import sys
import time
from pathlib import Path
from tempfile import TemporaryDirectory, TemporaryFile


def _python(name, returns):
    # Hanya di proses anak. Jangan campur stdout kandidat dengan nilai hasil.
    import ast
    import runpy
    from contextlib import redirect_stdout

    try:
        tree = ast.parse(Path("answer.py").read_bytes())
        body = [n for n in tree.body if not isinstance(n, (ast.Import, ast.ImportFrom))]
        if len(body) != 1 or not isinstance(body[0], ast.FunctionDef) or body[0].name != name:
            return f"compile: provide only def {name} and imports"
        args = json.loads(Path("inputs.json").read_text())
        required = {"bool": bool, "int": int, "str": str}[returns]
        with redirect_stdout(sys.stderr):
            function = runpy.run_path("answer.py")[name]
            for case, values in enumerate(args, 1):
                result = function(*values)
                if type(result) is not required:  # bool bukan int dalam kontrak ini
                    return f"wrong: case {case} expected {returns}, got {type(result).__name__}"
                if returns == "str":
                    print(len(result), file=sys.__stdout__)
                print(_text(result), file=sys.__stdout__)
    except SyntaxError as exc:
        return f"compile: {type(exc).__name__} at line {exc.lineno}"
    except BaseException as exc:
        # Pesan exception dan baris sumber bisa memuat path atau data tes.
        tb, where = exc.__traceback__, ""
        while tb:
            if tb.tb_frame.f_code.co_filename == "answer.py":
                where = f" at line {tb.tb_lineno}"
            tb = tb.tb_next
        return f"runtime: {type(exc).__name__}{where}"


def _worker(lang, *args):
    # Pasang batas sebelum exec gw atau memuat jawaban Python. gw run juga
    # mewariskannya ke executable hasil kompilasi.
    for kind, size in ((resource.RLIMIT_AS, 256 << 20), (resource.RLIMIT_FSIZE, 1 << 20),
                       (resource.RLIMIT_CORE, 0)):
        _, hard = resource.getrlimit(kind)
        limit = size if hard == resource.RLIM_INFINITY else min(size, hard)
        resource.setrlimit(kind, (limit, limit))
    if lang == "gw":
        os.execv(args[0], [args[0], "run", "answer.gw"])
    return _python(*args)


def _text(value):
    return str(value).lower() if type(value) is bool else str(value)


def _literal(value):
    if isinstance(value, list):
        return "[" + ",".join(map(_literal, value)) + "]"
    if isinstance(value, str):
        return '"' + value.translate(str.maketrans({
            "\\": "\\\\", '"': '\\"', "\n": "\\n", "\t": "\\t", "\0": "\\0", "\r": "\\r",
        })) + '"'
    return _text(value)


def _diagnostic(lang, error, lines):
    # Jangan teruskan stderr mentah, traceback, nama file, atau isi harness.
    if lang == "gw":
        m = re.fullmatch(r"(?:answer\.gw:(\d+):(\d+) )?(E\d+|E_LEX|E_PARSE|E_MAIN|R\d+) (.+)\n", error)
        if m:
            line, col, code, message = m.groups()
            where = f"{line}:{col} " if line and int(line) <= lines else ""
            return ("runtime" if code.startswith("R") else "compile"), f"{where}{code} {message}"
    else:
        m = re.fullmatch(r"(compile|runtime|wrong): ([\w ,]+)\n", error)
        if m:
            return m.groups()
    return "runtime", "Execution failed or unexpected stderr; do not print."


def _check(task, lang, source, gw, timeout, tmp):
    name, returns, cases = task["id"], task["returns"], task["cases"]
    if lang not in ("gw", "py") or not re.fullmatch(r"[A-Za-z_]\w*", name, re.ASCII):
        raise ValueError("Invalid language or function name")
    if returns not in ("int", "bool", "str") or not cases:
        raise ValueError("Invalid return type or empty test suite")
    if len(source) > 65536:
        return "compile", "Source too long."
    lines = source.count("\n") + 1
    if lang == "gw":
        if not gw.is_file() or not os.access(gw, os.X_OK):
            raise ValueError(f"kompiler tidak bisa dijalankan: {gw}")
        # Abaikan kata fn dalam string dan komentar. main eksplisit menolak
        # pernyataan tingkat atas; parameter result memaksa tipe hasil.
        tokens = re.findall(r'//[^\n]*|"(?:[^"\\]|\\.)*"|\bfn\b', source)
        if tokens.count("fn") != 1:
            return "compile", f"Provide only fn {name}, without main."
        # Panjang dalam skalar Unicode membatasi hasil walau teks berisi baris baru.
        length = "print(len(result)) " if returns == "str" else ""
        source += f"\nfn {name}_out(result: {returns}) {{ {length}print(result) }}\nfn main() {{\n"
        for values, _ in cases:
            source += f"{name}_out({name}({','.join(map(_literal, values))}))\n"
        source += "}\n"
        args = [str(gw.resolve())]
    else:
        (tmp / "inputs.json").write_text(json.dumps([values for values, _ in cases]))
        args = [name, returns]
    (tmp / f"answer.{lang}").write_text(source, encoding="utf-8")
    cmd = [sys.executable, "-I", "-S", str(Path(__file__).resolve()), lang, *args]
    with TemporaryFile(dir=tmp) as out, TemporaryFile(dir=tmp) as err:
        with subprocess.Popen(cmd, cwd=tmp, env={"TMPDIR": str(tmp)}, start_new_session=True,
                              stdin=subprocess.DEVNULL, stdout=out, stderr=err) as proc:
            try:
                proc.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                os.killpg(proc.pid, signal.SIGKILL)  # termasuk anak gw run
                return "timeout", "Time limit exceeded."
        out.seek(0)
        err.seek(0)
        error = err.read(1024)
        if proc.returncode or error:
            return _diagnostic(lang, error.decode("utf-8", "replace"), lines)
        actual = out.read(65537)

    offset = 0
    for i, (_, expected) in enumerate(cases, 1):
        prefix = f"{len(expected)}\n" if returns == "str" else ""
        wanted = (prefix + _text(expected) + "\n").encode()
        if not actual.startswith(wanted, offset):
            return "wrong", f"Case {i}: incorrect {returns} result; do not print."
        offset += len(wanted)
    if offset != len(actual) or len(actual) > 65536:
        return "wrong", "Expected one result per case; do not print."
    return "ok", "OK"


def judge(task: dict, lang: str, source: str, *, gw: Path, timeout: float = 3.0) -> dict:
    """Uji seluruh kasus dalam satu proses, untuk kode tepercaya saja (Linux)."""
    if not math.isfinite(timeout) or timeout <= 0:
        raise ValueError("timeout harus positif dan terbatas")
    start = time.monotonic()
    with TemporaryDirectory() as tmp:
        status, feedback = _check(task, lang, source, gw, timeout, Path(tmp))
    return {"passed": status == "ok", "status": status, "feedback": feedback[:200],
            "seconds": time.monotonic() - start}


if __name__ == "__main__":
    sys.exit(_worker(*sys.argv[1:]))
