"""Summarize API usage from per-attempt JSONL, without calling a model."""

import argparse
import json
import math
import statistics
import sys
from collections import defaultdict


def duration(value):
    return type(value) in (int, float) and math.isfinite(value) and value >= 0


def sessions(lines, *, required=None):
    """Validate before summarizing or appending an attempt to the log."""
    runs = {}
    metadata = {}
    for line_no, line in enumerate(lines, 1):
        if isinstance(line, str) and not line.strip():
            continue
        try:
            row = json.loads(line) if isinstance(line, str) else line
            if not isinstance(row, dict):
                raise ValueError("each line must be a JSON object")
            if required and any(row.get(k) != v for k, v in required.items()):
                raise ValueError("model, configuration, guide or limit differs; separate the logs")
            key = tuple(row[field] for field in ("lang", "task", "trial"))
            if not all(isinstance(v, str) and v.strip() for v in key):
                raise ValueError("lang, task, trial must be non-empty text")

            # Each marker may be absent, but must be consistent across the whole log.
            for field in ("model", "config", "guide", "limit"):
                value = row.get(field)
                is_label = isinstance(value, str) and value.strip()
                is_config = field == "config" and isinstance(value, dict)
                valid = type(value) is int and value > 0 if field == "limit" else is_label or is_config
                if field in row and not valid:
                    raise ValueError(f"{field} is invalid")
                marker = json.dumps(value, sort_keys=True, allow_nan=False)
                if metadata.setdefault(field, marker) != marker:
                    raise ValueError(f"{field} is inconsistent; use a separate log")

            run = runs.setdefault(key, {
                "lang": key[0], "task": key[1], "trial": key[2],
                "attempts": 0, "first_pass": None, "passed": False,
                "input_tokens": 0, "output_tokens": 0, "total_tokens": 0, "seconds": 0,
            })
            if run["passed"]:
                raise ValueError("session already passed; use a new trial")
            if "interrupted" in run:
                raise ValueError("session already interrupted; use a new trial")
            expected = run["attempts"] + 1
            if "attempt" in row or "limit" in row:
                if type(row.get("attempt")) is not int or row["attempt"] != expected:
                    raise ValueError(f"next attempt must be {expected}")
            if "limit" in row and expected > row["limit"]:
                raise ValueError("attempt limit reached")

            # Do not turn provider failures or missing data into wrong code.
            status = row.get("status")
            if row.get("error"):
                status = "api_error"
            elif row.get("usage_missing") is True:
                status = "usage_missing"
            if status in ("api_error", "usage_missing"):
                run["interrupted"] = status
                run["passed"] = None
                run["attempts"] += 1
                # Record partial usage/time given by the provider, without
                # treating missing fields as zero or as a failed code result.
                partial = tuple(row.get(field) for field in ("input_tokens", "output_tokens"))
                for field, count in zip(("input_tokens", "output_tokens"), partial):
                    if type(count) is int and count >= 0:
                        run[field] += count
                        run["total_tokens"] += count
                elapsed = row.get("seconds", 0)
                if duration(elapsed):
                    run["seconds"] += elapsed
                continue
            counts = (row["input_tokens"], row["output_tokens"])
            if not all(type(n) is int and n >= 0 for n in counts) or not sum(counts):
                raise ValueError("tokens need non-negative integers with a positive total")
            elapsed, passed = row["seconds"], row["passed"]
            if not duration(elapsed):
                raise ValueError("seconds is invalid")
            if "model_seconds" in row or "test_seconds" in row:
                parts = row["model_seconds"], row["test_seconds"]
                if not all(map(duration, parts)) or not math.isclose(sum(parts), elapsed):
                    raise ValueError("seconds does not match model and test time")
            if type(passed) is not bool:
                raise ValueError("passed must be true/false")
            if expected == 1:
                run["first_pass"] = passed
            run["attempts"] += 1
            run["passed"] = passed
            run["input_tokens"] += counts[0]
            run["output_tokens"] += counts[1]
            run["total_tokens"] += sum(counts)
            run["seconds"] += elapsed
            if not math.isfinite(run["seconds"]):
                raise ValueError("total seconds too large")
        except KeyError as exc:
            raise ValueError(f"line {line_no}: field {exc} is missing") from exc
        except json.JSONDecodeError as exc:
            raise ValueError(f"line {line_no}: invalid JSON at position {exc.colno}") from exc
        except (TypeError, ValueError, OverflowError) as exc:
            raise ValueError(f"line {line_no}: {exc}") from exc
    if not runs:
        raise ValueError("no sessions")
    limit = json.loads(metadata["limit"])
    for run in runs.values():
        if limit and run["passed"] is False and run["attempts"] < limit:
            run["interrupted"] = "pending"
            run["passed"] = None
    return runs


