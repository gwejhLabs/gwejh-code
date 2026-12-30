# Self-hosting

This directory holds the parts of the Gwejh Code compiler that are
written in Gwejh Code: a lexer, a parser, a type checker, a C
emitter, and a Wasm emitter. Each part is a subset, and each subset is measured against
the Rust compiler, which stays the bootstrap and the authority. If
the two disagree outside the cases listed below, the Rust result is
the correct one.

The stage programs still run through `gw run`, but they are no
longer the only shape: `gwc.gw` merges lexer, parser, checker,
emitters, and driver into one program (see "The unified compiler"
below). Built once through the Rust bootstrap, the `gwc` binary
checks, emits C and WAT, builds, and runs subset programs --
including `gwc.gw` itself, to a fixed point -- with no Rust
compiler in its path. It does not replace `gw`: the subsets below
are still subsets, and the native backend, package commands,
formatter, and language server have no `.gw` counterpart.

## Components

| File | Lines | Role | Checked against |
|---|---:|---|---|
| `lexlib.gw` | 142 | Tokenizer library. `lex_tokens(src)` returns `[Token]`, where a `Token` carries `kind`, `text`, `value`, `pos`, and `line`. A lexical error becomes one token of kind `error`; the caller stops there. | `fixture-tokens.txt`, plus the examples |
| `lexer.gw` | 24 | Command-line front end for `lexlib.gw`. Prints one `kind:text` line per token, without the end token. | Same fixture, byte for byte |
| `parselib.gw` | 1,359 | Parser library over `lexlib.gw` tokens. Builds a tree of `Node` records (`kind`, `text`, `kids`); the `text` of each node is the header line `gw ast` prints for that node, and `dump_ast` renders the tree back to that text. | `gw ast`, byte for byte |
| `parser.gw` | 19 | Command-line front end for `parselib.gw`. Prints the AST text for one file. | `gw ast`, byte for byte |
| `checker.gw` + `checker/*.gw` | 85 + 2,933 | Type checker over the `parselib.gw` tree, with its own import loader. Prints `ok` and exits 0 for an accepted program; prints the error and exits nonzero otherwise. | `gw check`, accept/reject plus core message |
| `emit.gw` + `emit/*.gw` | 78 + 11,284 | C emitter over the `parselib.gw` tree, in 31 short modules under `emit/` (most under 500 lines), imported in declaration order. Writes C to standard output. | `emit-cases/` corpus via `check-emit.sh`, plus the fixed point in `bootstrap.sh` |
| `wasm.gw` + `wasm/*.gw` | 48 + 3,057 | Wasm emitter over the `parselib.gw` tree, in 8 modules under `wasm/`. Writes WebAssembly text (WAT) to standard output for the subset below. | `wasm-cases/` corpus via `check-wasm.sh`, output byte for byte against `gw wasm` under one host |
| `check.sh` | 423 | The parity script. Runs all stages against the Rust compiler and stops at the first mismatch. | — |
| `check-wasm.sh` + `wat-run.py` | 114 + 714 | The Wasm corpus script and its WAT assembler/host runner (the lab box has Node but no wat2wasm). | — |
| `fixture.gw`, `fixture-tokens.txt`, `fixture-ast.txt` | — | One small program and its expected token list and AST text. | — |
| `cases/` | — | Ten programs that must be rejected, each with a `.txt` file holding the core error message both checkers must produce. | `gw check` |

The import graph inside the directory is a chain, not four separate
programs: `lexer.gw` imports `lexlib.gw`; `parselib.gw` imports
`lexlib.gw`; `parser.gw`, `checker.gw`, `emit.gw`, and `wasm.gw`
import `parselib.gw`. The checker and the emitter therefore run the lexer
and the parser as part of their own work.

## The driver

