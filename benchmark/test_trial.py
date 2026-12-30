"""Offline integration tests, with a fake function and illustrative usage numbers."""

import io
import json
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

if __package__:
    from . import trial, usage
else:
    import trial
    import usage


class PlanTests(unittest.TestCase):
    def test_paired_order(self):
        rows = list(trial.plan(2, 10))
        self.assertEqual(rows, list(trial.plan(2, 10)))
        self.assertEqual(len(rows), 32)
        order = {}
        for first, second in zip(rows[::2], rows[1::2]):
            self.assertEqual(first[:2], second[:2])
            self.assertEqual({first[2], second[2]}, {"gw", "py"})
            order[first[:2]] = first[2]
        self.assertEqual(sum(order["1", name] == "gw" for name in trial.TASKS), 4)
        for name in trial.TASKS:
            self.assertNotEqual(order["1", name], order["2", name])

    def test_prompts_only_use_contract_and_selected_guide(self):
        for task in trial.TASKS.values():
            self.assertEqual(len(task["cases"]), 10)
            without_cases = {k: v for k, v in task.items() if k != "cases"}
            py = trial.prompt(without_cases, "py", "none")
            gw = trial.prompt(without_cases, "gw", "none")
            self.assertEqual(py.replace("Python 3", "Gwejh Code"), gw)
            self.assertIn(task["prompt"], py)
            for guide in ("mini", "full"):
                self.assertEqual(py, trial.prompt(task, "py", guide))
                text = trial.prompt(task, "gw", guide)
                self.assertTrue(text.endswith(gw))
                self.assertIn((trial.ROOT / trial.GUIDES[guide]).read_text(), text)


class SubmitTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.log = Path(tmp.name) / "runs.jsonl"
        self.gw = Path(tmp.name) / "answer.gw"
        self.py = Path(tmp.name) / "answer.py"
        self.gw.write_text("fn copy(x:int)=x+1")
        self.py.write_text("def copy(x): return x")
        self.settings = ["--model", "demo", "--log", str(self.log)]
        tasks = patch.dict(trial.TASKS, {"copy": {"id": "copy", "params": [["x", "int"]],
                                                "returns": "int", "cases": [[[723], 723]]}})
        tasks.start()
        self.addCleanup(tasks.stop)

    def cli(self, *args, code=0):
        out, err = io.StringIO(), io.StringIO()
        with patch.object(sys, "argv", ["trial.py", *map(str, args)]), redirect_stdout(out), redirect_stderr(err):
            try:
                ret = trial.main()
            except SystemExit as exc:
                ret = exc.code
        self.assertEqual(ret, code, out.getvalue() + err.getvalue())
        return out.getvalue() + err.getvalue()

    def submit(self, file, attempt, *extra, code=0):
        return self.cli("submit", "copy", file, "--reviewed", *self.settings, "--attempt", attempt,
                        "--tokens", 100 * attempt, 25, "--model-seconds", 0.5, *extra, code=code)

    def test_no_execution_without_review_or_valid_metadata(self):
        with patch.object(trial, "judge", side_effect=AssertionError("unreviewed code")):
            self.cli("submit", "copy", self.gw, code=2)
            self.cli("submit", "copy", self.gw, "--reviewed", "--config", "ignored", code=2)
            self.cli("submit", "copy", self.gw, "--reviewed", *self.settings, "--attempt", 1, code=2)
            for extra in (("--tokens", -1, 1), ("--tokens", 0, 0), ("--model-seconds", "nan"),
                          ("--attempt", "4"), ("--model", " "), ("--log", self.gw)):
                self.submit(self.gw, 1, *extra, code=2)
        self.assertFalse(self.log.exists())
        self.cli("submit", "copy", self.py, "--reviewed")
        self.assertFalse(self.log.exists())

    def test_retry_after_restart_and_missing_final_lf(self):
        out = self.submit(self.gw, 1, code=1)
        self.assertNotIn("723", out)
        self.assertIn("Fix", out)
        first = self.log.read_text().rstrip()
        self.log.write_text("\n" + first)
        self.gw.write_text("fn copy(x:int)=x")
        with patch.object(trial, "judge", side_effect=AssertionError("invalid history")):
            self.submit(self.gw, 1, code=2)
            self.submit(self.gw, 3, code=2)
            for field in ("--config", "--model", "--guide"):
                self.submit(self.gw, 2, field, "none", code=2)
        self.submit(self.gw, 2)
        self.submit(self.py, 1)
        self.submit(self.gw, 3, code=2)
        lines = self.log.read_text().splitlines()
        self.assertEqual(lines[1], first)
        self.assertEqual(len(lines), 4)
        data = usage.summarize(usage.sessions(lines))
        self.assertEqual(data["coverage"]["shared_passes"], 1)
        gw = data["summary"]["gw"]
        self.assertEqual(gw["paired_median_tokens"], 350)
        self.assertGreater(gw["paired_median_seconds"], 1)
        self.assertEqual((gw["first_pass"], gw["passed"], gw["attempts"]), (0, 1, 2))

    def test_interrupt_and_exhausted_budget(self):
        self.submit(self.gw, 1, code=1)
        self.submit(self.gw, 2, code=1)
        self.assertIn("limit", self.submit(self.gw, 3, code=1))
        self.cli("interrupt", "copy", "py", "api_error", *self.settings, "--attempt", 1)
        self.submit(self.py, 1, code=2)
        report = usage.summarize(usage.sessions(self.log.read_text().splitlines()))
        self.assertEqual(report["summary"]["gw"]["failed_tokens"], 675)
        self.assertEqual(report["summary"]["py"]["interrupted"]["api_error"], 1)
        self.assertEqual(report["coverage"]["shared_passes"], 0)

    def test_bad_history_is_not_extended(self):
        self.submit(self.gw, 1, code=1)
        line = json.loads(self.log.read_text())
        with patch.object(trial, "judge", side_effect=AssertionError("bad log")):
            for bad in ("{", "[]", json.dumps(dict(line, attempt=3)), json.dumps(dict(line, input_tokens=-1)),
                        json.dumps({k: v for k, v in line.items() if k != "passed"})):
                self.log.write_text(bad)
                self.submit(self.gw, 2, code=2)
                self.assertEqual(self.log.read_text(), bad)


if __name__ == "__main__":
    unittest.main()
