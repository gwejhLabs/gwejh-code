## Version 1.7.8 — emitter scheduler methods, select_recv, Wasm tcp/clock/fs host

The C emitter gains the scheduler methods
(`future.ready()` / `future.wait(timeout_ms)`,
`channel.try_recv()` / `channel.recv_timeout(timeout_ms)`
/ `channel.len()`, `yield_now()`), so
`examples/scheduler.gw` emits and matches native.
`select_recv(ch1, ch2, ..., timeout_ms) -> (int, T?)`
waits on several same-element channels in one call and
returns the index a value came from (`-1`/`none` on
timeout, throw when every channel is closed and drained),
native and in the self-hosted checker and emitter. The
Wasm backend gains the tcp/clock/fs builtins as
`env.<name>` host imports with native signatures and
failure values, `http_serve` in-module over the tcp host,
and a real wat-run host (14 cases match `gw wasm`, 22
superset cases match `gw run`, 5 rejected clearly). Emit
corpus: 115 positive cases, 30 rejected clearly. Unified
fixed point 4,158,257 bytes. Still a subset: the first
`gwc` binary needs the Rust bootstrap, there is no
embedded TinyCC/musl payload, and Wasm `select_recv` and
channel scheduler methods reject.

## Version 1.7.7 — Wasm throw/bytes/host imports, emit type_name, GC word cache, non-blocking scheduler

The self-hosted Wasm backend gains throw/catch/finally
(async throws are captured in the future and rethrown by
`await`), `bytes` values, `type_name`, general externs as
`env.<name>` host imports, and `std:http` through host
imports (14 cases match `gw wasm`, 19 superset cases match
`gw run`, 5 rejected clearly). The C emitter gains
`type_name`, leaving no valid-program emit reject (emit
corpus: 113 positive cases, 30 rejected clearly). Native
programs gain a non-blocking scheduler surface —
`future.ready()` / `future.wait(timeout_ms)`,
`channel.try_recv()` / `channel.recv_timeout(timeout_ms)` /
`channel.len()`, and `yield_now()` — and the self-hosted
checker types them like the Rust checker. Unified fixed
point 4,111,959 bytes. Still a subset: the first `gwc`
binary needs the Rust bootstrap and there is no embedded
TinyCC/musl payload.

## Version 1.7.6 — faster self-hosting, dynamic regex, runtime NUL, Json.obj, FFI generics, wider Wasm

The self-hosted compiler got faster and wider. Chunk-list
string building, a hash slot index for map lookup, and a
memcpy `gw_join` cut emitting `gwc.gw` from 155 s to 41 s
and checking it from 111 s to 18 s on the lab VPS (same
session). The whole regex family takes dynamic patterns
over an embedded native NFA/Pike core, runtime-built and
`const` NUL strings are length-prefixed end to end,
`Json.obj` aliases a shared `{str: Json}` map, and concrete
generic records cross FFI by value when their substituted
fields are scalars. The Wasm backend adds rest parameters,
eager async/spawn/await/channel, a libc extern whitelist,
`std:queue`, and pure `std:http` helpers (14 cases match
`gw wasm`, 15 superset cases match `gw run`, 5 rejected
clearly). Emit corpus: 112 positive cases, 31 rejected
clearly; unified fixed point 4,026,853 bytes. Still a
subset: the first `gwc` binary needs the Rust bootstrap and
there is no embedded TinyCC/musl payload.

## Version 1.7.5 — every measured example emits, wide Wasm, pkg git/registry, native gwc

The self-hosted compiler (`selfhost/gwc.gw`) grew on four sides.
The C emitter now handles variadic parameters and spread,
record destructuring, `format()`, JSON values, `std:http`
inlined over `tcp_*` builtins, FFI object records by value, and
NUL string literals, so every measured example emits, compiles,
and matches `gw run` (emit corpus: 108 positive cases, 30
rejected clearly). `regex_match` accepts a dynamic pattern
through a runtime engine; the rest of the regex family works
over a literal pattern. The Wasm emitter covers generics,
inheritance/interfaces/traits, imports, by-reference capture,
slicing, spread, and comprehensions. `gwc pkg` installs from
local folders, git, and a registry, `gwc lsp` diagnostics match
the Rust server on all 120 measured cases, and `gwc build`
gained `--release`, `--static`, and a SHA-256 cache, so an
earlier `gwc` rebuilds `gwc` with no Rust in the path. It is
still a subset, not 100% self-hosting: the first `gwc` binary
needs the Rust bootstrap, there is no embedded TinyCC/musl
payload, and one self-build stage takes about 13 minutes on
the lab VPS. The unified fixed point is 3,733,277 bytes.