def summarize(runs, schedule=None):
    rows = [runs[key] for key in sorted(runs)]
    by_lang = defaultdict(dict)
    for row in rows:
        by_lang[row["lang"]][row["task"], row["trial"]] = row

    # The optional plan detects pairs whose languages are not all recorded yet.
    observed = set().union(*by_lang.values())
    expected = observed.copy()
    if schedule is not None:
        planned = set()
        for i, line in enumerate(schedule, 1):
            fields = line.split()
            if len(fields) != 3:
                raise ValueError(f"schedule line {i}: need trial, task, lang")
            trial, task, lang = fields
            if (lang, task, trial) in planned:
                raise ValueError(f"schedule line {i}: duplicate session")
            planned.add((lang, task, trial))
            expected.add((task, trial))
            by_lang.setdefault(lang, {})
        if not runs.keys() <= planned or len(planned) != len(expected) * len(by_lang):
            raise ValueError("schedule is incomplete or a session is outside the schedule")
    shared = set.intersection(*[
        {key for key, row in data.items() if row["passed"]} for data in by_lang.values()
    ]) if len(by_lang) > 1 else set()
    missing = {}
    summary = {}
    for lang, data in by_lang.items():
        missing[lang] = [
            {"task": task, "trial": trial} for task, trial in sorted(expected - data.keys())
        ]
        paired = [data[k] for k in shared]
        failed = [row for row in data.values() if row["passed"] is False]
        unfinished = [row for row in data.values() if row["passed"] is None]
        n = len(data) - len(unfinished)
        first = sum(row["first_pass"] is True for row in data.values() if row["passed"] is not None)
        passed = n - len(failed)
        attempts = sum(row["attempts"] for row in data.values())
        seconds = sum(row["seconds"] for row in data.values())
        if not math.isfinite(seconds):
            raise ValueError("total seconds too large")
        summary[lang] = {
            "sessions": n, "attempts": attempts,
            "mean_attempts": (attempts - sum(r["attempts"] for r in unfinished)) / n if n else None,
            "first_pass": first, "first_pass_rate": first / n if n else None,
            "passed": passed, "pass_rate": passed / n if n else None,
            "interrupted": {reason: sum(r["interrupted"] == reason for r in unfinished)
                            for reason in ("api_error", "usage_missing", "pending")},
            "unfinished_tokens": sum(r["total_tokens"] for r in unfinished),
            "unfinished_seconds": sum(r["seconds"] for r in unfinished),
            "input_tokens": sum(row["input_tokens"] for row in data.values()),
            "output_tokens": sum(row["output_tokens"] for row in data.values()),
            "total_tokens": sum(row["total_tokens"] for row in data.values()),
            "total_seconds": seconds,
            "failed_tokens": sum(row["total_tokens"] for row in failed),
            "failed_seconds": sum(row["seconds"] for row in failed),
            "paired_median_tokens": statistics.median(r["total_tokens"] for r in paired) if paired else None,
            "paired_median_seconds": statistics.median(r["seconds"] for r in paired) if paired else None,
        }
    return {
        "coverage": {
            "equal": len(by_lang) > 1 and not any(missing.values()), "observed_pairs": len(observed),
            "expected_pairs": len(expected),
            "shared_passes": len(shared), "missing": missing,
        },
        "summary": summary,
        "sessions": rows,
    }


def report(runs, as_json=False, schedule=None):
    result = summarize(runs, schedule)
    if as_json:
        print(json.dumps(result, indent=2, allow_nan=False))
        return

    coverage = result["coverage"]
    print(f"Task-repetition pairs passing in all languages: {coverage['shared_passes']}"
          f" of {coverage['expected_pairs']} pairs; {coverage['observed_pairs']} observed.")
    if len(result["summary"]) == 1:
        print("Only one language; comparison median unavailable.")
    elif not coverage["equal"]:
        print("Warning: coverage differs. Percentages only use recorded sessions; "
              "missing sessions are not counted as passed or failed.")
    for lang, stats in result["summary"].items():
        n = stats["sessions"]
        missing = len(coverage["missing"][lang])
        extra = stats["interrupted"]
        print(f"{lang}: {n} completed sessions, {missing} missing, {stats['attempts']} measured attempts")
        if any(extra.values()):
            print(f"  Outside the pass rate: {extra['api_error']} API errors, "
                  f"{extra['usage_missing']} without usage, {extra['pending']} unfinished. "
                  f"Prior cost: {stats['unfinished_tokens']} measured tokens.")
        if n:
            print(f"  First pass: {stats['first_pass']}/{n} ({stats['first_pass_rate']:.1%}); "
                  f"final pass: {stats['passed']}/{n} ({stats['pass_rate']:.1%}); "
                  f"mean {stats['mean_attempts']:.2f} attempts/completed session")
        print(f"  Measured: {stats['total_tokens']} tokens, {stats['total_seconds']:g} seconds; "
              f"failed sessions: {stats['failed_tokens']} tokens, {stats['failed_seconds']:g} seconds")
        median = (f"{stats['paired_median_tokens']} tokens, {stats['paired_median_seconds']:g} seconds"
                  if coverage["shared_passes"] else "-")
        print(f"  Median of shared passing pairs (including revisions): {median}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--json", action="store_true", help="show summary and session details as JSON")
    parser.add_argument("--raw", action="store_true", help="read attempts from an old experiment raw.json")
    parser.add_argument("--plan", type=argparse.FileType("r", encoding="utf-8"), help="TSV schedule from trial.py plan")
    parser.add_argument("log", type=argparse.FileType("r", encoding="utf-8"), nargs="?", default=sys.stdin,
                        help="JSONL file (default: stdin)")
    args = parser.parse_args()
    try:
        lines = args.log
        if args.raw:
            doc = json.load(lines)
            if not isinstance(doc, dict) or not isinstance(doc.get("attempts"), list):
                raise ValueError("need an object with an attempts list")
            lines = doc["attempts"]
            for row in lines:
                if isinstance(row, dict) and (row.get("input_tokens") is None or row.get("output_tokens") is None):
                    row["usage_missing"] = True
        report(sessions(lines), args.json, args.plan)
    except (ValueError, OverflowError) as exc:
        parser.error(str(exc))
