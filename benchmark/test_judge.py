"""Offline tests with synthetic contracts, without reading the task set."""

import unittest
from pathlib import Path

if __package__:
    from .judge import judge
else:
    from judge import judge


GW = Path(__file__).resolve().parents[1] / "gw"
if not GW.is_file():
    GW = GW.parent / "target/release/gw"


def task(params, returns, cases):
    return {"id": "f", "prompt": "", "params": params, "returns": returns, "cases": cases}


IDENTITY = task([["x", "int"]], "int", [[[1], 1], [[0], 0], [[-789], -789]])


class JudgeTests(unittest.TestCase):
    def check(self, lang, source, status, data=IDENTITY, timeout=3.0):
        result = judge(data, lang, source, gw=GW, timeout=timeout)
        self.assertEqual(result["status"], status, result)
        self.assertIs(result["passed"], status == "ok")
        self.assertIsInstance(result["seconds"], float)
        self.assertGreater(result["seconds"], 0)
        self.assertTrue(0 < len(result["feedback"]) <= 200)
        self.assertNotIn("answer.", result["feedback"])
        self.assertNotIn("/", result["feedback"])
        return result["feedback"]

    def test_numeric_array_and_import(self):
        data = task([["x", "int"], ["a", "[int]"]], "int",
                    [[[2, [1, -3]], 0], [[-4, [-1]], -5]])
        self.check("gw", "fn f(x: int, a: [int]) = x + sum(a) // fn", "ok", data)
        self.check("py", "from builtins import sum\ndef f(x,a): return x+sum(a)", "ok", data)

    def test_bool_and_escaped_strings(self):
        data = task([["flag", "bool"], ["a", "[str]"]], "str",
                    [[[True, ['"fn\\x', "b"]], '"fn\\x'], [[False, ["", "  x\t "]], "  x\t "],
                     [[True, ["", "x"]], ""], [[False, ["y", "True"]], "True"]])
        self.check("gw", 'fn f(flag: bool, a: [str]) = flag ? a[0] : a[1]', "ok", data)
        self.check("py", "def f(flag,a): return a[0] if flag else a[1]", "ok", data)
        data = task([["x", "str"]], "bool", [[["fn"], True], [["FN"], False]])
        self.check("gw", 'fn f(x: str) = x == "fn"', "ok", data)
        self.check("py", 'def f(x): return x == "fn"', "ok", data)

    def test_type_not_just_printed_text(self):
        self.check("py", "def f(x): return True", "wrong")
        self.check("py", "def f(x): return str(x)", "wrong")
        self.check("gw", "fn f(x: int) = str(x)", "compile")
        data = task([["x", "int"]], "bool", [[[1], True]])
        self.check("py", "def f(x): return 1", "wrong", data)
        self.check("gw", 'fn f(x: int) = "true"', "compile", data)

    def test_multiline_unicode_and_private_feedback(self):
        secret = 'É🌱\x00\r\n"\\data'
        data = task([["x", "str"]], "str", [[[secret], secret], [[""], ""]])
        for lang, good, bad in (("gw", "fn f(x:str)=x", 'fn f(x:str)=""'),
                                ("py", "def f(x): return x", "def f(x): return ''")):
            self.check(lang, good, "ok", data)
            self.assertNotIn("data", self.check(lang, bad, "wrong", data))

    def test_invalid_timeout_and_unavailable_compiler(self):
        for t in (0, -1, float("inf"), float("nan")):
            with self.assertRaises(ValueError):
                judge(IDENTITY, "py", "def f(x): return x", gw=GW, timeout=t)
        with self.assertRaises(ValueError):
            judge(IDENTITY, "gw", "fn f(x:int)=x", gw=Path("/missing/compiler"))

    def test_shape_and_trailing_syntax_errors(self):
        for suffix in ("fn main() {}", "fn g() = 0", "let a = 0", "}"):
            with self.subTest(suffix=suffix):
                self.check("gw", "fn f(x: int) = x\n" + suffix, "compile")
        for suffix in ("if __name__ == '__main__': f(1)", "def g(): pass", "f(0)", "}"):
            with self.subTest(suffix=suffix):
                self.check("py", "def f(x): return x\n" + suffix, "compile")
        self.check("gw", "fn other(x: int) = x", "compile")
        self.check("py", "def other(x): return x", "compile")

    def test_chatter_and_exact_whitespace(self):
        self.check("gw", "fn f(x: int) { print(x) return x }", "wrong")
        self.check("py", "def f(x): print(x); return x", "runtime")
        self.check("py", "import sys\ndef f(x): print(x, file=sys.stderr); return x", "runtime")
        data = task([["x", "str"]], "str", [[["x "], "x "]])
        self.check("gw", 'fn f(x: str) = "x"', "wrong", data)
        self.check("py", "def f(x): return x.strip()", "wrong", data)
        self.check("py", "def f(x): print('x', end=''); return ' '", "runtime", data)

    def test_later_failure_and_short_diagnostics(self):
        for lang, source in (("gw", "fn f(x: int) = x == 0 ? 2 : x"),
                             ("py", "def f(x): return x or 2")):
            feedback = self.check(lang, source, "wrong")
            self.assertIn("2", feedback)
            self.assertNotIn("-789", feedback)
        self.assertIn("R002", self.check("gw", "fn f(x: int) = 1 / x", "runtime"))
        feedback = self.check("py", "def f(x):\n if not x: raise ValueError(__file__)\n return x", "runtime")
        self.assertIn("ValueError", feedback)

    def test_excess_output_is_bounded(self):
        self.check("py", "def f(x): print('a'*2_000_000); return x", "runtime")

    def test_timeout(self):
        self.check("gw", "fn f(x: int) { while true {} return x }", "timeout", timeout=0.4)
        self.check("py", "def f(x):\n while True: pass", "timeout", timeout=0.4)


if __name__ == "__main__":
    unittest.main()
