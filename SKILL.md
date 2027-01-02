# Gwejh Code — agent skill

Version 2.1.3. `selfhost/gwc.gw` is the unified self-hosted subset
compiler (check + emit + emit-wasm + fmt + pkg local/git/registry/publish
+ bindgen + full lsp + eval/test/fuzz/signatures/guide/--licenses +
check --json/--lib + stdin + --version + build/run
via cc, an embedded TinyCC/musl payload appended to the
gwc file (seed-build.sh --payload; SHA-256 verified,
pure-.gw inflate, atomic cache extraction verified
against the payload MANIFEST.sha256 on every use), or a
companion gwc-payload beside it, with
--release/--static/--target aarch64/cache; the first binary builds from the
checked-in C seed with cc + gzip only, no Rust bootstrap);
`gw` remains the authority. The `.gw` checker agrees with
`gw check` on the measured corpus (315 `check.sh` cases,
151 parser files),
including the non-blocking scheduler methods
(`future.ready()`/`wait(ms)`, `channel.try_recv()`/
`recv_timeout(ms)`/`len()`, `yield_now()`) and multi-channel
`select_recv(ch1, ch2, ..., timeout_ms) -> (int, T?)`, the
emitter passes the scheduler example too (scheduler methods
and `select_recv` included; dynamic regex
family over the embedded native NFA/Pike core, runtime/const
NUL strings, `Json.obj`/`{str: Json}` aliasing, FFI concrete
generic records with scalar fields, JSON, `std:http`, and
`type_name`, non-scalar spawn returns and channel elements, and optional-function map values included; emit corpus 122 positive / 33
rejected), the Wasm subset covers records, generics,
inheritance/interfaces/traits, imports, enums, maps,
optionals, results, tuples, `match`, closures with
by-reference capture, slicing, spread, comprehensions, rest
parameters, eager async/spawn/await/channel, throw/catch/
finally, `bytes` values, `type_name`, general externs as
`env.<name>` host imports, `std:queue`, `std:http`
(`http_get`/`http_post` host imports, `http_serve` in-module
over the tcp host), and the tcp/clock/fs builtins as
`env.<name>` host imports with native signatures and failure
values, the channel scheduler methods and `select_recv`,
and a catchable host `read_file` throw (rest-function
values, async and defaulted functions as values, `env_get` as the `env.env_get` host import, host builtins inside lambdas, and `run_cmd`/`run_cmd_input` as the `env.run_cmd` host import; printing a `ptr` refused;
`future.ready()`/`wait(ms)` and the `ptr` builtins
included), and LSP diagnostics match the Rust
server on 191/191 measured cases. Chunk-list string building and a
hash map index cut emitting `gwc.gw` to about 41 s and
checking it to about 18 s on the lab VPS. `_` is a reusable
discard, non-void fall-through is E209, Wasm maps accept
`{str: T}`, and `std:dotenv` / `std:roman` are available.

Gwejh Code is a statically typed language that compiles `.gw` files
to native Linux x86-64 binaries. This file is the short contract an
agent needs to write, check, and ship a program without guessing.

## Commands

```sh
gw check FILE.gw        # type-check only, fast
gw check --json FILE.gw # one JSON diagnostic on failure
gw run FILE.gw          # compile and run
gw build FILE.gw -o app # static native binary
gw test FILE.gw         # run test_* functions
gw ast FILE.gw          # stable AST text (self-hosting parser diff)
gw signatures FILE.gw   # JSON lines: name, params, returns, needs
gw guide                # runnable tour of the language
gw fmt FILE.gw          # format in place
gw wasm FILE.gw         # WAT for the Wasm subset (see below)
```

## Language in one screen

```gw
record User { name: str, age: int = 0,
    fn greet() -> str = "hello " + self.name }
fn load(path: str) needs fs -> str { return read_file(path) }
fn total(xs: [int]) needs pure -> int = sum(xs)
let user = User{name: "Rina"}
print(user.greet(), total([1, 2, 3]))
```

- Types: `int float bool str bytes [T] {str: T} T? T! (A, B)
  fn(A) -> B ptr`, records, enums, generics `fn id[T](x: T) -> T`.