## Version 1.7.4 — std inlining, GC/generics, wide Wasm, full LSP in gwc

The C emitter inlines the remaining pure `std:` source modules
(set, csv, hash, fuzzy, stack, deque, dotenv, retry, validate,
semver, cache, heap, sql, and siblings) and gains the GC/arena
builtins, wider generic patterns, float/bool payloads and
channels, and spawn capture assignment; it passes 42/43 measured
examples (emit corpus 97/31), with only the variadic parameters
in `foundations.gw` still rejected and `regex_match` limited to
a literal POSIX-ERE-compatible subset. The Wasm subset covers
records, enums, maps, optionals, results, tuples, `match`, and
closures (14 cases match `gw wasm`, 2 supersets match `gw run`,
7 rejected: generic/inherited records, imports, capture
mutation, unannotated lambdas, string indexing), and `gwc lsp`
is full — hover, completion, definition, references, rename,
document symbols, semantic tokens, precise diagnostics
(117/120 exact; 3 differ on `std:` import collisions). Still a
subset: git/registry packages are refused, the native backend
and runtime have no `.gw` counterpart, and the first `gwc`
binary still comes from the Rust bootstrap (fixed points:
emitter 1,903,755 bytes, `gwc` 3,026,761 bytes).

## Version 1.7.3 — checker parity, wider emitter, fmt/pkg/lsp and Wasm in gwc

The `.gw` checker agrees with `gw check` on the full measured corpus
(128/128 on its lane; `check.sh` now 229 checker cases, 120 parser
files), the C emitter passes 28/44 measured examples (emit corpus
84/42) with `pkg:` imports, container optionals/results, and FFI
`gw-link` markers, and `gwc` gains `fmt`, local-folder `pkg`, a basic
`lsp` (initialize/diagnostics/formatting), and `emit-wasm` for the
`wasm.gw` subset (int/float/bool/str/arrays; records, enums, maps,
optionals, results, closures, and imports refused by name). Still a
subset: unsupported `std:` imports, the GC arena builtins, and
generic tuples remain emitter rejects, git/registry packages and the
advanced LSP features are not implemented, and the first `gwc`
binary still comes from the Rust bootstrap.

## Version 1.7.2 — unified gwc compiler, E209, discard _, Wasm {str: T}, dotenv/roman, GC-safe futures

`selfhost/gwc.gw` checks, emits, compiles with `cc`, and runs `.gw` programs;
after the first Rust bootstrap it builds itself to a fixed point
(`sh selfhost/check-gwc.sh`, 1,813,879 bytes byte-identical). It is a subset
compiler, not a full `gw` replacement. The checker rejects non-void functions
that can fall through (E209); `_` is a reusable true discard; Wasm maps accept
`{str: T}`; `std:dotenv` and `std:roman` join the stdlib; futures/channels are
GC-safe with idempotent `await` (still blocking, no select/timeout).

## Version 1.7.1 — driver fixed point, run_cmd, deque/bitset, Wasm bool/str maps

The `.gw` C emitter compiles itself twice with byte-identical C
output (`sh selfhost/bootstrap.sh`), and emitted programs carry a
conservative mark-sweep GC runtime. The emitter covers nested
maps, maps of records, arrays of maps, nested arrays of scalar
containers, optional plain records, async bool/void, and FFI
callbacks and plain records by value to libc/libm.
`selfhost/driver.gw run` chains emit, `cc`, and execute. New
`std:stack`, `std:graph`, `std:unionfind`
(`examples/stdlib12.gw`). Emitter and checker sources are split
into short modules under `selfhost/emit/` and `selfhost/checker/`.

