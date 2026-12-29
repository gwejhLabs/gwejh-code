# Learning Gwejh Code 0.8 — Language Guide

[English](LEARN.md) · [Bahasa Indonesia](BELAJAR.md)

This is a summary guide. The full step-by-step guide is available in
Indonesian in [BELAJAR.md](BELAJAR.md). A runnable syntax summary can be
printed at any time with `./gw guide` (compact version: `./gw guide --mini`).

## Basics

```gw
let name = "Pengguna"          // variable; type is inferred
let age: int = 20              // explicit type annotation
const limit = 10               // compile-time constant
print("Halo, " + name)         // output with a trailing newline
print(name, age)               // multiple values, space separated
```

Basic types are `int`, `float`, `bool`, `str`, and `bytes`, plus arrays
(`[int]`), maps (`{str: int}`), records, tuples, optional values (`T?`),
and results (`T!`). Types are checked before the program runs.

## Functions and control flow

```gw
fn area(w, h: int) = w * h
fn greet(name: str = "Pengguna") -> str = "Halo, " + name
fn total(...nums: int) -> int = sum(nums)
let age = 20
let limit = 10

let label = age >= 18 ? "dewasa" : "muda"   // ternary
if age >= limit { print(label) } else { print("kecil") }
for i, x in [10, 20, 30] { print(i, x) }
let squares = [x * x for x in range(1, 6) if x % 2 == 1]
```

## Records, enums, optional values, results

```gw
record User {
    name: str,
    age: int = 0,
    fn greet() -> str = "halo " + self.name
}
enum Status { Pending, Done }

let u = User{name: "Pengguna", age: 20}
print(u.greet())
match Status.Done {
    case Status.Done { print("selesai") }
    else { print("menunggu") }
}

fn find(xs: [int], want: int) -> int? {
    for x in xs { if x == want { return x } }
    return none
}
print(find([1, 2, 3], 9) ?? -1)
```

## Text, regex, JSON, subprocesses

```gw
print("  x " |> trim() |> upper())                 // pipe operator
print(regex_find("^\\.([a-z]+) (.+)$", ".menu halo"))
print(split("a,b,c", ","), join(["a", "b"], "-"))
print(json_get_str("{\"nama\":\"Pengguna\",\"umur\":20}", "nama", "-"))
let (code, out, err) = run_cmd(["echo", "halo"], 5000, 4096)
print(code, trim(out))
```

Regular expressions use a Thompson NFA with a Pike VM and no backtracking,
so hostile patterns cannot cause exponential runtimes. `run_cmd` executes
a program directly without a shell, with a timeout and an output limit.

## Checking, running, building, testing

```sh
./gw check program.gw            # type-check only
./gw check --json program.gw     # structured diagnostic
./gw run program.gw              # run
./gw build program.gw -o app     # single static executable
./gw test program.gw             # run assert/assert_eq checks
```

## Design choices

Gwejh Code deliberately omits inheritance, closure capture, generics,
async/await, threads, exceptions, reflection, and macros. Each task has
one clear way to express it, which keeps the language small enough to
learn completely and predictable for AI tools to generate and repair.

## License

Gwejh Code is licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE).

## Tooling

`gw fmt FILE [--check]` formats source; `gw lsp` runs the language server.


Step-by-step tutorial: [TUTORIAL.en.md](TUTORIAL.en.md). Interactive learning page: `docs/belajar.html`.

## 1.3.0

- `gw pkg search [QUERY]` / `gw pkg add NAME` use the public static
  registry index with SHA-256 verification; first package `gwejh-math`.
- `gw build FILE --target aarch64` builds a static AArch64 Linux binary
  in one command when zig or an aarch64 compiler is available.
- Basic VS Code extension in `editors/vscode/`.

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


## 1.3.1

`selfhost/lexer.gw` tokenizes Gwejh Code source and is written in Gwejh
Code. Run `./gw run selfhost/lexer.gw -- examples/stok.gw` to see one
token per line. The Rust compiler remains the bootstrap; the parser and
checker move over in later steps. String and integer-array appends in
loops also got an inline fast path in this release.
