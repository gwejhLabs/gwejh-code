# Self-hosting

This directory holds the parts of the Gwejh Code compiler that are
written in Gwejh Code: a lexer, a parser, a type checker, and a C
emitter. Each part is a subset, and each subset is measured against
the Rust compiler, which stays the bootstrap and the authority. If
the two disagree outside the cases listed below, the Rust result is
the correct one.

Nothing here replaces `gw`. Every program in this directory runs
through `gw run`, so removing the Rust compiler removes the ability
to run any of it. What the directory proves is narrower: the
language can express its own front end, and that front end agrees
with the Rust front end on a named, repeatable set of inputs.

## Components

| File | Lines | Role | Checked against |
|---|---:|---|---|
| `lexlib.gw` | 142 | Tokenizer library. `lex_tokens(src)` returns `[Token]`, where a `Token` carries `kind`, `text`, `value`, `pos`, and `line`. A lexical error becomes one token of kind `error`; the caller stops there. | `fixture-tokens.txt`, plus the examples |
| `lexer.gw` | 24 | Command-line front end for `lexlib.gw`. Prints one `kind:text` line per token, without the end token. | Same fixture, byte for byte |
| `parselib.gw` | 1,359 | Parser library over `lexlib.gw` tokens. Builds a tree of `Node` records (`kind`, `text`, `kids`); the `text` of each node is the header line `gw ast` prints for that node, and `dump_ast` renders the tree back to that text. | `gw ast`, byte for byte |
| `parser.gw` | 19 | Command-line front end for `parselib.gw`. Prints the AST text for one file. | `gw ast`, byte for byte |
| `checker.gw` | 1,428 | Type checker over the `parselib.gw` tree, with its own import loader. Prints `ok` and exits 0 for an accepted program; prints the error and exits nonzero otherwise. | `gw check`, accept/reject plus core message |
| `emit.gw` | 459 | C emitter over the `parselib.gw` tree. Writes C to standard output. | `cc` output versus `gw run` output |
| `check.sh` | 390 | The parity script. Runs all four stages against the Rust compiler and stops at the first mismatch. | — |
| `fixture.gw`, `fixture-tokens.txt`, `fixture-ast.txt` | — | One small program and its expected token list and AST text. | — |
| `cases/` | — | Ten programs that must be rejected, each with a `.txt` file holding the core error message both checkers must produce. | `gw check` |

The import graph inside the directory is a chain, not four separate
programs: `lexer.gw` imports `lexlib.gw`; `parselib.gw` imports
`lexlib.gw`; `parser.gw`, `checker.gw`, and `emit.gw` import
`parselib.gw`. The checker and the emitter therefore run the lexer
and the parser as part of their own work.

## The driver

Since 1.6.9 `driver.gw` dispatches check/emit/ast/lex to the stages below over subprocesses, forwarding stdout, stderr, and exit code exactly. It also has a `build` command that chains `emit.gw` and `cc`: the emitted C goes to a temporary `OUTPUT.gw-build.c`, `cc` (or `$CC`) builds `OUTPUT.gw-build-bin`, and only when both succeed is the temporary binary renamed to `OUTPUT`. If the emitter refuses or `cc` fails, the refusal or compiler output goes to stderr, the failing stage's exit code becomes the driver's, the temporaries are removed, and a previous `OUTPUT` is left untouched. `build` does not run the checker first; refusing programs outside the subset is the emitter's own decision. All of this is orchestration over subprocesses of the Rust `gw` plus an external `cc`, not yet a single-process compiler and not evidence that `emit.gw` can compile itself. Each stage also has its own
`main()` and is invoked on its own:

```sh
./gw run selfhost/lexer.gw   -- file.gw    # kind:text, one token per line
./gw run selfhost/parser.gw  -- file.gw    # AST text, as gw ast prints it
./gw run selfhost/checker.gw -- file.gw    # prints ok, or the error
./gw run selfhost/emit.gw    -- file.gw > file.c
cc -o file file.c
./gw run selfhost/driver.gw  -- build file.gw file   # emit + cc, as above
```