## Version 1.6.9 — GC pacing, grouped marking, fuzzy/glob, Wasm float maps

The collector paces itself against the live heap instead of
rescanning every 32 MiB, and marking groups objects by arena
block: a 1,000,000-key map workload drops from about 2,090 ms to
about 880 ms. Map tables grow at 75% load. New `std:fuzzy` and
`std:glob` (`examples/stdlib11.gw`); Wasm maps accept float
values (`examples/wasm10.gw`).

## Version 1.6.6 — codepoint substr, Wasm float/map print, hash/color

`substr`/`index_of` use code-point indices like `len(str)`.
Wasm prints floats and `{str: int}` maps exactly as natively
(`examples/wasm9.gw`). New `std:hash` and `std:color`
(`examples/stdlib10.gw`). The build cache key includes imported
`std:` module contents, and the self-hosting emitter handles
`str?`.

## Version 1.6.5 — faster regex/runtime, nested Wasm, heap/bloom/trie

Deterministic-sequence regex fast path: find-all 56.9 ms vs PHP
PCRE 71.4 ms (median of 15, same run). Register call-depth
budget, in-place append/concat, fused `s + str(n)`, halved GC
registry: fib 21.2, append 16.8, concat 5.4, map 65.7 ms
(`--release`). Wasm arrays nest and hold optionals/results
(`examples/wasm8.gw`). New `std:heap`, `std:bloom`, `std:trie`
(`examples/stdlib9.gw`); checker covers 53 parser files, 75
cases.

## Version 1.6.4 — faster runtime, Wasm arrays, wider checker

Header inlines for string/map/regex hot paths (concat 5.0 ms,
map 96.1 ms, regex 158.6 ms median of 7 under load, ahead of
Go/Python/Node; recorded Rust/Blood/PHP rows still win some).
GC-over-live-map and negated-regex-class bugs fixed. Wasm gains
`[Record]`, `[Enum]`, and `append` (`examples/wasm7.gw`). The
self-hosting checker covers closures, typed catch/finally, FFI,
generics, and subtype checks — 51 parser files, 70 checker
cases. See `examples/stdlib8.gw`.

## Version 1.6.3 — std:cache, std:ratelimit, std:diff

`std:cache` (LRU + TTL), `std:ratelimit` (per-key token
bucket), and `std:diff` (LCS line diff). Time is a millisecond
parameter. See `examples/stdlib7.gw`.

## Version 1.6.2 — [float] and [bool] arrays in Wasm

Wasm now supports `[float]` and `[bool]` alongside `[int]` and
`[str]`, including `sum` over `[float]`. See
`examples/wasm6.gw`. A native panic on optional/result array
literals is fixed.

## Version 1.6.1 — async and captures in the checker

The self-hosting checker now understands `async fn`/`Future<T>`,
`await`, `spawn`, `channel[T]`, try/catch/throw, and lambda
captures from top-level `let` variables. `examples/async.gw` and
stdlib2–6 join the checker subset. `--release` uses `-O3`.

## Version 1.6.0 — Wasm [str] arrays, std:semver, std:units

The Wasm target now supports `[str]` arrays: literals, indexing,
`len`, for-in (with index), parameters, and returns.
`examples/wasm5.gw` prints byte-identically natively and in
Wasm. Two new modules: `std:semver` (`semver_parse`,
`semver_valid`, `semver_format`, `semver_compare`) and
`std:units` (`format_bytes`, `parse_bytes`,
`format_duration_ms`, `parse_duration_ms`); see
`examples/stdlib6.gw`. The self-hosting checker knows both
modules and rejects assignment to a `const`, like the compiler.

## Version 1.5.9 — measured optimization, PHP and Blood benchmarks

User functions carry an inline hint, integer arithmetic uses the
overflow flag with inline multiply/divide/modulo checks, and maps
cache key hashes. The benchmark now measures Go, Python, Node,
Rust, PHP 8.3, and Blood 0.0.26: `--release` beats Go, Python,
and Node on every workload (fib 28 ms vs Go 32), Rust and Blood
still win most rows, and PHP's PCRE wins regex. Full table in the
README; reproduce with `python3 benchmark/perf.py --runs 7`.

