<p><img src="docs/logo.svg" alt="Gwejh Code" width="420"></p>

# Gwejh Code

**A statically typed language for command-line programs. On Linux x86-64, one build produces one static executable.**

[![Version](https://img.shields.io/badge/version-2.1.1-blue)](https://github.com/gwejhLabs/gwejh-code)
[![License](https://img.shields.io/badge/license-Apache--2.0-green)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-lightgrey)](#installation)

English · [Bahasa Indonesia](README.id.md)

Gwejh Code is a small language for command-line programs. Source files end
in `.gw` and the compiler is called `gw`. On Linux x86-64 a build produces
a single static executable you can copy to another Linux x86-64 machine and
run as-is; macOS arm64 and Windows x86-64 build and run programs through a
system C compiler (see the platform table under Installation). The syntax stays deliberately narrow: one clear way to do each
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
| Linux arm64 | static musl | yes | yes, via the system `cc` | normal dynamic executable |
| macOS arm64 | dynamic | yes | yes, via the system `cc` (Xcode Command Line Tools, `xcode-select --install`) | normal dynamic executable |
| Windows x86-64 | dynamic | yes | yes, via MinGW-w64 `gcc` or `clang` (`CC` overrides; MSVC `cl` unsupported) | normal `.exe` |

HTTPS and `std:sql` programs link neither OpenSSL nor SQLite:
`libssl`/`libsqlite3` are dlopened at the first call, so the
program builds and starts without them and only that call returns
a clear `err` naming the missing library. Install OpenSSL
(`brew install openssl@3` on macOS) / SQLite, or point
`GW_LIBSSL` / `GW_LIBSQLITE3` at a bundled copy. The Linux
arm64, macOS, and Windows builds are new: CI builds and smoke-tests
them on every change and uploads each binary as a CI artifact only
after its smoke passes, but Linux x86-64 remains the reference
platform, and the arm64/macOS legs are runner-pending until their
first green run -- a release archive for them is published only
when its runner job passed, so its presence is the evidence.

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
`selfhost/seed/README.md`); each seed job uploads its plain
`gwc` as a CI artifact only after its proof passes. `gwc` is not a
drop-in `gw` (subset checker/emitter; `emit`/`emit-wasm`
command names), and the release page publishes it as the
`linux-x86_64-gwc-seed`, `linux-arm64-gwc-seed`, and
`macos-arm64-gwc-seed` archives next to the `gw` archives --
each gated on its own runner job passing, and the arm64/macOS
ones carrying the plain `gwc` whose `build`/`run` use a system
`cc`. The Linux x86-64 single `gwc` file carries the TinyCC/musl payload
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
make test       # 162 tests
make build      # target/release/gw
```

For the static, portable `./gw` binary, add the musl target first:

```sh
rustup target add x86_64-unknown-linux-musl
make portable   # builds and installs ./gw
./gw --version  # Gwejh Code 2.1.1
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
execute the code you give them — they are not a sandbox unless you
ask for one: `gw run --allow=fs,net,env,process file.gw` (or
`gwc run` with the same flags, or `--allow=none`) grants only
the listed runtime capabilities and refuses the rest
fail-closed (`R012`) before the operation starts.
`--allow-fs=DIR` (repeatable) grants fs only under those
roots — the canonical path, symlinks resolved, must lie
inside one — and `--allow-net=HOST:PORT` (repeatable; exact
host, `*.suffix`, or `*`, port or `*`) grants net only to
those endpoints, checked before DNS; listening needs a
local/wildcard entry, and socket operations need an fd the
program created through an allowed tcp operation, never a
guessed inherited fd. It is a capability gate on the
language builtins, not OS isolation: a granted `process`
capability (subprocesses, FFI externs, raw `ptr_*` memory)
is full trust, the path check and the open are not atomic
against a symlink swap by another process, and a granted
hostname is not rechecked after DNS. `--sandbox-os` adds
the one OS layer on Linux: Landlock confines file access
to the granted roots (plus read-only runtime system
exceptions) and TCP bind/connect to the granted ports at
kernel level, inherited by subprocesses, and refuses to
run where Landlock cannot enforce it; UDP/DNS itself and
resource use stay ungoverned.

## Features

- **Types:** `int` (signed 64-bit, checked overflow), `float` (f64),
  `bool`, `str` (UTF-8), `bytes`, homogeneous arrays `[T]`, string-keyed
  maps `{str: T}`, records with methods and field defaults, enums with
  `match` (equality cases over any comparable subject, plus binding
  cases `case some(v)` / `case ok(v)` / `case err(e)`; a match must
  be exhaustive — every enum variant, `true`/`false`,
  `some(...)`/`none`, or `ok(...)`/`err(...)`, or an `else` arm with
  a body, which other subjects always need), tuples,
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
  `selfhost/emit-cases/27-ffi-*.gw`. `gw bindgen [--lib NAME]
  [-I DIR] [-D NAME[=VALUE]] [-U NAME] [--include-system]
  [--no-includes] FILE.h` generates the `extern` wrapper
  from a C header subset targeting the LP64 ABI: a bounded
  preprocessor follows `#include` (quoted: including file
  directory then `-I`; angle: `-I`, plus system directories
  with `--include-system`, whose externs do not take
  `--lib`), evaluates conditionals, and expands object- and
  function-like macros (variadic, `#` stringify, `##`
  paste) with LP64 Linux predefined macros that `-D`/`-U`
  adjust. Prototypes (varargs and callbacks included),
  typedefs, enums and `#define` constants become
  declarations; structs whose fields all occupy exact
  8-byte slots become records usable by value, and other
  sized structs/unions (narrow fields, bitfields, packed or
  `#pragma pack` layout, anonymous members) get LP64 layout
  comments, size/align/offset consts, and `ptr` accessors.
  Anything outside the subset -- variables,
  `static`/`inline` definitions, C `float`/`long double`/
  complex by value, inexact structs or unions by value,
  function-pointer returns -- is a `// skipped:` comment
  naming the reason, and returns wider than C `int` carry a
  `// note:`. Leaf glibc headers expose fewer declarations
  because conditionals evaluate for real; add
  `--include-system` and feature macros such as
  `-D_GNU_SOURCE` when needed. The output is ordinary `.gw`
  that `gw check --lib` proves, and `gwc bindgen` produces
  byte-identical output (`selfhost/sweep-headers.sh` sweeps
  the host system headers both ways).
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
| `gw bindgen [--lib NAME] [-I DIR] [-D NAME[=VALUE]] [-U NAME] [--include-system] [--no-includes] FILE.h [-o OUT]` | C header to `extern` `.gw` wrapper |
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

Version 2.1.1 is an early release aimed at small CLI programs, with
Linux x86-64 as the reference platform and macOS/Windows support as
described under Installation. The limits below are current and
deliberate; each one is
stated plainly so you can decide whether the language fits your program.

- Inheritance is single, with method override; interfaces and
  traits cover shared behavior. Records with methods and
  composition cover the common cases.
- Failures are usually values (`T!` results, `ok` / `err` / `try`);
  exceptions exist for crossing many call layers.
- Concurrency is an M:N cooperative scheduler (stage 2):
  `spawn`/`async` queue coroutine tasks on a pool of worker
  threads (online CPUs clamped to 2..8, or `GW_WORKERS=1..64`),
  not one thread per future. Inside a task, `await`, channel
  `recv`/`recv_timeout`/`select_recv`, `future.wait`,
  `sleep_ms`, and `yield_now` suspend the task and free its
  worker, so waiting on many futures/channels needs no manual
  `select_recv` polling and nested spawn/await progresses even
  with `GW_WORKERS=1`. The main thread is not a task: its
  `await`/`recv` block while the pool runs producers. The
  non-blocking surface is `future.ready()` /
  `future.wait(timeout_ms)`, `channel.try_recv()` /
  `channel.recv_timeout(timeout_ms)` / `channel.len()`,
  `yield_now()`, and
  `select_recv(ch1, ch2, ..., timeout_ms) -> (int, T?)`, which
  waits on several same-element channels in one call and returns
  the index a value came from (`-1`/`none` on timeout, throw when
  every channel is closed and drained; see
  `examples/scheduler.gw`). Safe-point preemption yields a task
  whose time slice (`GW_TASK_SLICE_MS`, default 5, `0` disables)
  expired while another task is queued, checked at loop
  back-edges and function entry; it is cooperative, not
  async-signal preemption, so a long native/`extern` call still
  holds its worker until it returns. Blocking builtins inside a
  task (`tcp_accept`/`tcp_recv`/`tcp_send`/`tcp_connect`/
  `tcp_poll`/`tcp_recv_timeout`/`tcp_connect_timeout`/
  `tcp_reactor_wait`, `fd_poll`, file read/write/copy/list,
  `input`, `read_key`, `run_cmd`, `https_request`) run on a
  helper thread while the task suspends, so they do not hold a
  worker. If the main thread blocks in an indefinite
  `await`/`recv`/`select_recv` and no runnable or running task,
  timer, or blocking call can wake anything, the program fails
  `R013` deadlock instead of hanging (disabled once an
  `extern`/foreign thread exists, since C code could still
  send). Per-task call depth is limited to 8192. Windows aarch64 and
  other arches without a context switch keep thread-per-future
  with blocking `await`/`recv` and none of the stage-2
  scheduler behavior.
  Awaiting a future more than once, or from several tasks at once,
  is safe: every awaiter reads the cached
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
- `std:http` is plain HTTP. `std:https` is a native OpenSSL client
  that dlopens `libssl` at the first call (`GW_LIBSSL` names a
  bundled copy); nothing is linked, and a missing library is a
  clear `err`, as with `std:sql` and `libsqlite3`
  (`GW_LIBSQLITE3`).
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

- **2.1.1** — DWARF stage 2 and bindgen stage 2:
  `gwc -g` now stamps std modules under their import
  name in #line/DWARF, resets generated code after a
  function to a gw-generated marker instead of an
  inflated .gw line, and keeps source local and
  parameter names in debug C (with generated names
  kept where a source name would shadow C, libc, or
  generated identifiers), proven with gdb and
  addr2line across imports and into std:math; plain
  emit stays byte-identical, and the TinyCC payload
  route emits stabs, not DWARF. `gw bindgen` and
  `gwc bindgen` gain a bounded preprocessor
  (includes, conditionals, object/function/variadic
  macros with stringify/paste, -I/-D/-U/
  --include-system/--no-includes) and LP64
  struct/union layout with bitfields, packed/aligned,
  pragma pack, and anonymous/nested members, emitting
  layout consts and ptr accessors for sized records;
  the Rust and self-hosted mirrors produce
  byte-identical output, checked by a host-header
  sweep. Seed refreshed once in this release.

- **2.1.0** — performance margin and Windows stage 3:
  the GC auto-collection floor drops from 32 MiB to
  4 MiB of garbage, map keys and values are packed
  (map RSS 18.1 to 8.9 MiB across both steps, below
  the Rust comparison at 9.9 MiB, with map time about
  25% better), strings grow x8 and arrays x16, and
  append 500k and interleaved concat now beat the
  Rust comparison in lane-measured medians, with no
  fib/startup/regex regression reported. Windows
  x86-64 gains the Win64 coroutine context switch
  (callee-saved registers, xmm6-xmm15, TEB stack
  bounds), a backend cc route through MinGW-w64 gcc
  or clang (MSVC cl unsupported) producing a normal
  .exe, and an sqlite3.dll shim load; this is proven
  against stub Win32 headers and a native harness
  only -- still no MinGW, Wine, or real .exe proof,
  Windows aarch64 keeps thread-per-future, and the
  self-hosted emitter/seed remain the largest
  Windows gap. Seed refreshed once in this release.

- **2.0.9** — Win32 runtime stage 2, match
  exhaustiveness, and a full benchmark re-measure:
  the whole runtime/gw.c now sits on
  runtime/gw_platform.h with no POSIX spelling
  outside comments (mutex/cond/once/TLS, epoll/poll
  reactor, termios, dirent, guard-page task stacks,
  GC stack scan, RtlGenRandom, job-object process
  trees, https on Windows, Windows x64 setjmp);
  tools/check-platform.sh proves it natively and
  against stub Win32 headers, but there is still no
  MinGW or real .exe proof, the coroutine switch
  stays POSIX-only so Windows keeps
  thread-per-future, and programs do not build on
  Windows yet. `match` must now be exhaustive in
  both checkers (E211): enum, bool, optional, and
  result subjects cover every variant or end in an
  else with a body, other subjects always need the
  else, and an exhaustive match whose arms all
  return returns on every path. The benchmark was
  re-measured in full with compile time
  (benchmark/README.md): gw --release fastest on
  fib/append/regex/map/startup, Rust faster on
  concatenation, gwc --release no longer DNFs but
  compiles in 3.6-4.5 s per small program against
  13-22 ms for the default gw build. CI no longer
  cancels main runs, the Windows leg is pinned to
  windows-2025, the seed cross-platform probe links
  again, and the release workflow gained a dry-run
  with seven archives and provenance attestation.

- **2.0.8** — capability sandbox in both compilers, the
  M:N scheduler, the Win32 runtime layer, and C-header
  bindgen: `gw run --allow=fs,net,env,process file.gw`
  and `gwc run` with the same flag (or `--allow=none`;
  repeatable, comma lists accumulate) grant only the
  listed runtime capabilities to the program they run
  -- file builtins under fs, tcp/https_request under
  net, the environment builtins under env, and run_cmd,
  extern (FFI) calls, and raw ptr memory under process
  -- and refuse the rest fail-closed with R012 before
  the operation starts; unknown values and `--allow` on
  build or any other command are E_CLI, without
  `--allow` programs stay unrestricted, and the
  compiler itself is never sandboxed. It is a builtin
  capability gate, not OS isolation. spawn/async now
  queue coroutine tasks on a worker pool (online CPUs
  clamped to 2..8, or GW_WORKERS=1..64) instead of one
  thread per future: inside a task, await, channel
  recv/recv_timeout/select_recv, future.wait, sleep_ms,
  and yield_now suspend and free the worker, nested
  spawn/await progresses even with GW_WORKERS=1, and
  per-task call depth is limited to 8192; no
  preemption, the main thread still blocks, and
  Windows aarch64/other arches without a context switch keep
  thread-per-future (examples/scheduler.gw).
  runtime/gw_platform.h spells the runtime's POSIX
  surface in Winsock2/Win32 behind _WIN32 --
  LoadLibrary dlopen, sockets, SRWLOCK/
  CONDITION_VARIABLE threads, CreateProcess
  subprocesses with exact command-line quoting, no
  winpthreads -- and gw.c moves its https loader,
  future threads, socket sites, and run_cmd spawn onto
  it; tools/check-platform.sh proves it natively and
  against stub Win32 headers (no MinGW here). Programs
  still do not build on Windows: poll/epoll, fcntl,
  sigaction, termios, dirent, pthread internals, and
  the GC stack scan remain for later stages.
  `gw bindgen [--lib NAME] FILE.h` (and gwc, byte for
  byte) parses a C header subset -- prototypes with
  varargs and callbacks, typedefs, enums, #define
  constants, exact-layout records -- into extern
  declarations; anything outside the subset is a
  skipped comment naming the reason, wider/unsigned
  returns carry a note, and #include is not followed.
  Checker parity is 536 cases, parser
  175 files, emit corpus 175 positive
  and 44 negative plus 9
  runtime-fail and 48 runtime-error cases, Wasm
  18 positive and 65 superset. Seed
  refreshed once in this release.

- **2.0.7** — DWARF debug builds, a 34% smaller seed,
  Wasm regex_match, and runtime-error locations: `gwc
  build -g` (and `emit-c -g`) emits `#line` directives
  naming the .gw file and line of every function and
  statement, imports included, and links `-g -O0`
  unstripped on every route (plain cc, payload cc,
  payload TinyCC, aarch64), so DWARF and addr2line/gdb
  name Gwejh Code source instead of generated C; `-g`
  with `--release` is refused, and a plain build carries
  no `#line` and stays byte-identical. The concat
  companion now inlines only at builder-loop sites --
  straight-line builders keep one amortized call per
  site -- so the checked-in seed C drops 34%
  (13,205,462 to 8,698,501 bytes, the other lanes'
  additions included) while the loop win
  survives (lane-measured concat median 25.32 ms
  against Rust push_str 25.83 ms at 2M). The Wasm
  backend inlines `regex_match` as a prelude Thompson
  NFA mirroring the native parser rule for rule, so
  `std:money`, `std:semver`, `std:units`, and
  `std:validate` run there; the rest of the regex
  family stays refused by name. A runtime error in a
  gwc-built program now prints the native
  `file:line:column R-code` prefix byte for byte --
  arithmetic, bounds, map keys, parse, limits,
  recursion -- with 48 runtime-error cases byte-compared
  in stdout, stderr, and exit code. Checker parity is
  536 cases, parser 173 files, emit corpus 174 positive
  and 44 negative plus 9 runtime-fail and 48
  runtime-error cases, Wasm 18 positive and 65
  superset. Seed refreshed once in this release.

