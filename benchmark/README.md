# Gwejh Code mini benchmarks

English · [Bahasa Indonesia](README.id.md)

Run from the project root with Python 3.9+. Without `--tiktoken`, the
scripts use only the Python standard library and download nothing.

```sh
python3 benchmark/bench.py                         # compact function sizes
python3 benchmark/bench.py --check                 # Gwejh Code + both Python variants
python3 benchmark/bench.py --check all             # plus Go 1.21+
python3 benchmark/bench.py --baseline --check all  # check the first-version functions
python3 benchmark/bench.py --tiktoken              # optional, allow vocabulary download
python3 benchmark/bench.py --baseline --tiktoken   # recount the first version
python3 -B -m unittest discover -s benchmark -v    # offline benchmark harness tests
```

`--check` uses `./target/release/gw run`, or `./gw run` when only the
ready-made package is present. Pick `--check gw`, `--check py`, or
`--check go` for one language. Every function runs with the arguments
and reference results in `bench.py` (18 cases per variant). The exit
code must be zero and stdout must match exactly. This is not a static
check of the Python annotations.

## 1. Reference code length

`--baseline` selects the first sources **for every language**. The
default **compact** profile uses the same contract and cases. Gwejh
Code uses result-type inference, ternaries, filtered `sum`, and
`cumsum`. Python also uses ternaries and `itertools.accumulate`; Go
uses `max` to sum positive mutations. Already-compact solutions are
reused. In `peak`, `cumsum` allocates an array, while `accumulate`
yields values through an iterator. Code size is not a measure of time
or memory.

Each function is counted separately, including its signature,
indentation, one trailing LF, and **the imports the function needs**.
Test wrappers, `package`, the `fmt` import used to print test results,
and callers are not counted. `py` removes only the annotations from
`py_typed`. Go uses tabs per `gofmt`; the rest use four spaces.

Without `--tiktoken`, the table shows UTF-8 bytes and a **rough
estimate** of ⌈bytes/4⌉ per function. That formula even flips the
order of Gwejh Code and `py` on the compact profile. Do not use it to
conclude token savings. `--tiktoken` needs the `tiktoken` package
installed and may download the official vocabulary if it is not
cached yet. Totals for the five functions (`encode_ordinary`,
`tiktoken` 0.14.0):

| Profile | Encoding | Gwejh Code | `py` | `py_typed` | Go |
| --- | --- | ---: | ---: | ---: | ---: |
| First | `o200k_base` | 206 | 143 | 177 | 200 |
| Compact | `o200k_base` | 121 | 116 | 150 | 194 |
| First | `cl100k_base` | 213 | 149 | 183 | 205 |
| Compact | `cl100k_base` | 125 | 119 | 153 | 199 |

In this compact example, Gwejh Code is shorter than annotated Python
and Go, but longer than unannotated Python. If `accumulate` is
already imported, dropping `from itertools import accumulate` and the
blank line cuts both compact Python columns by 5 tokens in each
encoding. These results do not represent the whole language or the
cost of an AI task.

## 2. AI tasks to passing

`trial.py` runs this protocol offline. It does **not** contact an API:
the prompt is sent to a model manually, the answer is pasted back,
reviewed, then handed to the runner. The runner executes the code, so
it is **not a sandbox** — run only trusted code.

```sh
python3 benchmark/trial.py plan > plan.tsv          # balanced task-language order
python3 benchmark/trial.py prompt peak gw --guide mini > question.txt
# ... send question.txt to the model, save the answer as answer.gw, then review ...
python3 benchmark/trial.py submit peak answer.gw --reviewed \
  --log runs.jsonl --attempt 1 --model NAME --tokens 230 24 --model-seconds 1.4
python3 benchmark/usage.py --plan plan.tsv runs.jsonl
```

- The eight tasks in `tasks.json` each have ten hidden cases that do
  not go into the prompt. All numbers are integers and arrays are
  non-empty; both languages use the same contract. `plan` builds a
  random order that balances which language goes first and swaps it
  each repetition.
- `--guide mini` (the default) adds only the short Gwejh Code syntax
  guide. `full` uses the complete guide, `none` adds nothing. The
  guide used is also recorded in the log so configurations do not mix.
- Keep the model, settings, documentation access, machine, and attempt
  limit (default three) the same. On failure the runner prints a
  one-line diagnostic summary; send only that back with the code until
  it passes or the limit is reached.
- Record **total = Σ(input_tokens + output_tokens)** from the API
  `usage` of every call, including context, documentation, error
  messages, and resent revisions. `--tokens` and `--model-seconds`
  are required; the runner rejects zero or negative numbers and
  missing `usage`. Check the provider's definitions so cached or
  reasoning tokens are not counted twice.
- If the provider fails or `usage` is missing, mark the session
  instead of inventing numbers:
  `trial.py interrupt TASK gw api_error --log runs.jsonl`.
  Interrupted sessions count as **neither** failed nor passed code,
  and their cost is reported separately.