## Version 1.5.8 — std:validate, std:money, std:geo

Three new modules: `std:validate` (`valid_email`, `valid_url`,
`valid_ipv4`, `valid_slug`, `valid_hex_color`, `valid_username`,
`phone_id_normalize` to `+62...`), `std:money` (`format_idr`,
`parse_idr`, `money_format`, `money_split`, `money_percent`),
and `std:geo` (`geo_distance_km`, `geo_bearing_deg`,
`geo_midpoint`). See `examples/stdlib5.gw`.

## Version 1.5.7 — std arguments in the self-hosting checker

`selfhost/checker.gw` checks `std:` function arguments like user
functions: `math_mean(1)`, a wrong argument count, and a wrong
record-method argument such as `q.push(1)` are rejected with the
same core message as `gw check`. The table holds 127 signature
entries from the compiler's std declarations.

## Version 1.5.6 — results in WebAssembly

`gw wasm` accepts results `T!` and `(T, E)!`: `ok(x)` / `err(x)`
in return, argument, assignment, record-field, and ternary
positions; `if ok n = result { ... }` binds the ok value;
`try result` forwards the error; `is_none`, `unwrap_or`,
equality, and `ok(x)` / `err(x)` printing match native.
`examples/wasm4.gw` prints identically natively and in Wasm.

## Version 1.5.5 — int(enum) and optional enum names

`int(Status.Failed)` is the variant index (0, 1, 2, ...), not
0/1. An optional enum prints its name: `some(Status.Failed)`.
Native and Wasm agree byte for byte on `examples/wasm3.gw`.

## Version 1.5.4 — Wasm enums/optionals, checker imports, retry

`gw wasm` accepts enums and optionals: `Status.Done`, `match`,
`let x: int? = none`, `x ?? 42`, `p?.name`, `if let`.
`examples/wasm3.gw` prints identically natively and in Wasm. The
self-hosting checker follows `pkg:` imports through
`.gw-packages` and accepts known `std:` modules. New `std:retry`
repeats a fallible operation with capped exponential
`backoff_delay`. Single-threaded programs inline the call-depth
counter. The website status section lists only limits that remain.

## Version 1.5.3 — faster runtime, same language

Nothing to relearn: every program that ran on 1.5.2 runs the same.
What changed is speed where small programs spend their time.
Integer `+` and `-` check overflow inline instead of calling the
runtime, function calls no longer pay a thread-local lookup on the
main thread, `str(int)` skips `snprintf`, and repeated `regex_*`
calls with the same pattern reuse the compiled pattern. The new
`benchmark/perf.py` compares against Go, Python, Node, and Rust;
recursive fib is still the weak spot (about 4x slower than Go in a
`--release` build), while append, string concat, and regex are
ahead of Go on the lab machine.

## Version 1.5.2 — routing, safe SQL, terminal UI, new modules

`std:http` can route now: `http_router_new()`, `add("GET",
"/hello/:name", handler)`, then `serve(port, max_requests)` in a
`spawn`. The handler gets `(params, query, body, headers)` and
returns `http_reply(200, ...)` or `http_json_reply(...)`; unknown
paths answer 404 and wrong methods 405, with caps on target,
headers, and body. `std:sql` binds values safely:
`db.exec_params("INSERT INTO item (name) VALUES (?)", [name])`
never turns data into SQL text, and `db.tx(fn(tx: SqlDb) -> bool
{ ... })` rolls back when the handler returns false. `std:ui`
renders `ui_table`, menus (`ui_select_render`, `ui_choose`), and
`ui_confirm` in the terminal — still no GUI toolkit. Three modules
are new: `std:uuid`, `std:base32`, and `std:jsonpath`
(`jsonpath_str(doc, "$.shop.name", "?")`). Run
`./gw run examples/stdlib3.gw` and `./gw run examples/sqlite.gw`.

## Version 1.5.1 — self-hosting checker follows imports

