# Self-hosting feature audit

Historical audit from the 1.6.7 era, kept for the method and the
prioritisation reasoning. The corpus has since grown and split
into short modules (`selfhost/emit/*.gw`, `selfhost/checker/*.gw`),
and the emitter reached its fixed point in 1.7.0; the counts
below are not current state. Current numbers live in
`selfhost/README.md` and `selfhost/PARITY.md`.

Which language features and builtins the self-hosted compiler sources
actually use, and which emitter gaps block compiling them. The point of
the audit is prioritisation: features with a count of zero here do not
need emitter support for bootstrapping, however prominent they are in
the language at large.

## Method

- Corpus: the six compiler sources in this directory — `lexer.gw`,
  `lexlib.gw`, `parser.gw`, `parselib.gw`, `checker.gw`, `emit.gw`.
  `fixture.gw` is test input, not compiler code, and is excluded.
- Counts are AST node occurrences from `./gw ast <file>` (version
  1.6.7), summed over the six files. One node is one occurrence in the
  source; a construct written once but executed in a loop counts once.
- Constructs the parser desugars away (pipe `|>`, expression-bodied
  functions) and constructs whose absence needs confirming were counted
  in the source text after stripping comments and string literals, so
  feature names mentioned inside string tables (the checker and parser
  contain many) never inflate the numbers. Template interpolations
  `${...}` were counted inside string literals before stripping.
- A call counts as a builtin call when its name is in the builtin name
  table in `checker.gw` (`is_builtin`, 234 names). Every other call
  resolves to a function declared in the corpus; there are no
  unresolved call names.
- Type counts come from the annotation text the AST prints for
  parameters, return types, annotated `let`s, and record fields
  (349 annotations in total). Nested types count per component, so
  `{str: str}` contributes one map type and two `str`s.

## Corpus

| File | Lines | Functions | Records | Imports |
| --- | ---: | ---: | ---: | --- |
| `lexer.gw` | 24 | 1 | 0 | `lexlib.gw` |
| `lexlib.gw` | 142 | 7 | 1 | — |
| `parser.gw` | 19 | 1 | 0 | `parselib.gw` |
| `parselib.gw` | 1359 | 37 | 2 | `lexlib.gw` |
| `checker.gw` | 1428 | 38 | 2 | `parselib.gw` |
| `emit.gw` | 459 | 15 | 1 | `parselib.gw` |
| **Total** | **3431** | **99** | **6** | **5** |

There is no single compiler driver. The bootstrappable units are four
entry points with their import closures: lexer (166 lines), parser
(1520), checker (2929), and emitter (1960). The emitter closure is the
bootstrap target; the checker is not wired into it.

## Constructs used

### Declarations

| Construct | Count | Notes |
| --- | ---: | --- |
| Function declarations | 99 | 12 expression-bodied, 6 with no explicit return type, 13 directly self-recursive |
| Record declarations | 6 | 36 fields total; `Token`, `Node`, `Parser`, `Checker`, `Loader`, `EmitCtx` |
| Imports | 5 | Relative `.gw` files only; no `std:`/`pkg:` imports |
| Enum, interface, trait, `extends`, `implements` | 0 | |
| Generics (declaration or explicit instantiation) | 0 | |
| `const`, `extern` (FFI) | 0 | |
| Methods, `self` | 0 | Records are plain data; behaviour is free functions |
| Default or rest parameters | 0 | |

### Statements

| Construct | Count | Notes |
| --- | ---: | --- |
| `let` | 518 | Only 58 annotated; 460 rely on inference |
| Assignment | 375 | Targets: variable 275, record field 76, index 24. Operators: `=` 251, `+=` 117, `-=` 7; `+=` is used on strings as well as ints |
| `if` | 627 | 73 of them `else if` links |
| `while` | 60 | |
| `for` | 90 | 89 iterate an array value, 1 iterates `range(...)`; no `for` pair form |
| `return` | 392 | |
| Expression statement | 355 | |
| `break` / `continue` | 17 / 4 | |
| `match`/`case`, `try`/`catch`/`throw`/`finally`, `provide` | 0 | |
| Destructuring `let`, `if let`, `if ok` | 0 | |

### Expressions