Since 1.6.9 `driver.gw` dispatches check/emit/ast/lex to the stages below
over subprocesses, forwarding stdout, stderr, and exit code exactly. It also
has a `build` command that chains `emit.gw` and `cc`: the emitted C goes to
a temporary `OUTPUT.gw-build.c`, `cc` (or `$CC`) builds
`OUTPUT.gw-build-bin`, and only when both succeed is the temporary binary
renamed to `OUTPUT`. If the emitter refuses or `cc` fails, the refusal or
compiler output goes to stderr, the failing stage's exit code becomes the
driver's, the temporaries are removed, and a previous `OUTPUT` is left
untouched. `build` does not run the checker first; refusing programs outside
the subset is the emitter's own decision. The `run` command chains all three
stages itself — emit, `cc`, execute — through `run_cmd`, the no-shell
subprocess builtin that captures stdout, stderr, and the exit code:

```sh
./gw run selfhost/driver.gw -- run file.gw -- program-args...
```

The emitted C goes to the temporary `file.gw.gw-run.c` and the binary to
`file.gw.gw-run-bin` (an existing temporary is never overwritten); the
driver then executes the binary with the arguments after `--`, forwards its
stdout, stderr, and exit code exactly, and removes the temporaries on
success, failure, and timeout alike. A failing emit or `cc` stage is
reported on stderr with an `error: driver run:` prefix and that stage's exit
code, and the program is not run; a program that exceeds
`GW_DRIVER_RUN_TIMEOUT_MS` (falling back to `GW_DRIVER_TIMEOUT_MS`, default
120 s) is killed and exits 124. `selfhost/driver-example.gw` is a worked
example — `./gw run selfhost/driver.gw -- run selfhost/driver-example.gw --
World`, or `-- fail` for stderr plus exit 3 — and `sh
selfhost/check-driver.sh` tests the whole driver: run output against `gw
run`, literal argument passing (no shell), stdout/stderr/exit forwarding,
emit refusal, `cc` failure, timeout, temporary refusal, and the `build` and
dispatch regressions. (`emit.gw` compiling itself is proven separately by `bootstrap.sh`, below.)
Each stage also has its own
`main()` and is invoked on its own:

```sh
./gw run selfhost/lexer.gw   -- file.gw    # kind:text, one token per line
./gw run selfhost/parser.gw  -- file.gw    # AST text, as gw ast prints it
./gw run selfhost/checker.gw -- file.gw    # prints ok, or the error
./gw run selfhost/emit.gw    -- file.gw > file.c
cc -o file file.c
./gw run selfhost/driver.gw  -- build file.gw file   # emit + cc, as above
./gw run selfhost/driver.gw  -- run file.gw -- args  # emit + cc + execute
```

No command chains load, check, emit, and compile into one step:
`driver.gw build` chains emit and `cc`, `driver.gw run` adds
executing the result, and `emit.gw` does not
run `checker.gw` first; it does its own limited type tracking for
the types it supports and refuses the rest. The other orchestration
that exists is `check.sh` and `bootstrap.sh`, shell scripts, and the
Rust `gw` binary underneath all of it. `bootstrap.sh` proves three stages: stage 1, the subset program
`bootstrap-src.gw` through `emit.gw` and `cc`, output identical
to `gw run`; stage 2, the fixed point for the emitter (below);
and stage 3, probes that emit `checker.gw`, `driver.gw`,
`parser.gw`, and `lexer.gw` exactly as they are; a probe only
counts as passing after its emitted binary also matches `gw run`
on a safe fixture argument. Since 1.7.1 all four pass: the
emitter supports `run_cmd` / `run_cmd_input`, so the driver
itself is emitted and runs. The native backend, the runtime, the
standard library, the package commands, the formatter, and the
language server have no counterpart in this directory; the Wasm
backend has the subset counterpart below.

## The unified compiler