`selfhost/checker.gw` used to reject every `import`. It now follows
relative `.gw` imports transitively: paths resolve against the
importing file, declarations (functions, consts, records, enums,
externs) from all files merge before checking, and a file reached
twice loads once. A missing file reports `cannot import '...'` like
the compiler, a type error inside an imported file is caught, and
an imported file may not hold top-level statements or `main`.
Cycles are rejected with the cycle spelled out, which is stricter
than the Rust compiler (it loads each file once and accepts
cycles). `std:` and `pkg:` imports stay unsupported in the checker
subset and are rejected by name. Try it:

```sh
./gw run selfhost/checker.gw -- examples/notes-project/main.gw
sh selfhost/check.sh
```

## Version 1.5.0 — WebAssembly float, records, and maps

The `gw wasm` subset now covers real float arithmetic, comparison,
unary minus, `%`, `float(int)` / `int(float)` conversion, and
`print` through an `env.print_f64` host import. Records are
pointers into linear memory: literals with defaults, field reads
and writes (int/float/bool/str/`[int]`/record/`{str: int}`
fields), record parameters and returns, and methods. `{str: int}`
maps support literals, indexing, `len`, entry assignment with
growth visible through aliases, `map_has` / `map_get` / `map_del`
/ `map_clear` / `map_values` / `map_merge`, `key in m`, and
`for k in m` over a key snapshot. See `examples/wasm2.gw`,
assembled with `wat2wasm` and run in a Node host. Bool prints as
1/0 there; division by zero and a missing map key trap;
structural equality on records/maps and `str(float)` formatting
stay outside the subset and error by name.

## Version 1.4.9 — ownership checker and borrow

A plain assignment revives a moved variable; a compound assignment
still errors because it reads the old value. `if`, `if let`,
`match`, `try`, and ternary branches merge by fall-through path: a
variable is moved afterwards only when every fall-through branch
moved it, or it was already moved and not every branch revived it.
Moving an outer variable inside a loop without reassigning it in
the body is `E231`. New `borrow xs` reads without moving; the same
statement may not also move or assign `xs` (`E232`). There are no
lifetimes: a borrow lasts one statement. See
`examples/ownership.gw`.

## Version 1.4.3 — bigger stdlib

New modules: csv, config, log, xml, ws, sql, ui, ai, image, audio.
See `examples/stdlib.gw` and STDLIB.md.

## Version 1.4.2 — WebAssembly

`gw wasm FILE` emits WAT for the numeric subset; assemble with
`wat2wasm`. See `examples/wasm.gw`.

## Version 1.4.1 — effects and move

`fn load() needs fs` declares capabilities; undeclared effects are
compile errors, `provide fs { ... }` satisfies them at a call site,
and `move xs` transfers ownership. `gw signatures` prints JSON
signatures. See `examples/effects.gw` and `SKILL.md`.

## Version 1.4.0 — full FFI

`extern` accepts `ptr`/`ptr[T]`, records as C structs by value,
varargs, and `fn` callbacks. See `examples/ffi.gw`.

## Version 1.3.9 — native std:https

`https_get` and `https_post` run through an OpenSSL client linked
into the program, certificate and hostname verification always on.
See `examples/https.gw`.

## Version 1.3.8 — hybrid GC

Allocation still goes through the arena; `gc_collect()` now traces
reachable objects conservatively and frees arena blocks that hold
only garbage. Collection runs automatically past 32 MiB of
allocation (`gc_set_threshold` adjusts). See `examples/gc.gw`.

## Version 1.3.7 — async/await and threads

Calling an `async fn` returns `Future[T]` without blocking; `await`
waits for the value and rethrows exceptions from the thread.
`spawn(closure)` runs any `fn() -> T` on a worker thread, and
`channel[T]()` passes values between threads. See
`examples/async.gw`.

Captures are shared by reference, so the checker prevents data
races at compile time (E233): a spawn closure may read captured
variables and use channels and futures, but writing a captured
variable inside it — directly, through an alias, or through a
function or method that writes its parameter — is rejected.
Passing a local variable to an async function that writes it
is rejected too, as is spawning a function value whose
captures cannot be checked. The enclosing thread must also
await a spawn/async reader before writing a variable it may
still be reading, a handler stored in a record, array, map,
or tuple is checked the same way when it is spawned or called
on another thread, and a value sent through a channel belongs
to the receiver: using it again in the sender is rejected
(rebinding the variable to a fresh value is fine). Send
results through a channel or
return them from the closure/async function instead; each
worker counting into its own local and sending the partial
total gives an exact sum where a shared counter would race.