| Construct | Count | Notes |
| --- | ---: | --- |
| Variable | 3775 | |
| String literal | 1976 | Includes the large name/signature tables |
| Integer literal | 710 | |
| Boolean literal | 67 | |
| Float literal | 1 | In the parser's float-text handling |
| Call | 1708 | 1216 to corpus functions, 492 to builtins |
| Record field access | 755 | Most-read fields: `kids` 173, `kind` 154, `text` 135, `i` 55 |
| Index | 263 | Target is a field 154, a variable 106, a call 3 |
| Binary operation | 1754 | See operator table below |
| Unary operation | 87 | All `!`; no unary minus anywhere |
| Ternary (`choose`) | 51 | |
| Array literal | 61 | 46 empty; the largest has 234 elements (the builtin name table) |
| Map literal | 15 | All 15 empty |
| Record literal | 8 | One per record type, plus a second `Parser` and `EmitCtx` |
| Slice `x[a:b]` | 17 | On `bytes` values in the lexer/parser |
| Method call, closure/lambda, call-expression | 0 | No first-class functions at all |
| Template string / interpolation | 0 | String building is `+` concatenation |
| Comprehension, reduce, tuple, spread | 0 | |
| Optional field `?.`, coalesce `??`, pipe `\|>` | 0 | |
| `none`, `ok(...)`, `err(...)` | 0 | No optional or result values |
| `spawn`, `async`, `await`, `move`, `borrow` | 0 | |

### Operators

| Operator | Count | | Operator | Count |
| --- | ---: | --- | --- | ---: |
| `==` | 586 | | `>` | 34 |
| `+` | 481 | | `<=` | 19 |
| `&&` | 215 | | `in` | 13 |
| `\|\|` | 194 | | `/` | 1 |
| `!=` | 70 | | `*` | 1 |
| `<` | 58 | | `%`, bitwise, shifts, `??`, `\|>` | 0 |
| `-` | 47 | | | |
| `>=` | 35 | | | |

At least 308 of the `+` sites and 551 of the `==`/`!=` sites have a
string literal as a direct operand, so string concatenation and string
equality are load-bearing, not incidental. `in` is array membership
(`word in words`).

### Types in annotations

| Type | Count | | Type | Count |
| --- | ---: | --- | --- | ---: |
| `str` | 179 | | `Node` | 64 |
| Array `[T]` | 65 | | `Parser` | 28 |
| `bool` | 33 | | `Checker` | 17 |
| Map `{str: T}` | 23 | | `EmitCtx` | 9 |
| `int` | 22 | | `Token` | 7 |
| `void` | 10 | | `Loader` | 2 |
| `float` | 1 | | | |
| Optional `T?`, result `T!`, tuple, `fn(...)` type, `ptr`, generic instantiation | 0 | | | |

Element and value types actually instantiated: arrays of `str`,
`Node`, `Token`, and `bool`; maps `{str: str}` and `{str: bool}`.
`bytes` never appears as an annotation, but `bytes(...)` values are
indexed and sliced, so a byte-array value type exists at runtime.
Return types are mostly `str` (32), `bool` (25), and `Node` (15);
parameter types are mostly `str` (59) and the record types.

In short, the self-hosted compiler is written in a narrow, plain
subset: free functions over six data records, arrays and string-keyed
maps, strings, ints, and bools. Everything else the language offers —
enums, generics, closures, optional/result, match, exceptions, async,
FFI, inheritance, interpolation, pipes — is unused by it.

## Builtins used

32 distinct builtins at 492 call sites (29% of all calls), out of the
234 names the checker knows. The other 202 builtins are not needed
for bootstrapping.

| Builtin | Sites | | Builtin | Sites |
| --- | ---: | --- | --- | ---: |
| `len` | 135 | | `exit` | 6 |
| `append` | 65 | | `slice` | 4 |
| `substr` | 48 | | `args` | 4 |
| `str` | 33 | | `read_file` | 4 |
| `map_has` | 33 | | `path_join` | 4 |
| `starts_with` | 31 | | `map_del` | 3 |
| `join` | 22 | | `path_dirname` | 3 |
| `split` | 21 | | `is_file` | 3 |
| `index_of` | 20 | | `int` | 2 |
| `print` | 12 | | `write_str` | 2 |
| `replace` | 9 | | `concat` | 2 |
| `bytes` | 8 | | `path_basename` | 2 |
| `ends_with` | 8 | | `path_clean` | 2 |
| `range`, `float`, `repeat`, `array_index`, `cwd`, `path_is_absolute` | 1 each | | | |