No command chains load, check, emit, and compile into one step:
`driver.gw build` chains emit and `cc` only, and `emit.gw` does not
run `checker.gw` first; it does its own limited type tracking for
the types it supports and refuses the rest. The other orchestration
that exists is `check.sh` and `bootstrap.sh`, shell scripts, and the
Rust `gw` binary underneath all of it. `bootstrap.sh` proves stage 1
(the subset program `bootstrap-src.gw` through `emit.gw` and `cc`,
output identical to `gw run`) and then probes stage 2 honestly: it
tries to emit `checker.gw`, `emit.gw`, `driver.gw`, `parser.gw`, and
`lexer.gw` exactly as they are, prints each refusal verbatim, and
would only call a file passed after its emitted binary also matches
`gw run` on a safe fixture argument. Its summary states that the
fixed point is not reached while `emit.gw` cannot compile itself
and no second-stage result has been shown to match. The native backend, the Wasm
backend, the runtime, the standard library, the package commands,
the formatter, and the language server have no counterpart in this
directory.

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
selfhost parser ok (59 files match gw ast)
selfhost parser rejects 5 broken files, same as gw ast
selfhost checker ok (140 cases; subset agrees with gw check)
selfhost emit ok (C from emit.gw matches gw run output)
selfhost emit str? ok (some/none matches gw run, outside subset rejected)
```

The script's own messages are in Indonesian; the summary above is
the literal output. The whole run takes a few seconds.
`sh selfhost/measure-parity.sh` instead measures every `examples/*.gw` file without stopping at the first mismatch: emitter pass/reject/wrong plus checker agreement, never executing the network/server/SDL examples.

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

**Parser: 59 files.** For each file, the output of `parser.gw` and
the output of `gw ast` must be byte-identical (`cmp`). The 57 are
the fixture, the 40 files in `examples/`, the 5 files in the two
example projects, `guide.gw` and `guide-mini.gw`, the 6 `.gw` files
in this directory, and 3 files under `game/`. The `game/` directory
is gitignored and local, so a clean checkout reports 54, not 57;
the script adds `game/*.gw` only when those files exist. Five
further malformed inputs (an unfinished `let`, a parameter without
a type, an unclosed block, an unterminated string, a dangling
operator) must be rejected by both parsers; the wording of the two
errors is not compared. Adding a file to `examples/` raises the
parser count on its own, because the script globs that directory.

**Checker: 140 cases.** The 140 break down as 49 accepted files + 65 error cases in `cases/` + 26 generated import/std/pkg cases:

- 47 programs both checkers must accept, with `checker.gw`
  printing exactly `ok`. The list is written out in `check.sh` — it
  is not a glob. It covers the fixture, most of `examples/`, both
  guides, the entry points of the two example projects, and
  `lexer.gw`, `parser.gw`, `emit.gw`, and `checker.gw` itself, so
  the checker does check its own source. Library files that are
  only ever imported (`lexlib.gw`, `parselib.gw`, the project
  modules) are not on the list, because `gw check` does not treat
  them as standalone programs either.
- 10 rejected programs in `cases/`. Both checkers must reject each
  one, and both messages must contain the core text in the matching
  `.txt` file: an argument of the wrong type, a wrong argument
  count, a wrong array element type, a bad binary operation,
  assignment to a `const` (plain and compound), a wrong `if`
  condition, a wrong `let` annotation, an unknown function, and an
  unknown variable.
- 26 cases the script generates under `/tmp/gw-check-import/`:
  transitive relative imports with declarations merged across files
  and a file reached by two paths loaded once; a missing import, a
  type error inside an imported file, and assignment to an imported
  `const`, each rejected by both with the same core message; known
  and unknown `std:` modules; `std:` argument type, count, and
  method errors; correct and incorrect use of `std:heap`,
  `std:bloom`, `std:trie`, `std:hash`, `std:color`, `std:fuzzy`,
  and `std:glob`; a `pkg:` import resolved through `.gw-packages`
  and a missing package; a reversed subtype assignment; an unknown
  variable inside a lambda; and a typed `catch` binding used at the
  wrong type.

One of the 140 is not agreement. An import cycle is rejected by
`checker.gw` with a message that spells the cycle out
(`import cycle detected: a.gw -> b.gw -> a.gw`), while the Rust
loader loads each file once and accepts the cycle. The subset is
deliberately stricter there. The other 82 require the same verdict
from both checkers, and for rejected programs the same core message
as a substring — not the same full text, and not the same position
information.

**Emitter: two programs and one refusal.** `check.sh` emits C for a
program using recursion, `while`, `for` over `range`, and `print`,
compiles it with `cc`, and diffs its output against `gw run` on the
same source. It then does the same for a `str?` program covering
`some`/`none` printing, `??`, `is_none`, and equality by content.
A third program that adds a `str?` to a `str` must be refused with
an `error: emit subset:` message instead of producing C. There is
no count for this stage, and two programs is the whole of the
evidence.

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
  therefore accept programs `gw check` rejects; the 140 cases are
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

The emitter covers functions and top-level statements over four
types — `int`, `bool`, `str`, and `str?` — with `let` (including
a `str?` annotation), assignment, `if`, `while`, `for` over
`range(...)`, `return`, `print`, binary and unary operators, `??`
and `is_none` for `str?`, and calls between declared functions,
including `str?` parameters and results. `str?` is represented in
C as `const char *` with `none` as `NULL`, so a `str` value needs
no conversion to enter a `str?`, and `str?` equality compares
contents, not addresses. The generated C includes only `<stdio.h>`,
`<stdlib.h>`, and `<string.h>`, plus a `gw_concat` helper when
string concatenation is used. There is no runtime and no garbage
collector in the output.

Most other constructs are refused with an `error: emit subset:`
message: array and map expressions, record and enum declarations,
imports, `match`, a `float` type annotation, and any other
declaration or statement kind outside the list above. Some of
those refusal messages are in Indonesian.

The refusal is not complete, because the emitter never sees a
checked program and its own type tracking covers only the four
types above. Three holes are known. An unannotated float literal
is emitted into an integer variable (`let x = 1.5` becomes
`long long x = 1.5;`), so the C compiles and prints `1`. A call
to a function the emitter does not know — a builtin such as
`read_file` or `args` — is emitted as a plain C call to an
undefined function, so the C does not compile. A lambda is lifted
to a C function but the variable holding it is declared as an
integer, which also does not compile. Programs for the emitter
must stay inside the subset by construction; `check.sh` proves the
two programs it emits and the one refusal it tests, nothing more.

## Bootstrap map and the fixed point

A fixed point is the point where the compiler, compiled by itself,
produces a compiler that compiles itself to the same output again.
This directory is not there. The stages reached so far:

| Stage | State |
|---|---|
| 0. Rust compiler (`src/`) | Builds `gw`; compiles and runs every `.gw` program, including all of this directory. The bootstrap. |
| 1. Lexer in Gwejh Code | Done as a subset. Tokenizes its own source and every example; exact match on the fixture. |
| 2. Parser in Gwejh Code | Done for the surface grammar of one file. Byte-identical AST text against `gw ast` on the files `check.sh` lists, including its own source. |
| 3. Checker in Gwejh Code | Done as a subset. Checks its own source and agrees with `gw check` on the 140 cases above, with the holes listed under Checker. |
| 4. C emitter in Gwejh Code | Done as a narrow subset: four types, no records, arrays, maps, or imports. Output matches `gw run` on two programs. |
| 5. Self-compilation | Not started in any usable form. `emit.gw` cannot emit `lexlib.gw`, `parselib.gw`, `checker.gw`, or itself: those files use records, arrays, maps, string operations, file reading, `args()`, and `exit()`, all outside the emitter subset. |
| 6. Fixed point | Not reached. No stage-5 compiler exists, so there is nothing to compare against itself. |

Checking its own source (stage 3) and parsing its own source
(stage 2) are not self-compilation. Both run inside the Rust
compiler's code generation and runtime.

Closing the gap needs, in order:

1. An emitter that covers the language the self-hosted sources
   actually use: records, arrays, maps, the string and file
   builtins, `args()` and `exit()`, and multi-file programs with
   imports resolved the way the checker loader resolves them.
2. A driver that runs load, check, and emit in one process and
   hands the C to `cc`, so the result is a standalone binary
   rather than a stage invoked through `gw run`.
3. A C runtime whose behaviour matches the Rust runtime for the
   subset in use — allocation, string handling, printing formats,
   and error exits — since the emitted compiler would depend on it
   for every operation.
4. The fixed-point test itself: compile the self-hosted compiler
   with the Rust-built `gw` path to get compiler A; use A to
   compile the same sources to get compiler B; use B to compile
   them again to get compiler C. The fixed point is B and C
   producing identical output. Until that comparison exists and
   passes, "self-hosting" in this repository means stages 1–4
   above, and the Rust compiler remains required.