- Errors are values: `T!` with `ok` / `err` / `try`; exceptions
  (`throw` / `try` / `catch` / `finally`) cross many layers.
- Effects: `fn f() needs fs, clock` declares capabilities
  (`fs net clock env process random io`, or `pure`; `time` =
  `clock`, `subprocess` = `process`). Callers must declare the
  same effects or wrap the call in `provide fs { ... }`. With
  `--strict-effects` (`gw`/`gwc check|build|run|test|eval`) every
  function, `main` included, must declare exactly the effects it
  uses transitively: missing is `E230`, unused/unknown/duplicate
  is `E233`. Std: callers are charged inferred effects; a lambda
  charges its referencing function; `extern` counts as `process`.
- `match` is exhaustive (E211): cover every enum variant,
  `true`/`false`, `some(v)`/`none`, or `ok(v)`/`err(e)`, or add
  an `else` arm with a body; other subjects always need the
  `else`. A variable/`const` case is one equality test, never
  coverage. An exhaustive match whose arms all return counts as
  returning on every path.
- Ownership: `move xs` transfers a non-copy value; using it
  afterwards is `E231`. Aliases share ownership: after `let b = a`
  (or `b = a`, `let b = box.items`, `box.items = a`), moving
  either name moves both, until a plain assignment gives one
  a new value. `borrow xs` reads without moving; the same
  statement may not also move or assign `xs` (`E232`). A plain
  assignment revives a moved variable, a compound assignment does
  not. After `if`/`match`/`try`/ternary a variable is moved only
  when every fall-through branch moved it (or it was already moved
  and not every branch revived it). A loop body must reassign an
  outer variable it moves before the next iteration, `continue`,
  or `break`. Copy types (`int`, `str`, ...) are exempt from move.
  See `examples/ownership.gw`.
- Concurrency: `async fn` returns `Future[T]`, `await` waits;
  `spawn(closure)` and `channel[T]()` run worker threads.
  Writing a variable captured by a spawn closure, writing it
  in the enclosing thread before awaiting the spawn/async
  reader, spawning or calling a stored handler that writes a
  capture on another thread, using a value after sending it
  through a channel, or passing a local to an async function
  that writes it, is a compile-time data-race error (E233);
  await first, return results, or send a copy/fresh value.
- Memory: arena allocation plus a tracing collector
  (`gc_collect()`, `gc_stats()`); `arena_mark`/`arena_reset` for
  loop iterations.
- FFI: `extern "lib" fn name(x: int) -> int`, with `ptr`, record
  structs by value, varargs, and `fn` callbacks.
  `gw bindgen [--lib NAME] [-I DIR] [-D NAME[=VALUE]] [-U NAME]
  [--include-system] [--no-includes] FILE.h` generates the
  wrapper from a C header subset (LP64): includes followed
  (quoted: file dir then `-I`; angle: `-I` plus system dirs
  with `--include-system`), conditionals and macros expanded,
  prototypes/typedefs/enums/`#define` constants, exact-layout
  records by value, sized structs/unions as layout consts +
  `ptr` accessors; the rest is a `// skipped:` comment.
- Wasm subset (`gw wasm`): int, float, bool, str, `[int]`, `[str]`,
  records (int/float/bool/str/`[int]`/record/`{str: int}` fields,
  methods, record params/returns), and `{str: int}` maps with
  entry assignment. Host imports: `env.print_i64`,
  `env.print_f64`, `env.print_str`. Bool prints as 1/0; anything
  outside the subset errors by name. See `examples/wasm2.gw`.
- Stdlib modules: `import "std:http"` (client, `http_serve`, and
  the 1.5.2 `HttpRouter` with `:param`/`*` patterns, query/header
  parsing, 404/405, size caps; both serve entry points run every
  connection as a cooperative green task on the `tcp_reactor_*`
  epoll/poll scheduler, one thread for thousands of slow clients,
  as does `std:ws` `ws_serve`), `std:https`, `std:db`, `std:set`,
  `std:queue`, `std:task`, `std:csv`, `std:config`, `std:log`,
  `std:xml`, `std:ws`, `std:sql` (bound `?` parameters via
  `exec_params`/`query_params`, `tx(handler)` transactions),
  `std:ui` (terminal table/menu/choose/confirm/progress; no GUI),
  `std:ai`, `std:image`, `std:audio`, `std:math`, `std:path`,
  `std:text`, `std:time`, `std:uuid`, `std:base32`, `std:jsonpath`,
  `std:heap`, `std:bloom`, `std:trie`.
  Full list in STDLIB.md; examples in `examples/stdlib3.gw` and
  `examples/sqlite.gw`.
