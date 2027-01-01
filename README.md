<p><img src="docs/logo.svg" alt="Gwejh Code" width="420"></p>

# Gwejh Code

**A statically typed language for command-line programs. On Linux x86-64, one build produces one static executable.**

[![Version](https://img.shields.io/badge/version-1.9.9-blue)](https://github.com/gwejhLabs/gwejh-code)
[![License](https://img.shields.io/badge/license-Apache--2.0-green)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-lightgrey)](#installation)

English · [Bahasa Indonesia](README.id.md)

Gwejh Code is a small language for command-line programs. Source files end
in `.gw` and the compiler is called `gw`. On Linux x86-64 a build produces
a single static executable you can copy to another Linux x86-64 machine and
run as-is; macOS arm64 builds and runs programs through the system `cc`,
and Windows currently supports the frontend commands only (see the
platform table under Installation). The syntax stays deliberately narrow: one clear way to do each
task, types checked before anything runs, and errors reported in one line
with the exact file, line, and column.

```gw
record User {
    name: str,
    age: int = 0,
    fn greet() -> str = "hello " + self.name
}

fn total(...nums: int) -> int = sum(nums)

let user = User{name: "Rina", age: 20}
print(user.greet())
print(total(1, 2, 3))
print([x * 2 for x in [1, 2, 3] if x > 1])
```

```text
hello Rina
6
[4, 6]
```

## Installation

Prebuilt `gw` binaries for each platform below are published on the
[Releases page](https://github.com/gwejhLabs/gwejh-code/releases) from
version tags, built and smoke-tested in CI (`tools/smoke.py`). Support
is not equal on every platform yet — this table is the honest state:

| Platform | `gw` binary | `check`/`fmt`/`lsp`/`wasm`/`emit-c` | `run`/`build`/`test`/`eval` | Built programs |
|---|---|---|---|---|
| Linux x86-64 | static musl | yes | yes, embedded TinyCC (`--release` needs `cc`) | one static executable |
| macOS arm64 | dynamic | yes | yes, via the system `cc` (Xcode Command Line Tools, `xcode-select --install`) | normal dynamic executable |
| Windows x86-64 | dynamic | yes | not yet — clear `E_BUILD` error | — |

On macOS, HTTPS programs additionally need OpenSSL (`brew install
openssl@3`); on Linux they link the system `libssl.so.3`. The macOS and
Windows builds are new: CI builds and smoke-tests them on every change,
but Linux x86-64 remains the reference platform.

There are two ways to build a compiler from source. The
self-hosted `gwc` needs no Rust at all: the repository carries a
checked-in C seed (`selfhost/seed/`, the C that `gwc` emits for
its own source, with SHA-256 sums), and a system `cc` builds
it (`gzip` is optional; `python3` or `perl` decompress the
seed without it), after which it rebuilds itself and must
re-emit the seed byte-identically. With a TinyCC/musl payload
already at hand -- built once with a `cc`, or extracted from a
release `gwc` -- `seed-build.sh --no-cc` bootstraps with no
system `cc` at all: the payload TinyCC compiles the seed and
`gwc` self-builds through it (`make seed-no-cc-check` proves
it in a `PATH` with no `cc`/`gzip`/`tar` present). That path is proven on Linux x86-64; CI also carries
Linux arm64 and macOS seed jobs running the same proof
and a Windows job probing the guarded GC root scan plus
an inventory of the POSIX calls still blocking a Windows
seed build, none of them yet verified on a runner (see
`selfhost/seed/README.md`). `gwc` is not a
drop-in `gw` (subset checker/emitter; `emit`/`emit-wasm`
command names), and the release page publishes it as the
`linux-x86_64-gwc-seed` archive next to the `gw` archives.
Its single `gwc` file carries the TinyCC/musl payload
embedded in it (the seed build embeds it by default on
Linux x86-64 -- `make seed`; `--payload` forces the embed
and `--no-payload` forces the plain gwc, which is also
what a default build off Linux x86-64 produces, with the
reason named. The payload archive is appended after the
ELF; gwc verifies its SHA-256,
inflates it with a pure-Gwejh-Code inflate, extracts it
atomically into a cache, and re-verifies every payload
file against the payload `MANIFEST.sha256` before use,
re-extracting a cache entry that fails), so its
`build`/`run` need no
system `cc` and nothing beside `gwc`, producing static
musl executables. A plain `gwc` without the embedded
archive falls back to a companion `gwc-payload/` directory
beside it (TinyCC + musl from `vendor/`), then to a system
`cc`. See `selfhost/seed/README.md` for provenance and the
remaining dependencies.

```sh
git clone https://github.com/gwejhLabs/gwejh-code.git
cd gwejh-code
make seed       # ./gwc from the C seed (payload embedded by default on Linux x86-64)
./gwc check examples/stock.gw
./gwc run examples/stock.gw
```

To build the Rust `gw` itself you need Rust/Cargo 1.77 or newer.
Linux also needs GCC, binutils, and GNU Make (TinyCC and musl sources
are vendored under `vendor/`); macOS and Windows build the frontend
with Cargo alone. The compiler has no external crate dependencies.

```sh
git clone https://github.com/gwejhLabs/gwejh-code.git
cd gwejh-code
make test       # 158 tests
make build      # target/release/gw
```

For the static, portable `./gw` binary, add the musl target first:

```sh
rustup target add x86_64-unknown-linux-musl
make portable   # builds and installs ./gw
./gw --version  # Gwejh Code 1.9.9
```

## Quick start

```sh
./gw eval 'sum(x * x for x in range(1, 5))'   # 30
./gw check examples/stock.gw                   # silent, exit 0
./gw run examples/stock.gw
./gw build examples/stock.gw -o stock           # one static executable
./stock
```

A program is either top-level statements or a `fn main()`. Semicolons are
optional. `gw check` never runs your code; on failure it prints one
diagnostic such as `main.gw:2:11 E205 unknown variable 'missing_var'`, or
structured JSON with `gw check --json`. Note that `gw run` and `gw eval`
execute the code you give them — they are not a sandbox.

## Features

- **Types:** `int` (signed 64-bit, checked overflow), `float` (f64),
  `bool`, `str` (UTF-8), `bytes`, homogeneous arrays `[T]`, string-keyed
  maps `{str: T}`, records with methods and field defaults, enums with
  `match` (equality cases over any comparable subject, plus binding
  cases `case some(v)` / `case ok(v)` / `case err(e)`), tuples,
  optionals `T?` with `none` / `??` / `?.`, and results
  `T!` with `ok` / `err` / `try`. Integer and float never mix silently.
- **Functions:** expression bodies (`fn f(x: int) = x + 1`), grouped
  parameters, defaults, rest parameters, spread, pipes (`x |> trim()`),
  function values, and lambdas with by-reference closure capture
  (`examples/closure.gw`).
- **Ownership:** `move xs` transfers a non-copy value and later use
  is a compile error (`E231`); `borrow xs` reads without moving and
  conflicts with a move or assignment of `xs` in the same statement
  (`E232`). Ownership is alias-aware: after `let b = a`, moving
  either name moves both, until a plain assignment gives one of
  them a new value; a field/index read or store aliases the root
  local the same way (`let b = box.items`, `box.items = a`).
  A plain assignment revives a moved variable.
  Branches merge by fall-through path, and a loop body must reassign
  an outer variable it moves before the next iteration
  (`examples/ownership.gw`).
- **Effects:** `fn load() needs fs, clock` declares capabilities
  (`fs net clock env process random io`, or `pure`; `time` and
  `subprocess` spell `clock` and `process`). By default only a
  written `needs` clause binds. With `--strict-effects`
  (`gw`/`gwc check|build|run|test|eval`) every function, `main`
  included, must declare exactly the effects it uses, transitively
  through calls: a missing effect is `E230`, an unused, unknown, or
  duplicated declaration is `E233`. `provide fs { ... }` satisfies
  effects at a call site without a declaration. Std: functions
  declare nothing; callers are charged the effects inferred from
  their bodies. A lambda charges the function that references it,
  and an `extern` call counts as `process`
  (`examples/effects.gw`).
- **Data work:** comprehensions and reductions
  (`sum(x for x in xs if x > 0)`), slices, string interpolation
  (`"hello ${name}"`), and structural `print` / `str` / `==` for arrays,
  maps, and records.
- **Standard library:** text and array helpers, a regex engine without
  backtracking (Thompson NFA + Pike VM, so hostile patterns cannot hang
  your program), bounded JSON, dates, base64/URL/CRC32, SHA-1/256/512,
  HMAC, HKDF, AES-GCM/CBC, X25519, zlib/gzip with output caps, files with
  atomic writes, TCP with `fd_poll` for single-threaded event loops, and
  `run_cmd` for subprocesses without a shell, with timeout and output
  limits. Modules: `std:queue`, `std:set`, `std:http`, `std:https`,
  `std:db`, `std:task`, `std:csv`, `std:config`, `std:log`,
  `std:xml`, `std:ws`, `std:sql`, `std:ui`, `std:ai`, `std:image`,
  `std:audio`, `std:math`, `std:path`, `std:text`, `std:time`,
  `std:uuid`, `std:base32`, `std:jsonpath`, `std:retry`,
  `std:validate`, `std:money`, `std:geo`, `std:semver`,
  `std:units`, `std:cache`, `std:ratelimit`, `std:diff`,
  `std:heap`, `std:bloom`, `std:trie`, `std:hash`, `std:color`,
  `std:fuzzy`, `std:glob`, `std:stack`, `std:graph`,
  `std:unionfind`.
- **FFI:** `extern "m" fn sqrt(x: float) -> float` calls C library
  functions with int/float/bool/str/ptr, plain record structs by
  value, `fn` callbacks, and varargs; `ptr_alloc`/`ptr_read_int`
  and friends move raw memory. Programs that call externs link
  against the system libraries and are ordinary dynamic binaries.
  The self-hosting emitter covers the same surface for libc and
  libm (emitted C links `-lm`); see `examples/ffi.gw` and
  `selfhost/emit-cases/27-ffi-*.gw`.
- **Packages:** `gwejh.json` manifests, a lockfile with SHA-256 hashes,
  and `gw pkg search` / `gw pkg add` against a static public index.
  Installing copies `.gw` files only; package code never runs at install
  time. `gw pkg publish [DIR] --registry PATH` publishes into a local
  registry folder (or `registry.json`): the package is copied under
  `packages/<name>/<version>/`, its hash is recorded in the index, and
  a published name+version is immutable. Consumers use it through
  `GW_REGISTRY=file:///path/registry.json`; host the same folder
  (for example on GitHub Pages) to serve it publicly, no server needed.
  `gw pkg add NAME` installs the newest version in the index.
- **WIT / WASI Preview 2:** `gw bindgen FILE.wit` generates `.gw`
  records, enums, and throwing function stubs from a WIT
  interface/world (see `examples/wit/calculator.wit`); the output is
  ordinary Gwejh Code that `gw check --lib` proves.
  `gw bindgen --component FILE.wit` emits Component Model WAT with
  component types, interface imports, and exports; scalar exports
  are lifted from a core stub with `canon lift`, while compound
  signatures (string/list/record/option/result) are imported and
  re-exported until canonical ABI lowering glue lands.
  `gw bindgen --validate FILE.wat` structurally checks component
  WAT; assembling and validating the binary still needs
  `wasm-tools`.
- **Self-hosting:** `selfhost/` contains a lexer, parser, checker, and C emitter
  subset written in Gwejh Code itself, split into short modules
  under `selfhost/emit/` and `selfhost/checker/`. `gw ast file.gw`
  prints a file's syntax tree as indented text;
  `selfhost/parser.gw` prints byte-identical output on 99 files,
  `selfhost/checker.gw` agrees with `gw check` on 186 parity cases,
  and the emitter reaches a fixed point: it compiles itself twice
  and the two C outputs match byte for byte
  (`sh selfhost/bootstrap.sh`). The Rust compiler remains the
  stage-1 bootstrap that produces the first emitter binary.

## Tooling

| Command | What it does |
|---|---|
| `gw check FILE [--json] [--lib]` | Type-check without running |
| `gw run FILE [-- ARGS...]` | Compile and run |
| `gw build FILE [-o PATH] [--release] [--target aarch64]` | Standalone binary |
| `gw test FILE` | Run assertions, nonzero exit on failure |
| `gw eval '1 + 2'` | Run a snippet, print its last value |
| `gw fmt FILE [--check]` | Format in place |
| `gw ast FILE` | Print the syntax tree as indented text |
| `gw lsp` | Language server over stdio (a VS Code extension lives in `editors/vscode/`) |
| `gw pkg init\|search\|add\|install\|verify\|list` | Packages |
| `gw pkg publish [DIR] --registry PATH` | Publish a package to a local registry |
| `gw bindgen [--component] FILE.wit [-o OUT]` | WIT to `.gw` stubs or component WAT |
| `gw bindgen --validate FILE.wat` | Structural check of component WAT |
| `gw emit-c FILE` | Emit the generated C |
| `gw wasm FILE` | Emit WebAssembly text (WAT) for the Wasm subset |
| `gw fuzz FILE [N]` | Deterministic parse mutations, no execution |
| `gw guide [--mini]` | Runnable syntax summary, handy as AI context |

## Documentation

- [Tutorial](TUTORIAL.md) — step by step, in English
- [Language guide](LEARN.md) — compact English reference
- [Standard library](STDLIB.md) — every builtin, per function
- [Design decisions](DESIGN.md) — why the language stays narrow
- [Examples](examples/) — small programs you can run and change:
  `cashier.gw`, `stock.gw`, `voucher.gw`, `schedule.gw`, `student-grades.gw`,
  `recap.gw`, `foundations.gw` (feature tour), `ownership.gw`,
  `ffi-sdl.gw`, plus two
  multi-file projects
- Bahasa Indonesia: [README.id.md](README.id.md),
  [learning guide](LEARN.id.md), [tutorial](TUTORIAL.id.md)
- Website: <https://gwejhlabs.github.io/gwejh-code/>

## Status and limitations

Version 1.9.9 is an early release aimed at small CLI programs, with
Linux x86-64 as the reference platform and macOS/Windows support as
described under Installation. The limits below are current and
deliberate; each one is
stated plainly so you can decide whether the language fits your program.

- Inheritance is single, with method override; interfaces and
  traits cover shared behavior. Records with methods and
  composition cover the common cases.
- Failures are usually values (`T!` results, `ok` / `err` / `try`);
  exceptions exist for crossing many call layers.
- `await` blocks the current thread until the future completes; it is
  not cooperative suspension. The non-blocking scheduler surface is
  `future.ready()` / `future.wait(timeout_ms)`,
  `channel.try_recv()` / `channel.recv_timeout(timeout_ms)` /
  `channel.len()`, `yield_now()`, and
  `select_recv(ch1, ch2, ..., timeout_ms) -> (int, T?)`, which
  waits on several same-element channels in one call and returns
  the index a value came from (`-1`/`none` on timeout, throw when
  every channel is closed and drained): poll many futures/channels
  and block only up to the next deadline (see
  `examples/scheduler.gw`). A task
  that never awaits, sleeps, or yields holds its worker thread.
  Awaiting a future more than once, or from several threads at once,
  is safe: one awaiter joins the worker and the rest read the cached
  result (a failed future rethrows on every await). Queued channel
  values and future results are GC roots, and a finished future does
  not block `gc_collect` until awaited. `arena_reset` refuses
  (returns false) while a worker runs. Shared mutable values need a
  channel or other synchronization.
- Memory is a hybrid: arena allocation plus a tracing collector that
  frees whole arena blocks containing no live object. A block with one
  live object is retained whole, so fragmentation is bounded by block
  size, not object size. `arena_mark` / `arena_reset` still work for
  loop iterations.
- `std:http` is plain HTTP. `std:https` is a native OpenSSL client;
  programs using it link `libssl.so.3`, other programs stay static.
- FFI callbacks capture through a pool of 32 trampoline slots
  per extern parameter, so nested or concurrent calls to the
  same extern each keep their own closure. A callback that
  entered and finished during the call is treated as synchronous
  and its slot is freed; one that never entered (`atexit`, a
  thread start routine that has not run) or is still in flight
  when the call returns is pinned as a GC root, so collection
  before its first callback cannot free it and `arena_reset`
  refuses while it is pinned. Pinned slots are reused
  round-robin only when no free slot remains, so at most 32
  retained callbacks per parameter stay distinct; a callback
  that entered and finished during the registering call and is
  also retained for later calls looks synchronous, so its slot
  may be reused. A `str` copy handed to an extern that also
  takes a callback is pinned in a bounded ring instead of freed
  at return, because the foreign side may retain it. Allocation
  stays lock-free until the first extern call, then takes the
  synchronized path. A callback may run on a foreign thread
  created by the library, before any spawn: `gc_collect` /
  `arena_reset` refuse from then on, because that thread's stack
  is never scanned for roots.
- The self-hosting checker is a subset: it follows relative `.gw` imports,
  `pkg:` imports resolve through `.gw-packages` searched upward
  like the compiler, known `std:` modules register full
  signatures (parameter names, argument types, result types,
  record fields, and methods) so std arguments are checked like
  user functions, and builtins outside its table type as
  unknown. The Rust compiler
  is the authority.
- The Wasm target is a subset: int, float, bool, str, arrays of
  any supported type (nested arrays, `[int?]`, `[int!]` included),
  records with methods, `{str: int}`, `{str: float}`, `{str: bool}`, and `{str: str}` maps,
  enums, `match`,
  optionals `T?` (`??`, `?.`, `if let`), and results `T!` /
  `(T, E)!` (`ok`/`err`, `if ok`, `try`, `is_none`, `unwrap_or`)
  over those types. Bool prints as 1/0 through the host imports,
  and division by zero or a missing map key traps. Everything
  else errors by name; see `examples/wasm.gw` through
  `examples/wasm12.gw`. The self-hosted `gwc emit-wasm`
  additionally covers throw/catch/finally, `bytes` values,
  `type_name`, general externs as `env.<name>` host imports,
  `std:http` through host imports (`http_serve` runs
  in-module over the tcp host), and the tcp/clock/fs
  builtins as `env.<name>` host imports with native
  signatures and failure values, the channel scheduler
  methods and `select_recv`, and a catchable host
  `read_file` throw, `future.ready()`/`wait(ms)`, and
  the `ptr` builtins over linear memory;
  rest-function values and `run_cmd`/`run_cmd_input`
  as the `env.run_cmd` host import, `env_get`,
  `int(str)` conversion with the native `R008`/`R001`
  abort lines, and printing a `ptr` or a closure in the
  native top-level and container-slot forms; converting
  `float(str)` converts exactly as natively (strtod
  grammar, round-to-nearest), a Future/Channel prints as
  the native word `record`, and `std:time`, `std:uuid`,
  `std:base32`, and `std:jsonpath` are inlined there;
  `std:https` keeps the native validation and then
  returns a clear err, since the Wasm host has no TLS.
- Ownership checking is definite-move only, with no lifetimes:
  `borrow xs` lasts one statement and the borrowed value is an
  ordinary value. A variable moved in only one branch counts as
  alive after the branch; loops are stricter and reject that move
  unless the variable is reassigned in the body.

## Recent releases

- **1.9.9** — binding match patterns and stored-closure
  spawn in the emitter: `case some(v)` / `case ok(v)` /
  `case err(e)` bind the payload (`_` discards; sibling
  cases may bind the same name at different types; a
  wrong subject shape is E211 and a name already in use
  is E204, identical from both checkers) in the Rust
  checker, C emitter, and Wasm backend and in the .gw
  checker, emitter, and Wasm backend. The Rust Wasm
  backend also matches over optional, result, and array
  subjects by structural equality, as the .gw Wasm
  backend already did. The self-hosted C emitter now
  spawns a stored closure value -- a variable, container
  element, or record field -- through one cached helper
  per closure type, with captures read through their
  shared cells at call time and a worker throw
  reappearing at await; which stored closures may spawn
  stays the checker's E233 call. Corpus exact on 316
  reject, 51 ok, and 8 strict cases; emit corpus 155
  positive and 42 negative, Wasm positive cases 15 to
  16. Seed refreshed once in this release.

- **1.9.8** — checker residuals closed and a faster
  emitted GC collector: stored spawn closures keep their
  identity through ternary choice and append (read-only
  captures accepted, a writing branch is the exact E233),
  `select_recv` arity is E207 and a local `select_recv`
  shadow wins (a non-function shadow is the exact E206),
  `some(value)` is an optional constructor in expressions
  and match patterns (shadowable by a user or local
  `some`), and an annotated optional ternary keeps its
  optional context, so a `none` branch is accepted for
  optional values, optional-returning lambdas, and
  optional function assignment; native emit, the .gw
  emitter, and both Wasm backends handle `some(value)`
  and the optional ternary. Corpus exact on 313 reject,
  50 ok, and 8 strict cases; emit corpus 153 positive
  and 42 negative, Wasm positive cases 14 to 15. The
  emitted collector caches its scratch buffers between
  collections, radix-sorts block addresses, and sweeps in
  address order: on the lane measurement (lab VPS under
  load, nice) the TinyCC seed check of `gwc.gw` went
  from 150.7/155.3 s to 64.0 s and the cc -O1 check from
  62.2 s to 48.1 s, emit output byte-identical at the
  fixed point. Seed refreshed once in this release.

- **1.9.7** — checker unknown-typed holes closed: a
  recursive function without a return annotation is E208
  before any body is checked (mutual recursion, record
  methods, lifted lambdas, and imported modules in the
  Rust call_order grouping and report order), and an
  unannotated lambda gets its return type inferred at its
  reference site, so a field or method on either call
  result is checked against a concrete type (void
  included, E212 at the value). Corpus exact on 313
  reject, 47 ok, and 8 strict cases; the check-tools LSP
  diagnostic count is now taken from the corpus itself
  instead of a hard-coded number. Seed refreshed once
  in this release.

- **1.9.6** — checker parity for builtin and call argument
  order, optional Channel/Future methods, generic
  instantiation diagnostics, recursive return types, void
  bases, index assignment, and empty literals (corpus exact
  on 303 reject, 45 ok, and 8 strict cases); Wasm extern
  callbacks through a function-pointer table and host
  bridge (superset cases 57 to 59, atexit/qsort/bsearch over
  the table with distinct handlers last-registered first,
  record parameters and returns flattened to leaf fields);
  and the
  parser expression-height limit removed, so long flat
  chains parse, check, and emit linearly in Rust and .gw
  while true nesting still rejects at depth 48. Seed
  refreshed once in this release.

- **1.9.5** — reentrant FFI callback pools (32 slots per
  extern callback parameter), foreign-thread GC roots,
  and locked allocation only from the first extern call;
  the plain seed build now embeds the TinyCC/musl payload
  by default on Linux x86-64, so `make seed` produces the
  single-file `gwc` needing no companion payload and no
  system cc at use time (`--no-payload` / `make seed-plain`
  opt out). Seed refreshed once in this release.

- **1.9.4** — Wasm NUL strings, extern records (including
  generic and inherited), and nested and bare `Json` values;
  docs honesty ledger for the 1.9.3 measurements. Wasm
  superset cases 52 to 57 (`selfhost/PARITY.md`). Seed
  refreshed once in this release.

- **1.9.3** — runtime thread races, emitter comparison and
  array-concat parity, Wasm memoized generic inference and
  json/std inlining, checker diagnostics, seed CI. Measured
  on the merged tree (`selfhost/PARITY.md`): `cargo test`
  158 tests, parser 165 files byte-identical to `gw ast`,
  checker 421 parity cases, emit corpus 151 positive cases
  matching `gw run` byte for byte and 42 rejected clearly,
  examples 49/49, Wasm 14 cases matching `gw wasm` byte for
  byte plus 52 superset cases matching `gw run`, driver 29
  cases, emitter fixed point 2,851,864 bytes, seed C
  5,997,168 bytes (930,443 gzipped). Seed refreshed once in
  this release.
- **1.9.2** — per-thread exception state with worker throw
  at await, Wasm `float(str)` and std leftovers, emitter
  std:db/task/ai, generic depth parity 48. Seed refreshed.
- **1.9.1** — generic records as heap pointers, payload
  pruning and `--release` strip, seed bootstrap without a
  system cc, example parity 49/49, E216 expansion bounds.
  Seed refreshed.
- **1.9.0** — parser residuals, checker unknown-builtin
  holes, strict-effects driver surface, E233 data-race
  residuals. Seed refreshed once.

- **1.8.3** — emitter and Wasm parity. The self-hosted
  emitter now emits spawn closures, named functions, and
  async functions returning any supported type, channels
  of any supported element type (non-scalar values ride
  boxed, unwrapped at the await/recv site), and maps
  whose value type is an optional function, closing the
  three emitter rejects named in 1.8.2. The self-hosted
  Wasm backend takes async functions and functions with
  parameter defaults as values (a call through the value
  runs the body at once, as natively), answers `env_get`
  through the `env.env_get` host import, and accepts host
  builtins inside lambdas, with a user function of the
  same name still shadowing the builtin. Measured on
  the merged tree, nine suites in parallel in separate
  clones: `make test` 140 tests, `check.sh` (151 parser
  files byte-identical to `gw ast`, 5 broken files
  rejected the same, 315 checker cases, emit corpus 122
  positive cases matching `gw run` byte for byte and 33
  rejected clearly, emitter fixed point 2,528,047
  bytes), `check-wasm.sh` (14 cases match `gw wasm` byte
  for byte, 33 superset cases match `gw run`, 1
  host-throw case caught in-module, 3 rejected clearly),
  `check-tools.sh` (LSP diagnostics 191/191),
  `check-driver.sh` (26 cases), `check-gwc.sh` (unified
  fixed point 4,603,839 bytes), `check-payload.sh` (one
  embedded gwc file alone, 4,502,847 bytes, builds and
  runs with failing cc shims), `make seed-check` (seed C
  4,603,839 bytes, 731,042 gzipped), and
  `measure-parity.sh` (emitter pass=44 reject=0 wrong=0
  skip=5, checker agree=49 disagree=0). Seed refreshed
  once in this release.
- **1.8.2** — embedded payload. The single seed-built
  `gwc` file now carries the TinyCC/musl payload embedded
  in it (`seed-build.sh --payload` appends the payload
  archive after the ELF with a magic/lengths/SHA-256
  footer; gwc verifies the archive SHA-256, inflates it
  with a pure-Gwejh-Code inflate, checks CRC-32/ISIZE,
  and extracts it atomically into a SHA-256-named cache),
  so `gwc build`/`run` need no system `cc` and nothing
  beside `gwc`, always producing static musl executables.
  A corrupt embedded archive falls back to a companion
  `gwc-payload/`, then a system cc, with a note; a plain
  gwc keeps the companion/cc fallbacks, and the lane-a
  driver surface (silent build success, default output
  name, diagnostics, output guard) is unchanged.
  Measured on the merged tree, nine suites in parallel
  in separate clones: `make test` 140 tests, `check.sh`
  (151 parser files byte-identical to `gw ast`, 5 broken
  files rejected the same, 315 checker cases, emit
  corpus 119 positive cases matching `gw run` byte for
  byte and 33 rejected clearly, emitter fixed point
  2,489,936 bytes), `check-wasm.sh` (14 cases match
  `gw wasm` byte for byte, 28 superset cases match
  `gw run`, 1 host-throw case caught in-module, 3
  rejected clearly), `check-tools.sh` (LSP diagnostics
  191/191), `check-driver.sh` (26 cases), `check-gwc.sh`
  unified fixed point 4,564,243 bytes, `check-payload.sh`
  (one embedded gwc file alone, 4,494,497 bytes, runs
  and builds the fixture at 12503 with failing cc shims,
  static musl verified, fallbacks verified, re-embed
  byte-identical), `make seed-check` (seed C 4,564,243
  bytes, 725,378 gzipped, fixed point, self-build,
  fixture 12503, no Rust invoked), and parity (44
  measured examples pass, 0 rejected, 0 wrong, 5
  skipped, checker agree 49/49). Still a subset, not
  100% self-hosting: the embedded payload is an appended
  archive extracted to a cache, not a compiler linked
  into gwc; payload builds get no optimization, section
  garbage collection, or stripping; the seed/payload
  path is proven on Linux x86-64 only; the remaining
  rejects are recorded in `selfhost/PARITY.md`.
- **1.8.1** — build/run driver parity, Wasm rest-function
  values and `run_cmd`, per-instantiation generic checking.
  `gwc build`/`run` (and `test`/`eval`) refusals are now the
  `gw` `file:line:column` diagnostic on stderr with exit 1,
  missing main (E200) included; build without `-o` writes the
  source name without its extension, build success is silent
  like `gw` (a payload build still says so), build/run CLI
  misuse is E_CLI with no usage text, and the output guard
  mirrors `gw` (existing directory, the source itself, or a
  non-executable file refused with E_IO). The Wasm backend
  takes rest functions and lambdas as values and emits
  `run_cmd`/`run_cmd_input` as the `env.run_cmd` host import
  with native timeout/cap/exit semantics. The self-hosted
  checker checks generic templates per concrete instantiation
  like Rust (bare type-parameter operations, never-instantiated
  templates, nested/recursive generics, explicit type-argument
  arity, unknown type names), and the emitter emits optional
  function values instead of rejecting them. Measured on the
  merged tree: `make test` 140 tests, `check.sh` passes (151
  parser files byte-identical to `gw ast`, 5 broken files
  rejected the same, 315 checker cases, emit corpus 119
  positive cases matching `gw run` byte for byte and 33
  rejected clearly, emitter fixed point 2,489,936 bytes),
  `check-wasm.sh` (14 cases match `gw wasm` byte for byte, 28
  superset cases match `gw run`, 1 host-throw case caught
  in-module, 3 rejected clearly: async-function value,
  `env_get`, printing a `ptr`), `check-tools.sh` (LSP
  diagnostics 191/191), `check-driver.sh` (26 cases),
  `check-gwc.sh` unified fixed point 4,472,953 bytes,
  `check-payload.sh` (payload build/run with failing cc shims,
  static musl verified), `make seed-check` (seed C 4,472,953
  bytes, 713,592 gzipped, fixed point, self-build, fixture
  12503, no Rust invoked), and parity (44 measured examples
  pass, 0 rejected, 0 wrong, 5 skipped, checker agree 49/49).
  Still a subset, not 100% self-hosting: the payload is a
  companion directory, not embedded in `gwc`; a serve+client
  pair in one Wasm program needs a second thread; spawn
  closures returning non-scalar types, channels of non-scalar
  element types, and maps with optional-function values reject
  clearly in the emitter; the remaining rejects are recorded
  in `selfhost/PARITY.md`.
- **1.8.0** — driver parity, companion payload, Wasm
  future/ptr, checker/emitter parity. `gwc --version`
  and `-V` match `gw` byte for byte, plain `gwc check`
  is silent on success with the `file:line:column`
  diagnostic on stderr, `run`/`build` read stdin, and
  `build --target aarch64` mirrors `gw` (toolchain
  search, static stripped link, AArch64 ELF verified
  before publishing, no build cache). A companion
  `gwc-payload/` directory beside `gwc` (or
  `$GW_GWC_PAYLOAD`, built by
  `selfhost/payload-build.sh` from `vendor/`) lets
  build/run compile through its TinyCC against its musl
  with no system cc at use time, always a static musl
  binary; an explicit `$CC`/`$GW_MUSL_CC` wins over the
  beside-executable payload, `$GW_NO_PAYLOAD=1`
  disables it, and a non-libc extern library falls back
  to the system cc with a note. The Wasm backend gains
  `future.ready()`/`wait(ms)` and the `ptr` builtins
  over linear memory (printing a `ptr` stays refused).
  The checker/emitter close the spawn-unknown,
  Channel/Future field, optional-function, generic
  shape/subtype argument, and format-escape gaps, and
  the Rust checker no longer panics on Channel/Future
  field access. Measured on the merged tree: `make
  test` 140 tests, `check.sh` passes (151 parser files
  byte-identical to `gw ast`, 5 broken files rejected
  the same, 301 checker cases, emit corpus 117 positive
  cases matching `gw run` byte for byte and 33 rejected
  clearly, emitter fixed point 2,484,999 bytes),
  `check-wasm.sh` (14 cases match `gw wasm` byte for
  byte, 26 superset cases match `gw run`, 1 host-throw
  case caught in-module, 3 rejected clearly:
  rest-function values, printing a `ptr`, `run_cmd`),
  `check-tools.sh` (LSP diagnostics 181/181),
  `check-driver.sh` (23 cases), `check-gwc.sh` unified
  fixed point 4,425,311 bytes, `check-payload.sh`
  (payload build/run with failing cc shims, static musl
  verified), `make seed-check` (seed C 4,425,311 bytes,
  704,290 gzipped, fixed point, self-build, fixture
  12503, no Rust invoked), and parity (44 measured
  examples pass, 0 rejected, 0 wrong, 5 skipped,
  checker agree 49/49). Still a subset, not 100%
  self-hosting: the payload is a companion directory,
  not embedded in `gwc`, and payload builds get no
  optimization or stripping; a serve+client pair in one
  Wasm program needs a second thread; the remaining
  rejects are recorded in `selfhost/PARITY.md`.
- **1.7.9** — driver parity, checker parity, Wasm channel
  scheduler, Rust-free seed bootstrap. `gwc` now mirrors the
  `gw` driver surface: `eval` (last value printed), `test`,
  `fuzz`, `signatures`, `guide`/`guide --mini`, `--licenses`,
  `check --json` (the Rust JSON diagnostic) and `--lib`,
  stdin input, and the `emit-c`/`wasm` aliases; plain `check`
  keeps the `gwc` ok/error shape and gains the missing-main
  rule unless `--lib`. The self-hosted checker reaches parity
  on `append`, `ok`/`err`, slicing, `map_get`, `unwrap_or`,
  `assert_eq`, `format`, `min`/`max`, and unknown-method
  errors (280 cases agree with `gw check`; LSP diagnostics
  164/164 exact, including tuple-index error positions). The
  Wasm backend gains the channel scheduler surface
  (`channel.try_recv()`/`recv_timeout(ms)`/`len()` and
  `select_recv(...)`) on the eager single thread and a
  catchable host `read_file`/`read_bytes` throw. The first
  `gwc` binary no longer needs the Rust bootstrap: the
  checked-in C seed (`selfhost/seed/gwc-seed.c.gz`, 4,346,136
  bytes of C, 692,749 gzipped, SHA-256 verified) builds with
  cc + gzip only under failing `gw`/`cargo`/`rustc`/`rustup`
  shims, re-emits itself byte-identically, and builds
  `gwc.gw` (`make seed` / `make seed-check`); CI gains a
  no-Rust seed job and the release workflow publishes a
  Linux x86-64 `gwc-seed` archive built with no Rust.
  Measured on the merged tree: `make test` 140 tests,
  `check.sh` passes (151 parser files byte-identical to
  `gw ast`, 5 broken files rejected the same, 280 checker
  cases, emit corpus 115 positive cases matching `gw run`
  byte for byte and 30 rejected clearly, emitter fixed
  point 2,481,714 bytes), `check-wasm.sh` (14 cases match
  `gw wasm` byte for byte, 24 superset cases match
  `gw run`, 1 host-throw case caught in-module, 3 rejected
  clearly: rest-function values, `ptr_alloc`, `run_cmd`),
  `check-tools.sh` (LSP diagnostics 164/164),
  `check-driver.sh` (19 cases), `make seed-check` (seed
  sums, fixed point, self-build, fixture, no Rust invoked),
  parity (44 measured examples pass, 0 rejected, 0 wrong,
  5 skipped, checker agree 49/49), and `check-gwc.sh`
  reaches the unified fixed point at 4,346,136 bytes with
  stage1.c matching too. Still a subset, not 100%
  self-hosting: `gwc` has no embedded TinyCC/musl payload
  (the companion `gwc-payload/` beside it, or a system cc,
  serves build/run), the Wasm rejects above
  stand plus `future.ready()`/`wait(ms)` there, a
  serve+client pair in one Wasm program needs a second
  thread, `spawn` of an unknown-typed closure still types
  as unknown in the self-hosted checker, and the seed path
  is proven on Linux only.
- **1.7.8** — emitter scheduler methods, `select_recv`,
  Wasm tcp/clock/fs host. The C emitter gains the scheduler
  methods (`future.ready()` / `future.wait(timeout_ms)`,
  `channel.try_recv()` / `channel.recv_timeout(timeout_ms)`
  / `channel.len()`, `yield_now()`), so
  `examples/scheduler.gw` now emits and matches native, and
  multi-channel `select_recv(ch1, ch2, ..., timeout_ms) ->
  (int, T?)` lands native (Rust checker/emit/runtime, a
  global select cond, no polling) plus in the self-hosted
  checker and emitter. The Wasm backend gains the
  tcp/clock/fs builtins as `env.<name>` host imports with
  native signatures and failure values, `http_serve`
  in-module over the tcp host, and a real wat-run host
  (fs/clock sync, tcp through a Python socket daemon).
  Measured on the merged tree: `make test` 140 tests,
  `check.sh` passes (145 parser files byte-identical to
  `gw ast`, 236 checker cases, emit corpus 115 positive
  cases matching `gw run` byte for byte and 30 rejected
  clearly, emitter fixed point 2,481,714 bytes),
  `check-wasm.sh` (14 cases match `gw wasm` byte for byte,
  22 superset cases match `gw run`, 5 rejected clearly:
  rest/async/extern functions as values, `ptr_alloc`,
  `run_cmd`, `select_recv`, channel `try_recv`),
  `check-tools.sh` (LSP diagnostics 126/126),
  `check-driver.sh` (9 cases), `check-native.sh` (Rust-free
  bootstrap, release, cache, runtime marker, static), and
  parity (44 measured examples pass, 0 rejected, 5
  skipped, checker agree 49/49) pass, and `check-gwc.sh`
  reaches the unified fixed point at 4,158,257 bytes with
  stage1.c matching too. Still a subset, not 100%
  self-hosting: producing the first `gwc` binary still
  needs the Rust bootstrap, there is no embedded
  TinyCC/musl payload, Wasm `select_recv` and channel
  scheduler methods reject, a serve+client pair in one
  Wasm program needs a second thread, and host `read_file`
  throws uncatchably instead of as a gw exception.
- **1.7.7** — Wasm throw/bytes/host imports, emit `type_name`,
  GC word cache, non-blocking scheduler. The self-hosted Wasm
  backend gains throw/catch/finally (async throws are captured
  in the future and rethrown by `await`), `bytes` values,
  `type_name`, general externs as `env.<name>` host imports,
  and `std:http` `http_get`/`http_post` through host imports
  (14 cases match `gw wasm` byte for byte, 19 superset cases
  match `gw run`, 5 rejected clearly: `http_serve`, `now_ms`,
  `read_file`, rest/async/extern functions as values, tcp
  builtins). The C emitter gains `type_name`, leaving no
  valid-program emit reject. The native GC conservative scan
  gains a candidate word cache, and the scheduler surface is
  non-blocking: `future.ready()` / `future.wait(timeout_ms)`,
  `channel.try_recv()` / `channel.recv_timeout(timeout_ms)` /
  `channel.len()`, and `yield_now()` (see
  `examples/scheduler.gw`); the self-hosted checker types
  these methods and `yield_now` like the Rust checker, with
  the same arity, argument-type, and unknown-method messages.
  Measured on the merged tree: `make test` 139 tests,
  `check.sh` passes (145 parser files byte-identical to
  `gw ast`, 234 checker cases, emit corpus 113 positive cases
  matching `gw run` byte for byte and 30 rejected clearly,
  emitter fixed point 2,445,393 bytes), `check-wasm.sh`,
  `check-tools.sh` (LSP diagnostics 124/124),
  `check-driver.sh` (9 cases), `check-native.sh` (Rust-free
  bootstrap, release, cache, runtime marker, static), and
  parity (43 measured examples pass, 1 rejected — the
  scheduler example, whose channel methods are outside the
  emit subset — 5 skipped, checker agree 49/49) pass, and
  `check-gwc.sh` reaches the unified fixed point at
  4,111,959 bytes with stage1.c matching too. Still a subset,
  not 100% self-hosting: producing the first `gwc` binary
  still needs the Rust bootstrap, there is no embedded
  TinyCC/musl payload, and the Wasm rejects above stand.
- **1.7.6** — self-hosting batch: speed, dynamic regex,
  runtime NUL strings, `Json.obj`, FFI generics, wider Wasm.
  The emitter, lexer, and parser build output in chunk lists
  joined once instead of quadratic string concatenation, map
  lookup probes a hash slot index (insertion order kept for
  keys/values/print/eq), and `gw_join` copies with `memcpy`;
  measured on the lab VPS in one session, emitting `gwc.gw`
  fell from 155 s to 41 s and checking it from 111 s to 18 s.
  The full regex family (`regex_match`/`find`/`find_all`/
  `split`/`replace`/`valid`) now takes dynamic patterns,
  text, and flags over an embedded native NFA/Pike core
  (leftmost-first, lazy quantifiers, captures, inline flags;
  lookahead and backreferences are invalid, as native).
  Runtime-built, `const`, and `format()` NUL `str` values are
  length-prefixed end to end, `Json.obj` and `{str: Json}`
  share one aliased map (bare record printing kept), and
  concrete generic records cross FFI by value when every
  substituted field is an FFI scalar; generic FFI returns,
  non-scalar generic fields, and interface values reject
  clearly. `gwc emit-wasm` gains rest parameters with spread,
  eager async/spawn/await/channel, `sleep_ms`, a libc extern
  whitelist, `std:queue`, and pure `std:http` helpers/router
  (14 cases match `gw wasm` byte for byte, 15 superset cases
  match `gw run`, 5 rejected clearly: network http, unknown
  externs, bytes values, rest/async/extern functions as
  values, tcp builtins). Measured on the merged tree:
  `make test` 138 tests, `check.sh` passes (144 parser files
  byte-identical to `gw ast`, 229 checker cases, emit corpus
  112 positive cases matching `gw run` byte for byte and 31
  rejected clearly, emitter fixed point 2,442,724 bytes),
  `check-wasm.sh`, `check-tools.sh` (LSP diagnostics 120/120),
  and parity (43 measured examples pass, 5 skipped, checker
  agree 48/48) pass, and `check-gwc.sh` reaches the unified
  fixed point at 4,026,853 bytes with stage1.c matching too.
  Still a subset, not 100% self-hosting: producing the first
  `gwc` binary still needs the Rust bootstrap, there is no
  embedded TinyCC/musl payload, the Wasm rejects above stand,
  and `type_name` is the one valid-program emit reject left.
- **1.7.5** — self-hosting batch: the emitter now passes every
  measured example, the Wasm subset and the tools widen, and
  `gwc` gains a native cc pathway with cache. The C emitter
  gains variadic parameters and spread, record destructuring,
  `format()`, `unique`/`array_contains`/`first_opt`/`last_opt`/
  `get_or`, str-in-str, JSON values and the `json_get_*`
  family, base64/url/crc32/sha1/md5 and WIB date helpers,
  `assert`/`assert_eq`, `std:http` inlined over new `tcp_*`
  builtins, FFI object records by value, length-prefixed NUL
  `str` literals, and `copy_file`/`make_dir`/`chmod_file`/
  `home_dir`. `regex_match` takes a dynamic pattern, text, and
  flags through a runtime engine translating the native syntax
  to POSIX ERE (`\d`-style classes, non-capturing/named groups,
  lazy quantifiers, inline `(?ims)` scoping, `\b`/`\B`,
  `\A`/`\z`, codepoint dot); the rest of the regex family
  (`regex_find`/`find_all`/`split`/`replace`/`valid`) works
  over a literal pattern transformed at emit time, with lazy
  quantifiers, inline flags, and dynamic patterns there
  rejected clearly. `gwc emit-wasm` now monomorphizes generic
  records/functions/methods, dispatches inheritance/interface/
  trait methods, loads local/`pkg:`/`std:` imports, captures
  assigned variables by reference, infers lambda returns, and
  covers string indexing/slicing, array slice/spread/
  comprehensions, and concatenation (14 cases match `gw wasm`
  byte for byte, 10 superset cases match `gw run`, 5 rejected
  clearly). `gwc pkg` covers local, git, and registry sources
  twin-compared against `gw`, and `gwc lsp` diagnostics match
  the Rust server on all 120 measured cases. `gwc build` gains
  `--release` (`-O3`, section GC, strip), `--static` through
  `$GW_MUSL_CC`/a probed musl-gcc/`$CC`/`cc` (musl only when a
  musl cc is actually present, static glibc otherwise; no
  embedded TinyCC/musl payload), a SHA-256 build/run cache
  (`GW_CACHE_DIR`/`GW_NO_CACHE=1`), and a verified
  `gw-runtime` SHA-256 marker on the emitted C; an earlier
  `gwc` rebuilds `gwc` from source with no Rust in the path
  (`check-native.sh`). Measured on the merged tree:
  `check.sh` passes (145 parser files byte-identical to
  `gw ast`, 229 checker cases, emit corpus 108 positive cases
  matching `gw run` byte for byte and 30 rejected clearly,
  emitter fixed point 2,241,705 bytes), `check-wasm.sh` and
  `check-tools.sh` pass, and `check-gwc.sh` reaches the
  unified fixed point at 3,733,277 bytes. Still a subset, not
  100% self-hosting: a runtime-built NUL `str` is outside the
  emitter subset, `regex_match` returns `false` for a negated
  class with a non-ASCII member or a class range expanding
  past 512 codepoints, the Wasm subset refuses async, externs,
  rest parameters, spawn/channel, and `std:queue` imports,
  `--static` has no `--target aarch64` and FFI static linking
  depends on static archives, the emitted compiler is slow
  (about 13 minutes for one self-build stage on the lab VPS,
  so the checker scripts' default per-stage bound is now
  1800 s), and producing the first `gwc` binary still needs
  the Rust bootstrap.
- **1.7.4** — self-hosting batch: the remaining pure `std:`
  source modules inlined into the C emitter, GC/arena builtins
  and wider generics, a wide Wasm subset, and a full LSP in
  `gwc`. The emitter now inlines set, csv, hash, fuzzy, stack,
  deque, dotenv, retry, validate, semver, cache, heap, and sql
  plus their sibling modules (config, log, ui, image, audio,
  glob, graph, unionfind, bitset, roman, money, geo, units,
  ratelimit, diff, bloom, trie) from `emit/std-sources.gw`,
  with `std:sql` resolving libsqlite3 through `dlopen`, and
  gains int bitwise operators, float math builtins, `input`,
  `read_bytes`/`write_bytes`, `sha256`/`hex`/`unhex`, the
  GC/arena builtins over the emitted mark-sweep heap, generic
  tuple/fn-type/method-type/default/optional-record patterns,
  float/bool throw/catch payloads, bool/float channels, float
  `match`, spawn closures assigning captures, and maps of
  optional records. It passes 42 of 43 measured examples
  (1 rejected clearly, 5 skipped, 0 wrong; emit corpus 97
  positive cases match `gw run` byte for byte, 31 rejected
  clearly) and the checker agrees 48/48 on the examples
  (`check.sh`: 136 parser files byte-identical to `gw ast`,
  229 checker cases). `gwc emit-wasm` now covers records,
  enums, `{str: V}` maps, optionals, results, tuples, `match`,
  and closures (14 cases match `gw wasm` output byte for byte
  under one host, 2 superset cases match `gw run`, 7 cases
  rejected clearly), and `gwc lsp` answers initialize,
  diagnostics with the Rust range/code/message, formatting,
  hover, completion, definition, references, rename, document
  symbols, and semantic tokens (117 of 120 measured case
  diagnostics match the Rust server exactly). Still a subset,
  not 100% self-hosting: the one remaining measured example
  reject is the variadic parameters in `foundations.gw`;
  `regex_match` in the emitter is only a literal
  POSIX-ERE-compatible subset with literal `i`/`m` flags;
  the Wasm subset refuses generic and inherited records,
  imports, capture mutation, lambdas without a return
  annotation, and string indexing by name; 3 of the 120 LSP
  diagnostics differ because `gwc` follows `std:` imports
  when checking a document where the Rust server checks the
  single document only; `pkg` refuses git/registry sources;
  the native backend and runtime have no `.gw` counterpart;
  and producing the first `gwc` binary still needs the Rust
  bootstrap. Measured: `check.sh` (including `check-emit.sh`
  and the emitter fixed point, 1,903,755 bytes, stage-3
  probes 4/4), `check-wasm.sh`, `check-tools.sh`,
  `check-gwc.sh` (fixed point 3,026,761 bytes), and
  `measure-parity.sh` pass as recorded in
  `selfhost/PARITY.md`.
- **1.7.3** — self-hosting batch: checker parity, a wider C
  emitter, and `fmt` / local `pkg` / basic `lsp` / `emit-wasm`
  inside the unified `gwc`. The `.gw` checker now agrees with
  `gw check` on the full measured corpus (128/128 over the
  examples, both guides, the emit cases, and the cyclic import
  case on its lane; `selfhost/check.sh` now runs 229 checker
  cases and 120 parser files byte-identical to `gw ast`), with a
  complete 241-name builtin signature table. The emitter passes
  28 of 44 measured examples (16 rejected clearly, 4 skipped,
  0 wrong; emit corpus 84 positive cases match `gw run` byte for
  byte, 42 rejected clearly) and gains `pkg:` imports, maps of
  arrays, container optionals/results, optional
  enum/array/bytes/record values, effects, C-keyword function
  names, FFI libraries beyond libc/libm through `gw-link`
  markers, and a clear rejection for a NUL byte in a `str`
  literal. `gwc fmt` mirrors `gw fmt`, `gwc pkg` installs local
  folder packages transitively with the same manifest/lockfile
  and a pure-Gwejh SHA-256, `gwc lsp` answers initialize,
  diagnostics, and formatting over stdio, and `gwc emit-wasm`
  emits WAT for the `wasm.gw` subset (11 corpus cases match
  `gw wasm` output under one host, the template case matches
  `gw run` as a measured superset, 8 cases rejected clearly).
  Still a subset, not 100% self-hosting: the emitter rejects
  unsupported `std:` imports (only math/path/text/color/xml/
  queue are inlined), the GC arena builtins, and generic tuple
  types among the remaining example rejects; the Wasm subset
  rejects records, enums, maps, optionals, results, closures,
  imports, `match`, tuples, and string indexing; `pkg` refuses
  git/registry sources; the LSP has no hover, completion,
  definition, references, rename, document symbols, or semantic
  tokens, and type diagnostics carry the checker message at
  line 0; the native backend, runtime, and standard library
  have no `.gw` counterpart; and producing the first `gwc`
  binary still needs the Rust bootstrap. Measured:
  138 tests pass (`cargo test`); `check.sh`,
  `check-gwc.sh` (fixed point 2,399,205 bytes),
  `check-tools.sh`, `check-wasm.sh`, and `measure-parity.sh`
  pass as recorded in `selfhost/PARITY.md`.
- **1.7.2** — unified self-hosted compiler (`gwc`), wider parity,
  GC-safe concurrency, portable hosts. `selfhost/gwc.gw` is one
  `.gw` program that checks, emits, compiles with `cc`, and runs
  other `.gw` programs; after the first Rust bootstrap it builds
  itself with no Rust in the path and reaches a fixed point
  (`sh selfhost/check-gwc.sh`: stage2.c == stage3.c byte for byte,
  1,813,879 bytes). It is a subset compiler, not a full replacement
  for `gw`: programs outside the checker/emitter subset are
  rejected clearly, and the first bootstrap still comes from the
  Rust compiler. The `.gw` emitter gains comprehensions and
  reductions, move/borrow, `cumsum`/`range`/`clock`, and inferred
  returns (emit corpus 77 positive cases match `gw run` byte for
  byte, 45 rejected clearly; parser AST byte-identical on 105
  files; checker agrees with `gw check` on 199 parity cases,
  including the new E209 rule: a non-void function that can fall
  through without returning is rejected, with `match` arms counted
  as return paths). `_` is now a true reusable discard: it can be
  assigned and bound repeatedly and reading it is an error, with no
  E204. Wasm maps accept `{str: T}` for any supported value type
  (`examples/wasm12.gw`). New standard modules `std:dotenv` and
  `std:roman` (`examples/stdlib14.gw`). Futures and channels are
  GC-safe: queued channel values and future results are GC roots,
  `await` is idempotent and safe from several threads, and a
  finished future does not block `gc_collect` until awaited; the
  scheduler is still blocking — `await` blocks the current thread,
  there is no cooperative suspension, select, or timeout. The
  runtime no longer warns about `-Wstringop-overflow` in
  `--release` builds (sweep of five programs: 0 stringop warnings).
  macOS and Windows portability landed with a tag-driven release
  workflow (`.github/workflows/release.yml`) that builds and
  smoke-tests linux-x86_64-musl, macos-arm64, and
  windows-x86_64-msvc archives; macOS/Windows have not yet been
  verified on real CI runners, and Windows is frontend-only
  (`run`/`build` report E_BUILD). Measured: 138 tests pass
  (`cargo test`); `selfhost/check.sh` passes end to end (emitter
  fixed point 1,467,128 bytes, bootstrap stage 3: 4/4);
  `tools/smoke.py --mode native` passes. Benchmark (median of 15
  whole-process runs, lab VPS under load, `--release`): fib
  13.4 ms (Go 34.9, Python 750.7, Node 354.3, Rust 13.4 — a tie),
  append 8.9 ms (Go 36.1, Python 134.9, Node 337.7, Rust 10.1),
  concat 4.8 ms (Go 20.9, Python 54.5, Node 281.3, Rust 6.0),
  regex 53.4 ms (Go 358.2, Python 209.2, Node 334.5; Rust has no
  std regex), map 56.4 ms (Go 125.1, Python 219.0, Node 411.1,
  Rust 147.9). PHP and Blood were not installed on the lab machine
  and were skipped, not estimated. Ahead of Go/Python/Node on
  every measured workload in this run; that is the whole claim.

- **1.7.1** — the driver joins the fixed point. The `.gw` emitter
  now supports `run_cmd` / `run_cmd_input`, so all four self-hosting
  components (lexer, parser, checker, driver) emit and run as
  native binaries (bootstrap stage 3: 4/4; emit corpus 73 positive
  cases match `gw run`, 45 rejected clearly). The native runtime
  `run_cmd` no longer crashes with SIGPIPE or deadlocks on large
  input: stdin, stdout, and stderr share one poll loop and one
  deadline. Wasm maps gain `{str: bool}` and `{str: str}` values.
  New standard modules `std:deque` and `std:bitset`. The compiler
  builds with `#![deny(warnings)]` and CI runs build plus tests on
  every push.

- **1.7.0** — self-hosting fixed point and wider emitter. The
  `.gw` C emitter compiles itself: compiler A (built by the Rust
  `gw`) emits the emitter source, compiler B built from that C
  emits it again, and the two C outputs match byte for byte
  (1,394,861 bytes; `sh selfhost/bootstrap.sh` stage 2). Emitted
  programs carry a conservative mark-sweep GC runtime, so a
  compiler-sized emitted program no longer leaks every string
  concatenation. The emitter also covers nested maps
  (`{str: {str: int}}`), maps of records, arrays of maps, nested
  arrays of scalar containers, optional plain records (`Record?`),
  async/spawn returning bool or void, and FFI callbacks plus plain
  records by value to libc and libm. `selfhost/driver.gw` gains a
  `run` command (emit, `cc`, execute) over the no-shell `run_cmd`
  builtin. New standard modules `std:stack`, `std:graph`, and
  `std:unionfind` (`examples/stdlib12.gw`). The emitter and checker
  sources are split into short modules under `selfhost/emit/`
  (31 files) and `selfhost/checker/` (8 files), most under 500
  lines, so each file is cheap to read and edit. Measured:
  128 tests pass (`make test`); parser AST byte-identical on
  99 files; checker agrees with `gw check` on 186 parity cases
  and on all 44 examples; emitter passes 12 of 40 measured
  examples, rejects 28 clearly, and gets 0 wrong; the emit corpus
  is 72 positive cases matching `gw run` byte for byte and
  43 negative cases rejected clearly. `--release` builds no
  longer warn about a missing `.note.GNU-stack` or
  `-Wstringop-overflow`, and the stack is not executable.
- **1.6.9** — self-hosting phase A completed: the `.gw` C emitter
  (about 9,900 lines) now covers imports, plain and generic records,
  maps (including record/enum/object/bytes values), enums,
  interpolation, tuples, optionals, results, closures, exceptions,
  generics, async/spawn/channel, std: imports, libc FFI with ptr,
  bytes, and inheritance/interface/trait, verified by 60 positive
  emit cases matching `gw run` byte for byte and 44 negative cases
  rejected clearly. The `.gw` checker agrees with the Rust checker
  on all 40 examples; the emitter passes 8 of 36 measured examples
  and rejects the rest clearly. Bootstrap stage 2 is 2/5; the fixed
  point is not reached yet. Spot benchmark (median of 5, loaded lab
  VPS): fib 14.2 ms, append 13.4 ms, concat 3.3 ms, regex 52.1 ms,
  map 53.1 ms for the release binary.
- **1.6.9** — self-hosting phase A: the `.gw` C emitter now covers
  arrays, floats, and core builtins with native evaluation order and
  overflow errors; the `.gw` checker rejects declaration collisions,
  reserved names, and shadowing like the Rust checker (140 parity
  cases); `selfhost/driver.gw`, an emit corpus harness, a bootstrap
  script, and measured parity/feature inventories landed. Emitting
  the compiler itself still stops at imports and records.
- **1.6.7** — GC pacing and grouped marking, map load factor,
  `std:fuzzy`, `std:glob`, Wasm `{str: float}` maps. The collector
  no longer rescans a growing live heap every 32 MiB: after a
  collection the next one waits until the program allocates as
  much again as the live heap holds (`gc_set_threshold` still pins
  a fixed threshold). Marking groups registry indices by arena
  block with a counting sort instead of sorting every object
  address, scans map keys/values by stride, and reuses scratch
  buffers; one collection over 1,000,000 map keys drops from
  about 950 ms to about 130 ms, and the insert-plus-lookup
  1,000,000-key workload from about 2,090 ms to about 880 ms
  (median, lab VPS under load). Map tables now grow at 75% load
  instead of 50%. Process exit no longer frees every arena block
  and map buffer; the OS reclaims them. `return xs[0]` in a `str?`
  context compiles again. New `std:fuzzy` (Levenshtein distance,
  similarity, closest, matches) and `std:glob` (`*`, `?`,
  character classes, escapes) join the stdlib and checker table
  (`examples/stdlib11.gw`); Wasm maps accept float values
  (`examples/wasm10.gw`, byte-identical native vs Wasm);
  `selfhost/check.sh` covers 57 parser files and 83 checker cases.
  Median of 15 full processes on the lab VPS under load
  (`--release`): fib 11.4 ms (Rust 14.1, Blood 24.0), append
  8.9 ms (Rust 8.3, Blood 7.7), concat 3.5 ms (Rust 3.6,
  Blood 2.2), regex 44.3 ms (PHP PCRE 72.1), map 76.3 ms
  (Rust 118.7, PHP 68.5, Blood 48.9). Ahead of Go/Python/Node on
  every workload; Blood still wins append, concat, and map.

- **1.6.6** — codepoint substr, Wasm float/map printing, stale-cache
  fix. `substr` and `index_of` now use code-point indices, matching
  `len(str)` and slicing, so `substr(s, 0, len(s)) == s` holds for
  non-ASCII text. Wasm `print`/`str` formats floats exactly as
  natively (`2.0`, `0.3` for `0.1 + 0.2`, `inf`, `nan`) and prints
  `{str: int}` maps in insertion order, including inside arrays,
  optionals, results, and records (`examples/wasm9.gw`, 64 lines
  byte-identical native vs Wasm). The build cache key now includes
  the contents of imported `std:` modules, so a stdlib change at
  the same compiler version no longer serves a stale binary. The
  self-hosting emitter learns `str?` (`some(x)`/`none` printing,
  `??`, `is_none`), and `std:hash` plus `std:color` join the
  stdlib and checker table (`examples/stdlib10.gw`);
  `selfhost/check.sh` covers 55 parser files and 79 checker cases.
  Median of 7 full processes on the lab VPS under load
  (`--release`): fib 14.5 ms (Rust 23.5, Blood 20.7), append
  14.9 ms (Rust 12.4, Blood 9.1), concat 4.2 ms (Rust 4.1,
  Blood 4.2), regex 50.6 ms (PHP PCRE 54.6), map 52.9 ms
  (Rust 94.9, Blood 41.6). Ahead of Go/Python/Node on every
  workload; Blood still wins append and map, Rust append.

- **1.6.5** — measured runtime work, nested Wasm, three stdlib
  modules. A deterministic-sequence regex fast path (still no
  backtracking, step budget charged per byte) cuts the find-all
  workload to 56.9 ms against PHP PCRE at 71.4 ms in the same
  median-of-15 run. Call depth moves into a register budget,
  append/concat update in place, `s + str(n)` fuses into one
  allocation, and the GC registry halves to 16 bytes per entry:
  fib 21.2 ms, append 16.8 ms, concat 5.4 ms, map 65.7 ms
  (`--release`, full table below). Wasm arrays now nest and hold
  optionals/results (`[[int]]`, `[int?]`, `[int!]`, records of
  those; `examples/wasm9.gw`, byte-identical native vs Wasm).
  New `std:heap` (stable priority queue), `std:bloom` (Bloom
  filter), and `std:trie` (prefix tree) join the checker table;
  `selfhost/check.sh` covers 53 parser files and 75 checker cases.
  See `examples/stdlib9.gw`.

- **1.6.4** — faster runtime, wider Wasm and checker. String,
  map, and regex hot paths move into header inlines: word-at-a-time
  map hashing with a packed tag table, small-buffer concat, and a
  Pike VM (still no backtracking) whose closure and first-byte
  tables are built once at compile time. Median of 7 on the lab
  VPS under load: concat 5.0 ms, map 96.1 ms, regex 158.6 ms
  (`--release`), ahead of Go/Python/Node on every workload;
  recorded Rust/Blood/PHP rows from 1.5.9 still win regex and
  some others — see the benchmark table. Two old bugs fixed: a
  GC scan of live maps past the 32 MiB arena threshold, and
  negated regex classes (`[^0-9]+`) matching empty. Wasm gains
  `[Record]`, `[Enum]`, and `append` on supported arrays
  (`examples/wasm7.gw`, byte-identical native vs Wasm). The
  self-hosting checker learns closures/captures, typed
  catch/finally, FFI and GC/arena builtins, generic names, and
  inheritance/interface/trait subtype checks; `selfhost/check.sh`
  now covers 51 parser files and 70 checker cases.
  `examples/stdlib8.gw` exercises queue, set, math, text, money.

- **1.6.3** — three stdlib modules. `std:cache` is a
  least-recently-used string cache with optional TTL;
  `std:ratelimit` is a per-key token bucket; both take time
  as a millisecond parameter so tests control the clock.
  `std:diff` gives an LCS line diff with `  `/`- `/`+ `
  prefixes. The self-hosting checker table grows to 185
  entries and `examples/stdlib7.gw` joins its subset.

- **1.6.2** — Wasm `[float]` and `[bool]` arrays: literals,
  indexing, `len`, for-in with or without index, parameters,
  returns, record fields, optional/result wrapping, and
  `sum` over `[float]`. `examples/wasm6.gw` prints
  byte-identically natively and in Wasm. Fixing that exposed
  a native panic on optional/result array literals
  (`let xs: [int]? = [1, 2]`); the emitter now unwraps the
  wrapper type when it needs the element type.

- **1.6.1** — the self-hosting checker learns async and
  captures. `async fn` results type as `Future<T>`, `await`
  unwraps them, `spawn` requires a `fn() -> T` closure and
  returns `Future<T>`, `channel[T]()` types as `Channel<T>`
  with checked `send`/`recv`/`close`, and try/catch/throw
  statements are checked. Top-level `let` variables are
  pre-bound with their types, so lifted lambda bodies that
  capture them (a counter, a router, a channel) check instead
  of failing on the captured name. `examples/async.gw` and
  `examples/stdlib2.gw` through `stdlib6.gw` join the checker
  subset in `selfhost/check.sh`. `--release` now compiles with
  `-O3`.

- **1.6.0** — parallel batch. The Wasm target gains `[str]`
  arrays (literal, index, `len`, for-in, parameter and return;
  `examples/wasm5.gw` prints byte-identically natively and in
  Wasm). Two stdlib modules: `std:semver` (parse, validate,
  format, compare) and `std:units` (byte and duration
  format/parse), checked in the self-hosting checker like the
  other `std:` modules. That checker also rejects assignment
  to a `const`, matching the compiler. See
  `examples/stdlib6.gw`.

- **1.5.9** — measured optimization. User functions carry an
  inline hint for the release compiler, integer add/subtract use
  the overflow flag, multiply/divide/modulo inline their
  R001/R002 checks instead of calling the runtime, and maps
  cache key hashes so growth reindexing stops rehashing. The
  benchmark harness now also measures PHP and Blood.
  Median of 15 whole-process runs on the lab machine (Go,
  Python 3.12, Node, Rust 1.97, PHP 8.3, Blood 0.0.26;
  checksums verified identical; lower is better, ms):

| workload | gw | gw --release | Go | Python | Node | Rust | PHP | Blood |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| fib(32) | 122 | 21 | 28 | 944 | 351 | 17 | 311 | 31 |
| append 500k | 34 | 17 | 77 | 158 | 497 | 16 | 74 | 12 |
| concat 1 MB | 31 | 5 | 13 | 62 | 331 | 4 | 30 | 4 |
| regex find-all | 93 | 57 | 372 | 268 | 476 | — | 71 | — |
| map 100k | 167 | 66 | 142 | 263 | 511 | 154 | 83 | 65 |

  Honest reading: `--release` beats Go, Python, Node, and PHP
  on every workload here, regex included. Rust still wins fib,
  append, and concat; Blood still wins append, concat, and map
  by a hair. Reproduce
  with `python3 benchmark/perf.py --runs 15`.

- **1.5.8** — three stdlib modules. `std:validate` checks
  email, URL, IPv4, slug, hex color, and username shapes and
  normalizes Indonesian mobile numbers to `+62...`;
  `std:money` formats and parses rupiah (`Rp1.234.567`), formats
  minor-unit amounts, splits a total fairly so parts add back
  up, and rounds percents; `std:geo` gives great-circle
  distance, bearing, and midpoint on a spherical Earth. The
  self-hosting checker table grows to 147 entries, so the new
  arguments are checked there too. See `examples/stdlib5.gw`.

- **1.5.7** — std arguments in the self-hosting checker.
  `selfhost/checker.gw` now carries the full signature table for
  every `std:` module (127 entries: functions, record fields,
  and methods), so a wrong std argument, a wrong argument
  count, or a wrong record-method argument is rejected with the
  same core message as `gw check`. The generic `retry` keeps its
  concrete parameters checked and its work/result unknown.
  `selfhost/check.sh` covers 27 checker cases.

- **1.5.6** — results in WebAssembly. `gw wasm` now covers
  `T!` and `(T, E)!` values: `ok(x)` / `err(x)` in return,
  argument, assignment, record-field, and ternary positions,
  `if ok` binding, `try` error forwarding, `is_none`,
  `unwrap_or`, structural equality, and `ok(x)` / `err(x)`
  printing. `examples/wasm4.gw` prints byte-identically natively
  and in Wasm (assembled with wat2wasm, run in Node).

- **1.5.5** — enum conversion fixes. `int(enum)` now returns the
  variant index (it returned 0 for the first variant and 1 for
  every other), and an optional enum prints its name:
  `some(Status.Failed)`, not `some(2)`. Native and Wasm agree;
  `examples/wasm3.gw` output is byte-identical in both.

- **1.5.4** — Wasm enums and optionals, checker imports, retry,
  and honest status pages. `gw wasm` now covers enums (`match`,
  `Status.Done` printing), optionals `T?` with `??`, `?.`, and
  `if let` over the supported types; `examples/wasm3.gw` prints
  identically natively and in Wasm. The self-hosting checker
  follows `pkg:` imports through `.gw-packages` and accepts known
  `std:` modules instead of refusing both. New `std:retry`:
  `retry(attempts, base_ms, cap_ms, work)` with capped exponential
  `backoff_delay`. Programs the compiler proves single-threaded
  (no async, spawn, or extern) inline the call-depth counter
  instead of paying two runtime calls per user call; recursive
  fib(32) `--release` now measures 28 ms against Go 27 ms and
  Rust 18 ms on the lab machine (median of 9, shared host), where
  1.5.3 lost to Go by about 4x. The website
  status section no longer lists limitations that were removed
  in 1.3.3-1.4.0 (inheritance, closure capture, generics,
  interfaces, traits, async/await, threads, exceptions, tracing
  GC, native HTTPS, full FFI); it states the limits that remain.

- **1.5.3** — measured runtime optimizations, no language changes.
  Checked `+` / `-` / unary `-` now expand inline in generated C
  instead of calling the runtime per operator (overflow still traps
  `R001` with the same location). The main thread keeps its call
  depth and exception state in a plain global instead of paying
  `pthread_getspecific` on every user call; worker threads keep the
  pthread-key path. `str(int)` converts digits directly instead of
  going through `snprintf`. `regex_find_all` allocates one arena
  block for all inner match arrays instead of one per match, and
  the last compiled pattern is cached (refcounted, invalid patterns
  never cached), so repeated `regex_*` calls with one pattern skip
  recompiling the NFA. Single-threaded programs also skip the arena
  mutex. New `benchmark/perf.py` times five workloads against Go,
  Python, Node, and Rust with identical checksums; on the lab
  machine (median of 9 process runs) `--release` builds beat Go on
  append, concat, and regex, roughly tie Go on map insert/lookup,
  and still lose recursive fib to Go and Rust by about 4x and 6x.
  Full table and method: [benchmark/README.md](benchmark/README.md).

- **1.5.2** — stdlib routing, safe SQL, terminal UI, and three new
  modules. `std:http` gains `http_router_new()` with
  `add(method, pattern, handler)` / `dispatch(...)` / `serve(port,
  max_requests)`: patterns capture `:name` segments and a trailing
  `*`, handlers receive `(params, query, body, headers)` and return
  an `HttpReply` (`http_reply` / `http_json_reply`), and unknown
  paths answer 404, wrong methods 405. `http_query_parse`,
  `http_path_only`, `http_header` (case-insensitive), and
  `http_route_match` parse request parts with hard caps: 8 KiB
  target, 64 KiB headers (431), 1 MiB body (413), 5 s socket
  timeouts. `std:sql` gains bound parameters —
  `exec_params` / `query_params` with `?` placeholders, so values
  never become SQL text — plus `begin` / `commit` / `rollback`,
  `tx(handler)` (rolls back when the handler returns false), and
  `last_insert_id()`. `std:ui` gains `ui_table`, `ui_select_render`,
  `ui_choose`, `ui_confirm`, and `ui_spinner`, and `ui_progress`
  now clamps out-of-range input instead of printing a broken bar;
  this is terminal UI only, there is still no GUI toolkit. New
  modules: `std:uuid` (v4 from cryptographic randomness),
  `std:base32` (RFC 4648, strict decode), and `std:jsonpath`
  (`$.a[0].b` subset, no wildcards or filters). Regex and hashes
  were already core builtins, so no module duplicates them.
  Examples: `examples/stdlib3.gw`, `examples/sqlite.gw`.

- **1.5.1** — self-hosting checker imports: `selfhost/checker.gw`
  now follows relative `.gw` imports transitively instead of
  rejecting them. Paths resolve against the importing file,
  function/const/record/enum/extern declarations from every file
  are merged before checking, a file reached twice loads once, and
  a missing file reports `cannot import '...'` like the compiler.
  Import cycles are rejected with the cycle spelled out
  (`import cycle detected: a.gw -> b.gw -> a.gw`); the Rust
  compiler loads each file once and accepts cycles, so the checker
  subset is stricter there. `std:` and `pkg:` imports are rejected
  as unsupported, and an imported file with top-level statements or
  `main` is rejected with the compiler's own message.
  `sh selfhost/check.sh` covers a multi-file program that agrees with
  `gw check`, a cycle, a missing import, a type error inside an
  imported file rejected by both, and the `std:`/`pkg:` rejections.

- **1.5.0** — WebAssembly float, records, and maps: `gw wasm` now
  does real f64 arithmetic, comparison, unary minus, `%`, and
  `print` through an `env.print_f64` host import, plus
  `float(int)` / `int(float)` conversion and `abs` / `min` / `max`
  / `sqrt` / `floor` / `ceil` / `trunc`. Records work as pointers
  into linear memory (one 8-byte slot per field): literals with
  defaults, field reads and writes, record parameters and returns,
  and methods. `{str: int}` maps support literals, indexing,
  `len`, entry assignment and growth (visible through aliases),
  `map_has` / `map_get` / `map_del` / `map_clear` / `map_values` /
  `map_merge`, `key in m`, and `for k in m` over a key snapshot.
  Verified by assembling `examples/wasm.gw` and
  `examples/wasm2.gw` with wat2wasm and running both modules in a
  Node host; bool still prints as 1/0 there. Structural equality
  on records/maps, other map value types, and `str(float)`
  formatting remain outside the subset and error by name.

- **1.4.9** — ownership checker: a plain assignment revives a moved
  variable (a compound assignment still errors, since it reads the
  old value), `if` / `if let` / `match` / `try` / ternary branches
  merge by fall-through path, and a move of an outer variable inside
  a loop is rejected unless the body reassigns it before the next
  iteration, a `continue`, or a `break`. New `borrow xs`: a
  non-moving read that conflicts with a move or assignment of `xs`
  in the same statement (`E232`). See `examples/ownership.gw`.

- **1.4.8** — GC crash fix: the collector guessed the stack top as
  `&argc + 4096` and scanned past the mapped stack, segfaulting
  roughly half of `examples/gc.gw` runs depending on ASLR. The stack
  top now comes from `pthread_getattr_np`. Verified 30/30 clean runs
  of the GC example (was about 11/20).

- **1.4.7** — self-hosting stage 4: `selfhost/emit.gw` is a C
  emitter written in Gwejh Code (int/bool/str functions, let,
  assign, if/while/for-range, return, print). `sh selfhost/check.sh`
  compiles its output with `cc` and diffs the result against
  `gw run`. Lexer, parser, checker, and emitter subsets now exist
  in the language itself; the Rust compiler remains the bootstrap
  and the authority outside those subsets.

- **1.4.6** — WebAssembly int arrays: `[int]` literals, indexing,
  `len`, `sum`, and `for x in xs` in `gw wasm`, length-prefixed in
  linear memory like strings. Verified in Wasmtime alongside the
  string and numeric examples. Other array element types, records,
  and maps remain outside the Wasm subset.

- **1.4.5** — WebAssembly strings: `gw wasm` now handles `str`
  literals, variables, parameters and returns, `+` concatenation,
  `len`, `==`/`!=`, and `print` of strings through a `print_str`
  host import, with strings in linear memory (length-prefixed,
  bump-allocated). Verified by running the emitted WAT in Wasmtime:
  fib, total, greeting, length, and equality all print correctly.
  Bool prints as 1/0 in Wasm. Arrays, records, and maps are still
  outside the Wasm subset and error by name. See `examples/wasm.gw`.

- **1.4.4** — HTTP server and more modules: `std:http` gains
  `http_post`, `http_body`, `http_status`, and `http_serve` (handler
  function, run it in `spawn`); new `std:math` (mean/median/variance/
  prime/factorial), `std:path`, `std:text` (slug/title/truncate), and
  `std:time`. Fixed `http_get` URL parsing and the `std:ai`/`std:ws`
  modules, which did not type-check. fib(30), median of 3 on the lab
  VPS: Gwejh Code 0.12 s / 47 KB binary, Python 3.12 0.38 s,
  Node 18 0.39 s, Go 1.22 0.01 s / 1.9 MB binary — Go is faster,
  Gwejh Code is smaller. See `examples/stdlib2.gw`.

- **1.4.3** — stdlib expansion: `std:csv`, `std:config`, `std:log`,
  `std:xml`, `std:ws` (WebSocket client), `std:sql` (SQLite),
  `std:ui` (terminal), `std:ai` (OpenAI-compatible chat),
  `std:image` (PPM), `std:audio` (WAV synthesis), plus `chr`/`ord`.
  GUI is terminal-only, image is PPM-only, audio writes WAV files;
  those limits are stated in STDLIB.md with a fib benchmark.
  See `examples/stdlib.gw`.

- **1.4.3** — WebAssembly target: `gw wasm FILE` emits WAT for the
  numeric subset (int/float/bool functions, locals, if/while/
  for-range, recursion, numeric print through a host import).
  Outside the subset it errors naming the construct. The example
  assembles to a 176-byte module. See `examples/wasm.gw`.

- **1.4.3** — effects and ownership, agent-first: `fn load() needs
  fs, clock` declares capabilities (`fs net clock env process
  random io`, or `pure`); the checker rejects undeclared effects
  transitively, and `provide fs { ... }` satisfies them at a call
  site. `move xs` transfers ownership; later use is a compile
  error. `gw signatures FILE` prints machine-readable JSON
  signatures including effects, and `SKILL.md` is the agent
  contract. See `examples/effects.gw`.

- **1.4.0** — full FFI: `ptr` / `ptr[T]` pointers with
  `ptr_alloc`/`ptr_read_int`/`ptr_write_byte` and friends, record
  structs passed and returned by value, variadic externs
  (`extern fn printf(fmt: str, ...args: ptr) -> int`), and `fn`
  callbacks (the example sorts with libc `qsort`). See
  `examples/ffi.gw`.

- **1.3.9** — native `std:https`: `https_get` and `https_post` run
  through an OpenSSL client linked into the program, with
  certificate and hostname verification always on and no insecure
  option. Chunked responses are decoded; non-2xx is `err`. The
  `curl` subprocess is gone. See `examples/https.gw`.

- **1.3.8** — hybrid GC: `gc_collect()` traces reachable objects
  conservatively (stack, registers, maps) and frees arena blocks
  that hold only garbage; collection also runs automatically past
  32 MiB of allocation (`gc_set_threshold` adjusts, 0 disables).
  `gc_stats()` reports objects/live/garbage/blocks. In the example,
  10.5 MB of garbage chains drop to 0.68 MB after one collection
  while a kept chain stays intact. See `examples/gc.gw`.

- **1.3.7** — async/await and threads: `async fn` runs on a worker
  thread and calling it returns `Future[T]`; `await` waits for the
  value and rethrows exceptions raised in the thread. `spawn(closure)`
  runs any `fn() -> T`, and `channel[T]()` passes values between
  threads with `send` / `recv` / `close`. See `examples/async.gw`.

- **1.3.6** — exceptions: `throw value`, `try { } catch (e) { }`
  binds the message as `str`, `catch (e: int)` catches only that
  type and rethrows the rest, `finally` runs on every path
  (normal, catch, break, return). Uncaught exceptions print the
  value and exit nonzero. See `examples/exceptions.gw`.

- **1.3.5** — inheritance, interfaces, traits:
  `record Dog extends Animal` inherits fields and methods and may
  override them; dispatch is dynamic through a vtable, so an
  `Animal` or `Speaker` value calls the concrete override.
  `interface Speaker { fn speak() -> str }` is a structural contract,
  `trait` adds default methods, and `implements` validates the
  contract at the declaration. See `examples/inheritance.gw`.

- **1.3.4** — generics: `fn identity[T](x: T) -> T` and
  `record Box[T] { value: T }`, monomorphized per concrete
  instantiation. Type arguments are inferred from arguments or
  written explicitly (`identity[int](7)`, `Box[int]{value: 5}`).
  Generic functions need an explicit return type and must be called
  directly, not passed as values. See `examples/generics.gw`.

- **1.3.3** — closure capture: lambdas capture enclosing locals by
  reference, so counters keep state between calls and each loop
  iteration captures its own cell. A lambda cannot capture itself by
  the variable it is assigned to; use a named function for recursion.

- **1.3.2** — self-hosting parser and checker subset, `gw ast`, digit
  separators in numeric literals (`12_500`, `0xFF_FF`).
- **1.3.1** — self-hosting lexer written in Gwejh Code; faster inline
  `append` and string concat.
- **1.3.0** — public package registry, one-command aarch64 build,
  VS Code extension with a bundled LSP client.

## Contributing

Run `make test` and `sh selfhost/check.sh` before sending a change; both
must pass. Keep the language small: a feature earns its place by making
real programs shorter or clearer, not by matching other languages.

## License

Apache License 2.0. See [LICENSE](LICENSE). Programs you write in
Gwejh Code may be distributed under any license you choose.