`gwc.gw` imports `parselib.gw`, every `checker/*.gw` module,
every `emit/*.gw` module, and every `wasm/*.gw` module into a
single program and adds the driver logic in-process: `check`,
`emit`, `emit-wasm`, `ast`, and `lex` call
the stages directly, and `build`/`run` chain check + emit + `cc`
(+ execute) without dispatching to a subprocess `gw` -- `cc` and
the built program are the only external processes. Five helper
names that collided between checker and emitter were renamed on
the checker side (`check_split_top`, `check_is_subtype`,
`check_canon_path`, `check_fn_name_of`, `check_import_path_of`),
`emit_program(path)` returns the C text `emit_main` used to
write, and `check_program(path)` is the checker entry both
`checker.gw` and `gwc.gw` call. `build`/`run` check first;
`--no-check` skips the checker for programs the emitter accepts
but the checker subset rejects (measured on `emit-cases/`:
65/74 run with check, 73/74 with `--no-check`; the remaining
case is the NUL-in-`str` limit below). One parity fix came with
the merge: the emitted runtime `split("", sep)` returned `[]`
where Rust returns `[""]`, which crashed the emitted checker on
any `main` without a return annotation;
`emit-cases/36-split-empty.gw` pins the corrected behaviour.

```sh
./gw run selfhost/emit.gw -- selfhost/gwc.gw > gwc.c   # stage 0, Rust
cc -O1 -o gwc gwc.c -lm
./gwc check file.gw
./gwc emit-wasm file.gw > file.wat
./gwc build file.gw file
./gwc run file.gw -- program-args...
./gwc build selfhost/gwc.gw gwc-b   # gwc builds itself
sh selfhost/check-gwc.sh            # full proof, bounded
```

`check-gwc.sh` proves the chain end to end: stage 0 (Rust) builds
compiler A; A checks `gwc.gw` and builds it into B (check + emit
+ `cc` in one process, no Rust); B emits `gwc.gw` to `stage2.c`,
`cc` builds C, C emits `stage3.c`, and the two are byte-identical
-- the fixed point for the unified compiler, with the same one
known `stage1.c` difference (the `lexlib.gw` `"\0"` literal) as
the emitter fixed point. It then exercises B on fixtures, a
corpus sample against `gw run` output (oracle only), argument/
stderr/exit forwarding, and refusal cleanup. Self-check takes
roughly 20 s and self-emit roughly 30 s on the lab VPS; the
emitted compiler is still slow (quadratic string building).

## The Wasm backend

`wasm.gw` is the `.gw` counterpart of `gw wasm` for a core
subset: `int` (i64), `float` (f64), `bool` (i32, printed as
1/0 through the host, as in the Rust backend), `str`, and
arrays of those at any depth, with functions, recursion,
parameter defaults, consts, if/else, while, for over
`range(...)` and arrays (including the index-pair form),
break/continue, choose, and the `print`, `len`, `sum`,
`append`, `str`, `int`, `float`, `abs`, `sqrt`, `floor`,
`ceil`, and `trunc` builtins. Records, enums, maps,
optionals, results, closures, imports, and everything else
are refused by name with `error: wasm subset: ...` and exit 1.
The module shape and host interface match the Rust backend:
imports `env.print_i64` / `env.print_str` (each `print`
argument is one host call), an exported memory, exported
functions, and an exported `main`, with the same
length-prefixed string and 8-byte-slot array layout, so the
two modules are interchangeable for a host. Only the runtime
helpers a module uses are emitted. Float printing is the
native `%.15g` form (plus `.0` on a bare integer), computed
exactly from the binary value; a float literal itself still
carries the `%.15g` text `parselib.gw` recorded, the same
known truncation the C emitter has, with an overflowing
literal clamped to the largest finite double. One measured
superset: string interpolation is accepted here and refused
by `gw wasm`.

```sh
./gw run selfhost/wasm.gw -- file.gw > file.wat
./gwc emit-wasm file.gw > file.wat   # same backend, in gwc
sh selfhost/check-wasm.sh            # corpus proof, bounded
```

`check-wasm.sh` emits every program in `wasm-cases/` (plus
`examples/wasm.gw`) with both backends, assembles both WAT
modules with `wat-run.py` -- a small WAT assembler plus Node
host, because the lab box has Node but no wat2wasm -- runs
them under the identical host, and compares the output byte
for byte; the WAT text is not compared. The template case is
compared against `gw run` instead, and the `reject/` cases
must be valid for `gw run` and refused clearly here.

## Running the parity check

