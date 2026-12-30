"""Offline experiment: build pairs, print prompts, test reviewed answers."""

import argparse
import fcntl
import json
import random
import sys
from pathlib import Path

if __package__:
    from . import usage
    from .judge import judge
else:
    import usage
    from judge import judge


ROOT = Path(__file__).resolve().parents[1]
TASKS = {t["id"]: t for t in json.loads((ROOT / "benchmark/tasks.json").read_text(encoding="utf-8"))}
LANGS = {"gw": "Gwejh Code", "py": "Python 3"}
GUIDES = {"mini": "guide-mini.gw", "full": "guide.gw", "none": None}
LIMIT = 3


def plan(repeat, seed):
    # Shuffle pairs, balance the first language and swap on the next repetition.
    rng = random.Random(seed)
    tasks = list(TASKS)
    rng.shuffle(tasks)
    order = {task: i % 2 for i, task in enumerate(tasks)}
    for trial in range(1, repeat + 1):
        rng.shuffle(tasks)
        for task in tasks:
            for lang in (LANGS if (order[task] + trial) % 2 else reversed(LANGS)):
                yield str(trial), task, lang


def prompt(task, lang, guide):
    params = ", ".join(f"{name}: {kind}" for name, kind in task["params"])
    prefix = ""
    if lang == "gw" and GUIDES[guide]:
        prefix = "Syntax example:\n" + (ROOT / GUIDES[guide]).read_text(encoding="utf-8") + "\n"
    return (
        f"{prefix}Write one {LANGS[lang]} function. Only code and standard imports if needed, "
        "without a caller or Markdown.\n"
        f"Contract: {task['id']}({params}) -> {task['returns']}\n"
        + ("[T] means a non-empty array of T.\n" if "[" in params else "")
        + task["prompt"] + "\n"
    )


def check_answer(args, lang):
    source = args.file.read_text(encoding="utf-8")
    gw = ROOT / "gw"
    if not gw.is_file():
        gw = ROOT / "target/release/gw"
    return judge(TASKS[args.task], lang, source, gw=gw)


def record(args, lang):
    if not args.model or not args.model.strip() or (args.config is not None and not args.config.strip()):
        raise ValueError("include --model and a non-empty --config label")
    if args.action == "submit":
        if not args.tokens or min(args.tokens) < 0 or not sum(args.tokens):
            raise ValueError("--tokens INPUT OUTPUT is required from API usage, not an estimate or 0 0")
        if not usage.duration(args.model_seconds):
            raise ValueError("--model-seconds must be the duration until the answer was received (>= 0)")
        if args.log.exists() and args.log.samefile(args.file):
            raise ValueError("log and answer files must differ")
    if args.attempt is None or not 1 <= args.attempt <= LIMIT:
        raise ValueError(f"--attempt must be between 1 and {LIMIT}")
    key = {"task": args.task, "lang": lang, "trial": str(args.trial)}
    settings = {"model": args.model, "config": args.config or "default", "guide": args.guide, "limit": LIMIT}
    # Lock until the append finishes so concurrent submits do not duplicate cost.
    with args.log.open("a+", encoding="utf-8") as log:
        fcntl.flock(log, fcntl.LOCK_EX)
        log.seek(0)
        lines = log.readlines()
        runs = usage.sessions(lines, required=settings) if any(s.strip() for s in lines) else {}
        previous = runs.get((lang, args.task, str(args.trial)))
        if previous and previous.get("interrupted") != "pending":
            raise ValueError("session already passed, was interrupted or reached the limit; use a new trial")
        expected = previous["attempts"] + 1 if previous else 1
        if expected != args.attempt:
            raise ValueError(f"next attempt number: {expected}")
        row = dict(key, **settings, attempt=args.attempt)
        result = None
        if args.action == "interrupt":
            row.update(status=args.reason)
        else:
            result = check_answer(args, lang)
            row.update(input_tokens=args.tokens[0], output_tokens=args.tokens[1],
                       model_seconds=args.model_seconds, test_seconds=result["seconds"],
                       seconds=args.model_seconds + result["seconds"], passed=result["passed"])
        separator = "\n" if lines and not lines[-1].endswith("\n") else ""
        log.write(separator + json.dumps(row, ensure_ascii=False, allow_nan=False) + "\n")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    cmd = parser.add_subparsers(dest="action", required=True)
    schedule = cmd.add_parser("plan", help="TSV order: trial, task, language")
    schedule.add_argument("--repeat", type=int, default=1)
    schedule.add_argument("--seed", type=int, default=20261226)
    show = cmd.add_parser("prompt", help="print the contract without test cases")
    submit = cmd.add_parser("submit", help="execute trusted code, not a sandbox")
    stop = cmd.add_parser("interrupt", help="mark a session interrupted without running code")
    for sub in (show, submit, stop):
        sub.add_argument("task", choices=TASKS)
        sub.add_argument("--guide", choices=GUIDES, default="mini", help="GW guide for this experiment")
    for sub in (show, stop):
        sub.add_argument("lang", choices=LANGS)
    stop.add_argument("reason", choices=("api_error", "usage_missing"))
    for sub in (submit, stop):
        sub.add_argument("--log", type=Path, required=sub is stop, help="JSONL log per attempt")
        sub.add_argument("--trial", type=int)
        sub.add_argument("--attempt", type=int)
        sub.add_argument("--model")
        sub.add_argument("--config", help="model settings label")
    submit.add_argument("file", type=Path, help=".gw or .py answer")
    submit.add_argument("--reviewed", action="store_true", required=True, help="I have reviewed this code")
    submit.add_argument("--tokens", nargs=2, type=int, metavar=("INPUT", "OUTPUT"))
    submit.add_argument("--model-seconds", type=float, help="model call duration only, excluding review")
    args = parser.parse_args()
    if args.action == "plan":
        if args.repeat < 1:
            parser.error("--repeat must be at least 1")
        for row in plan(args.repeat, args.seed):
            print(*row, sep="\t")
        return 0
    if args.action == "prompt":
        sys.stdout.write(prompt(TASKS[args.task], args.lang, args.guide))
        return 0

    lang = args.lang if args.action == "interrupt" else args.file.suffix[1:]
    if lang not in LANGS or (args.trial is not None and args.trial < 1):
        parser.error("use a .gw or .py file and a positive --trial")
    if not args.log and any(x is not None for x in (args.trial, args.attempt, args.model, args.config,
                                                     args.tokens, args.model_seconds)):
        parser.error("--log is needed to record usage")
    if args.trial is None:
        args.trial = 1
    try:
        result = record(args, lang) if args.log else check_answer(args, lang)
    except (OSError, ValueError) as exc:
        parser.error(str(exc))
    if result is None:
        print(f"Interrupted: {args.reason}. Not counted as a code failure.")
        return 0
    if result["passed"]:
        print(f"Passed {args.task}/{lang}, {len(TASKS[args.task]['cases'])} cases.")
        return 0
    print(f"Failed: {result['feedback']}")
    if args.attempt == LIMIT:
        print("Attempt limit reached.")
    else:
        print("Fix it. Send only the complete replacement code.")
    return 1


if __name__ == "__main__":
    sys.exit(main())