- Report the first-failure and final-pass percentages against
  completed sessions. Compare median tokens and time-to-pass only for
  pairs that passed; show failed-session consumption too, never treat
  it as zero or as a pass.

### Summarising API usage

`python3 benchmark/usage.py runs.jsonl` reads the log `trial.py`
writes. The script does not contact an API, ask for a key, or estimate
usage from text length. One line per attempt, in time order. Example
**illustrative data, not experiment results**:

```jsonl
{"lang":"gw","task":"remaining","trial":"1","input_tokens":230,"output_tokens":24,"seconds":1.4,"passed":false}
{"lang":"gw","task":"remaining","trial":"1","input_tokens":275,"output_tokens":25,"seconds":1.6,"passed":true}
{"lang":"py","task":"remaining","trial":"1","input_tokens":235,"output_tokens":30,"seconds":2.8,"passed":true}
```

`seconds` is that attempt's duration alone, including time until the
tests finish, not cumulative time. If one attempt involves several
model calls, sum their usage before recording the line. The starting
cost includes the language guide: `./gw guide` is 182 `o200k_base`
tokens, `./gw guide --mini` is 88 tokens. If the guide is resent on
every revision, use the API's actual input total. Do not record
prompt contents or API keys. Sessions are identified by
`lang,task,trial`. Use a separate log for each model and
configuration; the runner refuses to mix them.

For old experiment results, `usage.py --raw raw.json` reads an
`attempts` list and separates API errors and missing `usage` from the
code pass rate.

## 3. Runtime speed against other languages

`perf.py` runs the same five workloads in Gwejh Code, Go, Python,
Node, and Rust. Each version is written idiomatically in its language
(Go uses `strings.Builder` for concat, Python uses `join`, regex
patterns are compiled once in languages with regex objects) and prints
the same checksum; the harness refuses to compare when checksums
differ. Times are the median of whole-process runs, including
startup, after one warm-up. Gwejh Code is measured twice: the default
TinyCC build (`gw`) and `--release` with the system cc.

```sh
python3 benchmark/perf.py            # median of 7 runs
python3 benchmark/perf.py --runs 9 --only fib,map
```

Last measured: 1.7.2, `--release` build, median of 15 whole-process
runs including startup, milliseconds, on a shared lab VPS under load,
output checksums verified identical. Lower is better; a dash means not
measured on that workload. PHP and Blood were not installed on the lab
machine and were skipped. These figures have not been remeasured for
any later release, including the current 1.9.5, so current speed is
unmeasured and no fastest claim is made.

| Workload | gw --release | Go | Python | Node | Rust |
| --- | ---: | ---: | ---: | ---: | ---: |
| recursive fib(32) | 13.4 | 34.9 | 750.7 | 354.3 | 13.4 |
| append 500k integers + sum | 8.9 | 36.1 | 134.9 | 337.7 | 10.1 |
| concatenate 100k x 10 characters | 4.8 | 20.9 | 54.5 | 281.3 | 6.0 |
| regex find-all 63 KB x 30 | 53.4 | 358.2 | 209.2 | 334.5 | - |
| map: 100k inserts + lookups | 56.4 | 125.1 | 219.0 | 411.1 | 147.9 |

In that 1.7.2 run, `gw --release` was faster than Go, Python, and Node
on all five workloads, tied Rust on fib(32), and was faster than Rust
on append, concatenation, and map operations. That describes the 1.7.2
measurement only.

Historical, superseded by the 1.7.2 measurement above and kept for
history only; do not quote as current: 1.5.3 results on the lab
machine (Xeon E5-2687W v4, Go 1.22, Python 3.12, Node 18, rustc 1.97 `-O`, median of 9 runs, milliseconds):

| Workload | gw | gw --release | Go | Python | Node | Rust |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| recursive fib(32) | 197 | 131 | 34 | 865 | 380 | 21 |
| append 500k int + sum | 74 | 31 | 78 | 146 | 308 | 7 |
| concat 100k x 10 char | 22 | 7 | 16 | 42 | 281 | 5 |
| regex find-all 63 KB x 30 | 244 | 182 | 338 | 215 | 388 | - |
| map 100k insert + lookup | 195 | 154 | 192 | 288 | 527 | 121 |

Reading the historical 1.5.3 table as it was:

- The `--release` build beats Go at append, concat, and regex, roughly
  ties on map, and loses badly at recursive fib (about 4x Go, 6x
  Rust). Function calls still pay a recursion-depth check and codegen
  without aggressive optimisation.
- The default TinyCC build beats Python at every workload and Go at
  regex; it trails Go on the rest.
- Node's numbers on this machine are dominated by roughly 0.4 seconds
  of startup, so the Node column shows start cost more than workload
  speed.
- Rust has no regex in std, so its regex column is empty rather than
  a hand-written matcher. PHP and Blood were not installed on the lab
  machine, so they were not measured in either run.
- The lab machine is shared; absolute numbers shift between runs.
  Rerun on your own machine before quoting them.