The script calls `./gw` by that exact path, and it calls `cc` for
the emitter stage, so both must exist first. From the repository
root:

```sh
make build                 # produces target/release/gw
cp target/release/gw ./gw  # or: make portable, which installs ./gw
sh selfhost/check.sh
```

`check.sh` changes to the repository root itself, so it can also be
started from another directory as `sh path/to/selfhost/check.sh`. It
writes scratch files under `/tmp` (`gw-lexer-out.txt`,
`gw-ast-rust.txt`, `gw-check-import/`, and similar) and leaves them
there. It runs under `set -eu`: the first mismatch prints a diff or
a message naming the file and exits nonzero; later stages do not
run. A passing run in the current tree prints:

```text
selfhost lexer ok
selfhost parser ok (112 files match gw ast)
selfhost parser rejects 5 broken files, same as gw ast
selfhost checker ok (192 cases; subset agrees with gw check)
selfhost emit ok (C from emit.gw matches gw run output)
selfhost emit str? ok (some/none matches gw run, outside subset rejected)
```

The script's own messages are in Indonesian; the summary above is
the literal output. `check.sh` then runs the emit corpus
(`check-emit.sh`: 77 positive cases, 45 negative) and
`bootstrap.sh` (stage 1, the stage-2 fixed point, and stage-3
probes).
`sh selfhost/measure-parity.sh` instead measures every `examples/*.gw` file
without stopping at the first mismatch: emitter pass/reject/wrong plus
checker agreement, never executing the network/server/SDL examples.

## What the numbers mean

The counts are counts of inputs in `check.sh`, not a percentage of
the language and not a proof about programs the script never
touches.

**Lexer.** The token list for `fixture.gw` must match
`fixture-tokens.txt` exactly. The lexer must then tokenize its own
source (`lexer.gw`, checked for a `keyword:fn` line) and tokenize
every `examples/*.gw` file without an error token; for the examples
the output is discarded, so this stage proves the lexer survives
those files, not that every token in them is right.

**Parser: 112 files.** For each file, the output of `parser.gw` and
the output of `gw ast` must be byte-identical (`cmp`). The 112 are
the fixture, the 46 files in `examples/`, the 5 files in the two
example projects, `guide.gw` and `guide-mini.gw`, the 10 entry
`.gw` files in this directory, the 8 `checker/*.gw` modules, the
32 `emit/*.gw` modules, and the 8 `wasm/*.gw` modules. Files under `game/` are added only
when they exist (that directory is gitignored and local). Five
further malformed inputs (an unfinished `let`, a parameter without
a type, an unclosed block, an unterminated string, a dangling
operator) must be rejected by both parsers; the wording of the two
errors is not compared. Adding a file to `examples/` raises the
parser count on its own, because the script globs that directory.

**Checker: 192 cases.** The cases break down as 57 accepted files + 102
error cases in `cases/` + 33 generated import/std/pkg cases:

- 57 programs both checkers must accept, with `checker.gw`
  printing exactly `ok`. The list is written out in `check.sh` — it
  is not a glob. It covers the fixture, most of `examples/`, both
  guides, the entry points of the two example projects, and
  `lexer.gw`, `parser.gw`, `emit.gw`, `checker.gw` itself, and `gwc.gw`, so
  the checker does check its own source. Library files that are
  only ever imported (`lexlib.gw`, `parselib.gw`, the project
  modules) are not on the list, because `gw check` does not treat
  them as standalone programs either.
- 102 rejected programs in `cases/`. Both checkers must reject
  each one, and both messages must contain the core text in the
  matching `.txt` file.
- 33 cases the script generates under `/tmp/gw-check-import/`:
  transitive relative imports with declarations merged across files
  and a file reached by two paths loaded once; a missing import, a
  type error inside an imported file, and assignment to an imported
  `const`, each rejected by both with the same core message; known
  and unknown `std:` modules; `std:` argument type, count, and
  method errors; correct and incorrect use of the newer `std:`
  modules through `std:deque`/`std:bitset`; a
  `pkg:` import resolved through `.gw-packages`
  and a missing package; a reversed subtype assignment; an unknown
  variable inside a lambda; and a typed `catch` binding used at the
  wrong type.

