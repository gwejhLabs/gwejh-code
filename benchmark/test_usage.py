"""Test the API usage report with illustrative data, without network."""

import json
import subprocess
import sys
import unittest

if __package__:
    from . import usage
else:
    import usage


def line(**fields):
    return json.dumps({
        "lang": "gw", "task": "remaining", "trial": "1", "input_tokens": 10,
        "output_tokens": 2, "seconds": 1.5, "passed": True, **fields,
    })


def cli(lines, *args):
    return subprocess.run([sys.executable, "-B", usage.__file__, *args],
                          input="\n".join(lines), text=True, capture_output=True)


class UsageTests(unittest.TestCase):
    def test_interleaved_retries_and_paired_medians(self):
        result = usage.summarize(usage.sessions([
            line(passed=False), line(lang="py", trial="2", input_tokens=100, seconds=10),
            line(input_tokens=16, seconds=2.5), line(lang="py"), line(trial="2"),
            line(trial="3", input_tokens=1000, seconds=20, passed=False),
            line(lang="py", trial="3", input_tokens=0, seconds=0),
        ]))
        self.assertTrue(result["coverage"]["equal"])
        self.assertEqual(result["coverage"]["shared_passes"], 2)
        self.assertEqual(result["sessions"][0], {
            "lang": "gw", "task": "remaining", "trial": "1", "attempts": 2,
            "first_pass": False, "passed": True, "input_tokens": 26,
            "output_tokens": 4, "total_tokens": 30, "seconds": 4,
        })
        gw = result["summary"]["gw"]
        self.assertEqual(gw["mean_attempts"], 4 / 3)
        self.assertEqual(gw["first_pass_rate"], 1 / 3)
        self.assertEqual(gw["pass_rate"], 2 / 3)
        self.assertEqual((gw["total_tokens"], gw["total_seconds"]), (1044, 25.5))
        self.assertEqual((gw["failed_tokens"], gw["failed_seconds"]), (1002, 20))
        self.assertEqual((gw["paired_median_tokens"], gw["paired_median_seconds"]), (21, 2.75))
        py = result["summary"]["py"]
        self.assertEqual((py["paired_median_tokens"], py["paired_median_seconds"]), (57, 5.75))

    def test_cli_mismatched_trials_and_unpaired_failure(self):
        # Same session count, but different task-repetition pairs.
        lines = [line(), line(lang="py", trial="2"),
                 line(task="status", passed=False), line(task="status", passed=False),
                 line(lang="py", task="shopping")]
        proc = cli(lines, "--json")
        self.assertEqual(proc.returncode, 0, proc.stderr)
        result = json.loads(proc.stdout)
        self.assertFalse(result["coverage"]["equal"])
        self.assertEqual(result["coverage"]["observed_pairs"], 4)
        self.assertEqual(result["coverage"]["shared_passes"], 0)
        self.assertEqual(result["coverage"]["missing"]["py"], [
            {"task": "remaining", "trial": "1"}, {"task": "status", "trial": "1"},
        ])
        self.assertEqual(len(result["sessions"]), 4)
        gw = result["summary"]["gw"]
        self.assertEqual((gw["sessions"], gw["attempts"], gw["pass_rate"]), (2, 3, 0.5))
        self.assertEqual((gw["total_tokens"], gw["failed_tokens"], gw["failed_seconds"]), (36, 24, 3))
        for stats in result["summary"].values():
            self.assertIsNone(stats["paired_median_tokens"])
            self.assertIsNone(stats["paired_median_seconds"])
        text = cli(lines)
        self.assertEqual(text.returncode, 0, text.stderr)
        self.assertIn("Warning: coverage differs", text.stdout)
        self.assertIn("final pass: 1/2 (50.0%)", text.stdout)

    def test_cli_rejects_attempt_after_pass(self):
        proc = cli([line(), line(lang="py"), "", line(passed=False)], "--json")
        self.assertNotEqual(proc.returncode, 0)
        self.assertEqual(proc.stdout, "")
        self.assertIn("line 4: session already passed", proc.stderr)

    def test_partial_then_interrupted_is_not_a_failed_solution(self):
        partial = line(passed=False, limit=3, attempt=1)
        data = usage.summarize(usage.sessions([partial]))
        self.assertEqual(data["summary"]["gw"]["interrupted"]["pending"], 1)
        self.assertIsNone(data["summary"]["gw"]["pass_rate"])
        stop = {"lang": "gw", "task": "remaining", "trial": "1", "status": "api_error",
                "limit": 3, "attempt": 2}
        data = usage.summarize(usage.sessions([partial, stop]))
        self.assertIsNone(data["sessions"][0]["passed"])
        gw = data["summary"]["gw"]
        self.assertEqual(gw["interrupted"], {"pending": 0, "api_error": 1, "usage_missing": 0})
        self.assertEqual((gw["sessions"], gw["failed_tokens"], gw["unfinished_tokens"]), (0, 0, 12))
        with self.assertRaisesRegex(ValueError, "interrupted"):
            usage.sessions([partial, stop, line(attempt=2, limit=3)])

    def test_raw_log_separates_transport_and_missing_usage(self):
        raw = {"attempts": [json.loads(line()),
                            {"lang": "py", "task": "remaining", "trial": "1", "error": "HTTP 429: internal"},
                            {"lang": "py", "task": "remaining", "trial": "2", "input_tokens": None},
                            json.loads(line(trial="2", usage_missing=True, input_tokens=0, output_tokens=0))]}
        out = cli([json.dumps(raw)], "--json", "--raw")
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertNotIn("internal", out.stdout)
        report = json.loads(out.stdout)
        self.assertEqual(report["coverage"]["shared_passes"], 0)
        self.assertEqual(report["summary"]["py"]["interrupted"]["api_error"], 1)
        for lang in ("gw", "py"):
            self.assertEqual(report["summary"][lang]["interrupted"]["usage_missing"], 1)
            self.assertIsNone(report["summary"][lang]["paired_median_tokens"])

    def test_schedule_includes_unobserved_tasks_and_languages(self):
        runs = usage.sessions([line()])
        solo = usage.summarize(runs)
        self.assertEqual(solo["coverage"]["shared_passes"], 0)
        self.assertIsNone(solo["summary"]["gw"]["paired_median_tokens"])
        plan = [f"1\t{task}\t{lang}" for task in ("remaining", "status") for lang in ("gw", "py")]
        data = usage.summarize(runs, plan)
        self.assertEqual(data["coverage"]["expected_pairs"], 2)
        self.assertEqual(data["coverage"]["observed_pairs"], 1)
        self.assertEqual(len(data["coverage"]["missing"]["py"]), 2)
        self.assertIsNone(data["summary"]["py"]["pass_rate"])
        for bad in (plan[1:], plan[:-1], plan + plan, ["bad"]):
            with self.assertRaises(ValueError):
                usage.summarize(runs, bad)

    def test_attempt_sequence_and_duration(self):
        for rows in ([line(attempt=2)], [line(attempt=True)], [line(limit=3)],
                     [line(attempt=1, passed=False), line(attempt=1)],
                     [line(attempt=1, limit=1, passed=False), line(attempt=2, limit=1)],
                     [line(model_seconds=1, test_seconds=0.7)], [line(model_seconds=1)],
                     [line(guide="mini"), line(lang="py", guide="none")]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                usage.sessions(rows)

    def test_optional_metadata_must_match_across_languages(self):
        first = line(model="a", config={"t": 0, "limit": 2})
        second = line(lang="py", model="a", config={"limit": 2, "t": 0})
        self.assertEqual(len(usage.sessions([first, second])), 2)
        for field in ("model", "config"):
            for other in ("b", None):
                with self.subTest(field=field, other=other):
                    labels = {field: other} if other else {}
                    with self.assertRaisesRegex(ValueError, f"line 2: {field}"):
                        usage.sessions([line(**{field: "a"}), line(lang="py", **labels)])

    def test_invalid_records(self):
        with self.assertRaisesRegex(ValueError, "no sessions"):
            usage.sessions(["", "  "])
        for bad in ("{", "[]", "{}", line(lang=""), line(task="  "), line(trial=1),
                    line(input_tokens=True), line(input_tokens=None), line(output_tokens=-1),
                    line(output_tokens=0.5), line(seconds=True), line(seconds=-1),
                    line(seconds=float("nan")), line(seconds=float("inf")), line(passed=1),
                    line(model=""), line(config=None)):
            with self.subTest(bad=bad), self.assertRaisesRegex(ValueError, "line 2:"):
                usage.sessions(["", bad])


if __name__ == "__main__":
    unittest.main()