Grouped: string handling (`substr`, `starts_with`, `ends_with`,
`join`, `split`, `index_of`, `replace`, `repeat`) 160 sites; array
handling (`len` shared with strings/maps, `append`, `slice`,
`concat`, `array_index`, `range`) 73 plus most of `len`; maps
(`map_has`, `map_del`) 36; conversion (`str`, `int`, `float`,
`bytes`) 44; process and file access (`print`, `exit`, `args`,
`read_file`, `write_str`, `is_file`, `cwd`, and the `path_*` family)
44. `print` is always called with exactly one argument. No map
iteration, `map_keys`, `map_values`, or `map_get` is used; maps are
read and written by index and probed with `map_has`.

## Emitter gaps, in blocking order

The current emitter (`emit.gw`) covers functions over `int`, `bool`,
`str`, and `str?`, with `let`, plain assignment, `if`/`while`,
`for` over `range(...)`, `return`, `break`/`continue`, binary/unary
operators, ternary, calls, and one-argument `print`. Notably, its
newest work — `str?`, `none`, `??`, `is_none` — is used zero times by
the corpus, while the data structures the corpus is built on are not
supported at all. Running the emitter on any of the six sources today
fails immediately: every entry point stops at its `import`
declaration, and `lexlib.gw` stops at its `record` declaration.

1. **Multi-file compilation and entry point.** 5 imports; the emitter
   reads one file and rejects `import` outright. It also synthesises
   its own C `main` while emitting a user `fn main` under the same
   name, so even a single-file program with a `main` function cannot
   link as-is. The checker's import loader has no counterpart here.
2. **Records.** 6 declarations (36 fields), 8 literals, 755 field
   reads, 76 field assignments. Records must have reference
   semantics: `Parser` and `Checker` state is mutated through
   parameters (`p.i += 1`, `c.env_names = append(...)`), and `Node`
   is recursive through `kids: [Node]`. Without records nothing past
   the lexer entry point compiles.
3. **Arrays.** 65 array-type annotations, 61 literals (46 empty),
   263 index expressions, 89 of 90 `for` loops iterate an array,
   `append` at 65 sites and `len` at 135. Element types needed:
   `str`, `Node`, `Token`, `bool`, plus byte arrays from `bytes(...)`.
   The emitter's only loop form, `for` over `range(...)`, matches
   exactly 1 of the 90 loops.
4. **Maps.** 23 map-type annotations, 15 (empty) literals, index
   read/write, `map_has` 33 and `map_del` 3. Only `{str: str}` and
   `{str: bool}` occur, and maps are never iterated, which keeps the
   required runtime small.
5. **Builtin runtime.** 32 builtins at 492 sites (table above). The
   emitter currently passes unknown call names through verbatim, so
   each one becomes an undefined C function; only `print` and the
   unused `is_none` are special-cased. String builtins are the bulk,
   followed by the `path_*`/file group the checker needs.
6. **Type tracking beyond `str`/`str?`/`bool`.** 460 of 518 `let`s
   are unannotated, and parameters/returns carry record, array, map,
   `float`, and `void` types the emitter's kind tracker cannot
   represent (it defaults unknown values to `int`). String `+`/`==`,
   the `in` operator (13 sites), and correct `print` formatting all
   depend on knowing operand types. The checker already computes
   types but the emitter does not consume them.
7. **Assignment targets and compound assignment.** 76 field and 24
   index assignments (the emitter only handles plain variables), and
   `+=` on strings. Slice expressions (17) and `bytes` indexing
   belong to the same step, since the lexer is built on them.
8. **Prototypes and scoping.** 47 call sites call a function defined
   later in the same file (33 of them to `parse_expr`), and 13
   functions are self-recursive, so C prototypes for every function
   are required. 14 functions redeclare a `let` name in separate
   blocks (36 names), so the emitter's flat per-function variable
   tracking needs block scoping or renaming.
9. **`float`.** One function (`parse_float_text`) returns `float`,
   with one `float(...)` call and one float literal. Small, but it
   blocks linking the parser closure, and the emitter rejects the
   type outright.
10. **Memory management.** String concatenation (481 `+` sites),
    `append`, and record allocation are constant; nothing is ever
    freed. An arena or deliberate leaking is enough for a
    short-lived compiler process — a tracing GC is not on the
    critical path for a first bootstrap, only for parity with the
    native runtime on large inputs.

## What is not needed for bootstrapping

Emitter support for enums, generics, closures and first-class
functions, optional/result types, `match`, exceptions, async/spawn,
FFI/`extern`, inheritance/interfaces/traits, template strings, pipes,
comprehensions, tuples, spread/rest/default parameters, destructuring,
and effects can all wait: the corpus uses each of them zero times.
The bootstrap subset is records, arrays, string-keyed maps, strings,
ints, bools, one float function, and the 32 builtins above.