One generated case is not agreement. An import cycle is rejected
by `checker.gw` with a message that spells the cycle out
(`import cycle detected: a.gw -> b.gw -> a.gw`), while the Rust
loader loads each file once and accepts the cycle. The subset is
deliberately stricter there. The other cases require the same
verdict from both checkers, and for rejected programs the same
core message as a substring — not the same full text, and not the
same position information.

**Emitter: the `emit-cases/` corpus.** `check.sh` itself emits C
for two programs (recursion/`while`/`for`/`print`, and a `str?`
program) plus one refusal, but the real evidence is
`check-emit.sh`: every program in `selfhost/emit-cases/*.gw`
(74 at the time of writing) is emitted, compiled with `cc`, and
diffed byte for byte against `gw run`, and every program in
`emit-cases/reject/` and `emit-cases/reject-invalid/` (43) must
be refused with a clear `error: emit subset:` message.

## Subset limits

### Lexer

Token rules follow the Rust lexer in `src/syntax.rs`, including
`0x` and `0o` literals, `_` digit separators, and float exponents.
The keyword list is the Rust list, so `record`, `enum`, `none`,
`ok`, `err`, and `try` lex as ordinary identifiers. One difference
is deliberate: non-ASCII whitespace and non-ASCII identifiers are
rejected here, where the Rust compiler accepts some of them.

### Parser

The parser covers the full surface grammar of one file: imports,
records with methods, enums, `const`, `extern`, functions with
grouped parameters, defaults, and rest parameters, lambdas,
template strings, comprehensions, `reduce`, pipes, `??`, `?.`,
spread, slices, `match`, `if let` / `if ok`, and destructuring.
Imports are recorded as nodes, not followed — the same behaviour
as `gw ast`, which is the output being matched. Two limits remain:
the nesting depth cap is 200 here against 48/128 in the Rust
parser, so a deeply nested file can be accepted here and rejected
there, and parse error wording does not always match the Rust
wording.

The tree itself is a plain structure: each `Node` is a kind string,
a text string, and a list of children, and the checker and emitter
read details such as parameter types back out of the text. That
keeps the AST text and the internal tree the same thing, at the
cost of string parsing where a typed tree would carry fields.

### Checker

Checked: known variable and function names, literal and variable
types, binary and unary operators, `let` annotations, `if`,
`while`, and ternary conditions, argument and result types of
declared functions, array and map element types, record fields,
enum variants, `return` types, and assignment to a `const`,
including compound assignment and an imported `const`. Relative
imports are followed transitively, resolved against the importing
file, with function, `const`, record, enum, and `extern`
declarations merged across files. Known `std:` modules register
full signatures from a table in `checker.gw`, so `std:` arguments
are checked like user functions; `pkg:` imports resolve through
`.gw-packages` searched upward, as in the Rust compiler.
Inheritance, interfaces, and traits are checked through the
supertype chain, with inherited fields and methods looked up along
it. Closures are checked against a snapshot of the environment at
the point where the lifted lambda is referenced.

Not checked, stated plainly:

- Builtins outside the checker's table are known by name but typed
  `unknown`, and anything typed `unknown` passes. A method call on
  an `unknown` value is not checked at all. The checker can
  therefore accept programs `gw check` rejects; the checked cases are
  where the two are known to agree, not a bound on where they
  differ.
- Generic type parameters (a single capital letter) are treated as
  `unknown`. There is no monomorphisation and no check that two
  uses of a parameter agree.
- `optional` and `result` types are handled only at a basic level.
- There is no `match` exhaustiveness check and no dead-code check.
  The Rust compiler also accepts a `match` that omits enum
  variants, so that gap is shared.
- Mutability beyond assignment to a `const` is not checked; for
  example, a declaration that shadows a `const` name passes.
- Import paths are canonicalised lexically, so two symlinks to one
  file look like two files and load twice.