- Self-hosting checker (`selfhost/checker.gw`, 1.5.1): follows
  relative `.gw` imports transitively, merging declarations;
  cycles and missing files are errors, `std:`/`pkg:` imports are
  rejected as unsupported. Verify with `sh selfhost/check.sh`.

## Rules for agents

1. Run `gw check` before `gw run`; fix the first diagnostic first.
2. Read `gw signatures` instead of guessing a function's effects.
3. Prefer `T!` results for nearby failures, exceptions for deep
   call stacks, channels over shared mutable state.
4. Never invent a builtin: check STDLIB.md or `gw guide`.

## Adoption: internal agent scripts

Default for an agent or subagent writing a throwaway internal batch
script (file check, text transform, report, log tally, small data
cleanup): write it in `.gw` and run it with `gwc`. That keeps the
script statically checked, effect-visible, and reusable as a native
binary, and it exercises the language on real work instead of only
on its own test corpus.

Use Python only when the job needs an ecosystem library Gwejh Code
does not have yet (for example a spreadsheet, image, PDF, or ML
library, or a vendor SDK with no `.gw` binding). Name the missing
library in the report, keep the Python part as small as that library
boundary allows, and do not move the whole batch to Python for
convenience. If a builtin or `std:` module already covers the need
(check STDLIB.md first), the script belongs in `.gw`.

### Workflow

```sh
gwc check script.gw              # type-check first, always
gwc run script.gw -- arg1 arg2   # args() sees only what follows --
gwc build script.gw -o script    # native binary for repeated runs
gw check script.gw               # gw is the authority when they differ
gw run script.gw -- arg1 arg2
gw build script.gw -o script
```

Fix the first diagnostic first; never edit around a checker error by
deleting the check. Report the exact command run and its output, not
just that the script was written. A passing `gwc check` does not prove
`gwc run` or `gwc build`: the emit subset is smaller than the checker (at 1.9.9
`list_dir` checks but does not emit).
Run the script once on bounded fixture input before reporting it works;
when emit refuses a builtin, narrow the script (for example
explicit paths instead of a directory listing) or fall back
to `gw`, and name the gap in the report.

### Bounds every agent script keeps

- Named inputs only: take paths from `args()`, never walk a whole
  tree or home directory unless the task says so, and say when a
  scan is non-recursive.
- No in-place overwrite: write to a distinct output path, prefer
  `write_file_atomic(path, text, 0o644)`, and check its `bool`.
- Check `exists(path)` before `read_file(path)` for optional input;
  `read_file` aborts on a missing file.
- Exit codes carry the verdict: `0` ok, `1` check failed or input
  missing, `2` bad usage. Print a one-line summary with counts.
- No secrets in arguments, output, or the script itself; pass
  configuration by file path or environment name, not by value.
- Subprocesses via `run_cmd([argv...], timeout_ms, max_bytes)` with
  an argv array, never a shell string built from input.
- Keep it small: one file, top-level statements plus a few helper
  functions, no imports beyond the `std:` modules actually used.

### Patterns (bounded, runnable examples)

```sh
# File check: named files only, ok/missing per match + summary
gwc run examples/agent-file-check.gw -- .gw examples/agent-report.gw examples/agent-text-transform.gw

# Text transform: literal replace, distinct output, atomic write
gwc run examples/agent-text-transform.gw -- in.txt out.txt old new

# Report: tally key=value lines across the named files, sorted keys
gwc run examples/agent-report.gw -- run1.log run2.log
```

Copy the shape, not just the code: validate `args()` length first,
refuse unsafe combinations (same input/output path, empty search
text), count what changed, and end with a summary line a parent
agent can quote verbatim.