## Version 1.3.6 — exceptions

`throw value` raises any value; `try { } catch (e) { }` binds the
message as `str`, `catch (e: int)` catches only that type and
rethrows the rest, and `finally` runs on every path. Prefer `T!`
results for nearby failures; exceptions cross many call layers. See
`examples/exceptions.gw`.

## Version 1.3.5 — inheritance, interfaces, traits

`record Dog extends Animal` inherits fields and methods and may
override them; dispatch is dynamic, so an `Animal` or `Speaker`
value holding a Dog calls Dog's `speak()`. `interface` declares a
structural contract, `trait` adds default methods, and `implements`
validates the contract at the declaration. See
`examples/inheritance.gw`.

## Version 1.3.4 — generics

Functions and records take type parameters:
`fn identity[T](x: T) -> T`, `record Box[T] { value: T }`. The
compiler monomorphizes one concrete copy per instantiation, so there
is no runtime cost. Type arguments are inferred from call arguments
or written explicitly (`identity[int](7)`). Methods may add their own
parameters (`fn map[U](f: fn(T) -> U) -> Box[U]`). Generic functions
need an explicit return type and cannot be passed as values. See
`examples/generics.gw`.

## Version 1.3.3 — closure capture

Lambdas capture enclosing locals **by reference**: a captured variable
lives in a heap cell, so writes are visible both ways and state
survives between calls. Each `for` iteration captures its own cell.
See `examples/closure.gw`. One limit: a lambda cannot capture itself
through the variable it is assigned to; use a named function for
recursion.

## Version 1.3.2 — self-hosting parser and checker subset, `gw ast`

- `gw ast file.gw` prints one file's syntax tree as indented text.
  Imports are listed, not followed; the checker does not run.
- `selfhost/parser.gw` prints byte-identical output, written in
  Gwejh Code on the shared lexer in `selfhost/lexlib.gw`.
  `sh selfhost/check.sh` diffs the two on 24 files: the fixture,
  every example, the guides, gameGw, and the selfhost sources.
  Both reject the same 5 broken inputs.
- `selfhost/checker.gw` checks names and basic types over that
  tree, with error messages copied from the compiler. It agrees
  with `gw check` on 7 small programs and 8 error cases in
  `check.sh`. Its limits are stated, not hidden: imports are refused
  as unsupported, builtins outside its table type as unknown, and
  the foundations/FFI examples sit outside the subset.
- Digit separators in numeric literals: `12_500`, `0xFF_FF`,
  `1_000.5`.

## Version 1.3.1 — lexer written in Gwejh Code

- `selfhost/lexer.gw` tokenizes `.gw` files, checked against a
  fixture by `selfhost/check.sh`.
- Inline fast paths for `append` and string concat.

## Version 1.3.0 — much faster regex, append, and concat

- Regex: required-byte prefilter at a fixed offset, epsilon-closure
  table, ASCII bitmaps for character classes, single-block capture
  allocation. Still a Pike VM without backtracking, so hostile
  patterns stay safe.
- Array `append`, string `join`, and array `sum` optimized.
- The VS Code extension now bundles an LSP client: diagnostics,
  hover, completion, definition, references, rename, and document
  symbols from `gw lsp`, with no external dependencies.
- aarch64 FFI: named libraries are linked for aarch64; `libm` works
  with the static musl toolchain, other libraries must exist for
  aarch64 in the toolchain sysroot.
- Versioning: starting at 1.3.0, the last number increments; after
  1.3.9 comes 1.4.0, after 1.9.9 comes 2.0.0.

## What is new in 1.6.9

The self-hosted C emitter in `selfhost/emit.gw` now handles
records, maps, enums, closures, exceptions, generics, async
code, std: imports, FFI, bytes, and inheritance. Run
`sh selfhost/check-emit.sh` to see 60 positive cases match
`gw run` exactly and 44 negative cases rejected clearly.
The fixed point is not reached yet: bootstrap stage 2 is 2/5.