- The `std:` signature table is maintained by hand in
  `checker.gw`. A new standard library module is unchecked here
  until its signatures are added, and `check.sh` only catches that
  for the modules it exercises.

### Emitter

The emitter covers most of the language the self-hosted sources
use: scalar, array, map, plain and generic records, enums,
interpolation, tuples, optionals, results, closures with
captures, exceptions, generics, async/spawn/channel, file
imports, `std:` imports (math, path, text, color, xml, queue),
FFI to libc with `ptr`, bytes, inheritance/interface/trait
records, and nested arrays whose containers hold scalars
(`[[int]]`, `[[str]]`, `[{str: str}]`, `[[{str: str}]]`). A
user-declared function shadows a same-named non-reserved builtin,
as in the Rust compiler. The exact boundary is the corpus:
`emit-cases/` for what works, `emit-cases/reject/` and
`emit-cases/reject-invalid/` for what is refused with a clear
`error: emit subset:` message (nested maps, maps of arrays,
nested arrays of records/objects, `pkg:` imports, non-libc FFI,
async bool/void results, and more).

The generated C carries its own runtime: a conservative
mark-sweep garbage collector (stack, data segment, and register
roots; collection disabled once a thread has spawned), because
string building otherwise leaks every intermediate concat and a
compiler-sized program exhausts memory. Strings are still
NUL-terminated `const char *`, so a `str` value containing a NUL
byte does not survive emission: the `"\0"` literal in
`lexlib.gw` is the one known place this bites (see the fixed
point below).

## Bootstrap map and the fixed point

A fixed point is the point where the compiler, compiled by itself,
produces a compiler that compiles itself to the same output again.
For the emitter, this directory is there. The stages reached so
far:

| Stage | State |
|---|---|
| 0. Rust compiler (`src/`) | Builds `gw`; compiles and runs every `.gw` program, including all of this directory. The stage-1 bootstrap. |
| 1. Lexer in Gwejh Code | Done as a subset. Tokenizes its own source and every example; exact match on the fixture. |
| 2. Parser in Gwejh Code | Done for the surface grammar of one file. Byte-identical AST text against `gw ast` on the files `check.sh` lists, including its own source and the `emit/*.gw` modules. |
| 3. Checker in Gwejh Code | Done as a subset. Checks its own source and agrees with `gw check` on the cases above, with the holes listed under Checker. It also emits and runs through the emitter (bootstrap stage 3 probe). |
| 4. C emitter in Gwejh Code | Done for the subset above; the `emit-cases/` corpus matches `gw run` byte for byte through `cc`. |
| 5. Self-compilation | Done for the emitter: `emit.gw` (with `parselib.gw`/`lexlib.gw`) emits itself, `cc` builds compiler A, and A emits the same source again. |
| 6. Fixed point | Reached for the emitter: compiler B, built from A's output, emits C byte-identical to A's output (`bootstrap.sh` stage 2, hard-failing). |
| 7. Unified compiler | `gwc.gw` merges lexer, parser, checker, emitter, and driver into one program; A builds B from it (check + emit + `cc`, no Rust), and B/C emit byte-identical C for `gwc.gw` (`check-gwc.sh`, hard-failing). |

The one known stage-1/stage-2 difference is the `"\0"` string
literal in `lexlib.gw`: the Rust runtime keeps the NUL byte in
the token value, the emitted C runtime's NUL-terminated strings
read it back as `""`, so compiler A's output differs from the
Rust-run emitter's output in exactly that one literal. A and B
agree with each other, which is the fixed point; programs whose
own source contains a `"\0"` literal are the visible casualty
of the C string representation.

What is not self-hosted: the Rust compiler remains the stage-1
bootstrap that produces the first compiler A (after that, `gwc`
rebuilds itself), and the native backend, runtime, standard
library, package commands, formatter, and language server have
no counterpart in this directory. The Wasm backend's counterpart
is the subset above, not the full Rust backend. The emitted compiler is also
slow — roughly a minute to emit itself, against a few seconds
under the Rust runtime — because its string building is
quadratic; the GC keeps it near 100 MB while it does so.
