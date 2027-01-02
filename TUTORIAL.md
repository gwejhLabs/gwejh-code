# Gwejh Code 0.11 tutorial — from zero to a project

A step-by-step tutorial for first-time Gwejh Code users. Work
through the chapters in order; each one has code you can run right
away and the output you should see. For a quick memorization guide
see `LEARN.id.md` (Indonesian), for the full list of built-in
functions see `STDLIB.md`, and for the Indonesian version of this
tutorial see `TUTORIAL.id.md`.

Gwejh Code is a statically typed language with the `.gw` extension
for **Linux x86-64**. A single `gw` binary is all you need: no
Rust, GCC, Python, or VM for the basic commands.

## 1. Your first program

The Gwejh Code folder ships a ready-to-use `./gw`. Check it, then
try snippets without creating a file:

```sh
./gw --version
./gw eval '1 + 2'        # 3
./gw eval 'sum(x * x for x in range(1, 5))'   # 30
```

Create `hello.gw`:

```gw
print("hello world")
print(2 + 3)
```

Run it, check it without running, and build an executable:

```sh
./gw run hello.gw        # hello world / 5
./gw check hello.gw      # silent + exit code 0 when correct
./gw build hello.gw -o hello
./hello
```

`gw build` produces one static executable: copy just that file to
another Linux x86-64 machine and it runs. Other commands used in
this tutorial: `gw test` (tests), `gw fmt` (formatting),
`gw guide` (a runnable syntax summary), and
`gw run file.gw -- arguments` (program arguments).

Note: `gw run` and `gw eval` compile and execute real code on your
machine. This is **not a sandbox** — only run code you trust.

## 2. Variables and types

`let` creates a variable, `=` changes it. The type is inferred
from the first value and cannot change later.

```gw
let name = "Rina"      // str
let age = 20             // int (64-bit)
let temp = 36.5          // float (64-bit)
let passed = true        // bool
age += 1
print(name, age, temp, passed)   // Rina 21 36.5 true
print("hello ${name}, age ${age}")   // string interpolation
```

Rules that often surprise people:

- `int` and `float` never mix automatically: `1 + 2.5` is rejected
  at `check` time. Convert first: `float(1) + 2.5` or `int(2.5)`.
- Integer division truncates toward zero: `7 / 2` is `3`,
  `-7 / 2` is `-3`. The remainder operator is `%`.
- `+` also concatenates two strings: `"Rp" + str(5000)`.
- `const` declares a fixed global: `const limit = 10`. The value
  is an `int`/`float`/`bool`/`str` literal (or another const),
  inlined by the compiler, and cannot be reassigned.
- Semicolons are optional. Comments use `//`.

Full operator set: `+ - * / %`, comparisons `== != < <= > >=`,
logic `&& || !`, and bitwise `& | ^ ~ << >>` for `int`
(hex literals `0xff` and octal `0o600` work too).

## 3. Choices: `if`, ternary, `match`

```gw
fn grade(score: int) = score >= 90 ? "A" : score >= 75 ? "B" : "C"

let stock = 3
if stock == 0 {
    print("empty")
} else if stock < 5 {
    print("low")
} else {
    print("ok")
}
print(grade(80))         // B
```

The ternary `condition ? value_if_true : value_if_false` is `if`
as an expression. The unchosen branch never runs, just like `&&`
and `||` short-circuit.

For a fixed set of named choices, use `enum` + `match` (no
fallthrough, no `break` needed):

```gw
enum Status { Pending, Done, Failed }

let s = Status.Done
match s {
    case Status.Done { print("finished") }
    else { print("not finished") }
}
print(s)                 // Status.Done
```

A case is normally an equality test against the subject, and
the subject may be any comparable value: `case 41` and
`case none` against an `int?`, `case ok(7)` against an `int!`.
A case of the form `some(v)`, `ok(v)`, or `err(e)` instead
binds the payload to that name for the case body (use `_` to
discard it):

```gw
let maybe: int? = 41
match maybe {
    case some(v) { print(v + 1) }   // 42
    case none { print("empty") }
}
```

A `match` must be exhaustive: it has to cover every value the
subject can take, or end in an `else` arm with a body. Enum
subjects need a case per variant, `bool` needs `true` and
`false`, `T?` needs `some(v)` and `none`, and `T!` needs
`ok(v)` and `err(e)`. Any other subject (`int`, `str`, a
record, ...) always needs the `else` arm, because equality
cases cannot cover every value. A variable or `const` case
never counts as coverage — it compares against one runtime
value. The checker names what is missing:
`match is not exhaustive: missing Status.Failed; ...` (E211).
An exhaustive match whose arms all `return` returns on every
path, so a function ending in one needs no trailing `return`.

## 4. Loops

```gw
let xs = [3, -1, 5]
let total = 0
for x in xs {
    if x > 0 { total += x }
}
print(total)             // 8

for i in range(3) { print(i) }        // 0, 1, 2 (end excluded)
for i, x in ["a", "b"] { print(i, x) } // index + value

let n = 0
while true {
    n += 1
    if n == 2 { continue }
    if n > 3 { break }
    print("loop", n)     // loop 1, loop 3
}
```

Compact reductions over numeric arrays:

```gw
let txns = [50, -20, 10]
print(sum(txns))                         // 40
print(sum(x for x in txns if x > 0))     // 60
print(min(txns), max(txns))              // -20 50
print(cumsum(txns))                      // [50, 30, 40]
```

## 5. Functions

Parameters must be typed; the return type is inferred except for
recursive functions.

```gw
fn pay(price, qty, discount: int) = price * qty - discount
fn factorial(n: int) -> int = n < 2 ? 1 : n * factorial(n - 1)

fn greet(name: str, hello: str = "hi") = hello + " " + name
fn total(...nums: int) -> int = sum(nums)

print(pay(12000, 3, 5000))     // 31000
print(factorial(5))            // 120
print(greet("Rina"))         // hi Rina
print(total(1, 2, 3))          // 6
print(total(...[4, 5]))        // 9, spread an array into rest
print("  rina " |> trim() |> upper())   // RINA, pipe into first argument
```

The block form uses an explicit `return`. A program is either
top-level statements or a `fn main() { ... }` — pick one.
Functions are values too, and lambdas do not capture outer
variables (state travels in a record, chapter 7):

```gw
fn double(x: int) -> int = x * 2
let cb: fn(int) -> int = double
let inc = fn(x: int) -> int = x + 1
print(cb(21), inc(41))   // 42 42
```

## 6. Arrays and maps

Arrays are homogeneous `[T]`, zero-indexed, and immutable in place
(`xs[0] = 1` is rejected). `append` returns a new array.

```gw
let xs = [3, 1, 2]
print(xs[0], len(xs))            // 3 3
print(append(xs, 9))             // [3, 1, 2, 9], xs stays [3, 1, 2]
print(sort(xs), reverse(xs))     // [1, 2, 3] [2, 1, 3]
print([x * 2 for x in xs if x > 1])  // [6, 4] comprehension
print(2 in xs, xs[1:])           // true [1, 2]
let empty: [int] = []            // an empty array needs a type annotation
```

A map is a dictionary from `str` keys to values of one type,
insertion order is preserved, and maps are shared references
(aliases see each other's changes):

```gw
let attrs = {"id": "abc"}
attrs["from"] = "628@s.whatsapp.net"
print(map_get(attrs, "x", "-"))  // - (fallback when the key is absent)
print(map_has(attrs, "id"))      // true
for k in attrs { print(k + "=" + attrs[k]) }
print(map_keys(attrs), len(attrs))
```

Reading a missing key (`attrs["x"]`) aborts the program with a
located `R009` error; use `map_get`/`map_has` when the key might
not exist. An empty map needs an annotation: `let m: {str: int} = {}`.

Tuples and destructuring for paired values:

```gw
let pair = (1, "one")
let (num, word) = pair
let [a, b] = [10, 20]
print(num, word, a + b)  // 1 one 30
```

## 7. Records and methods

A record is a named data shape. Fields without a default are
required; fields with a default may be omitted. Methods use
`self`; there is no `class` and no inheritance — nest records
inside records instead (composition).

```gw
record User {
    name: str,
    age: int = 0,
    fn greet(prefix: str = "hi") -> str = prefix + " " + self.name
    fn adult() -> bool = self.age >= 18
}

let u = User{name: "Rina", age: 20}
print(u.greet())         // hi Rina
print(u.adult())         // true
u.age += 1
let {name, age} = u
print(name, age)         // Rina 21
```

Records are shared references like maps. They may be recursive
through arrays/maps, the pattern for nested data:

```gw
record Node { tag: str, attrs: {str: str}, kids: [Node] }
let node = Node{tag: "iq", attrs: {"id": "abc"}, kids: []}
node.kids = append(node.kids, Node{tag: "pair", attrs: {}, kids: []})
print(node.kids[0].tag)  // pair
```

## 8. Values that may be absent / may fail

Two official patterns; there are no exceptions:

- `T?` optional: either a `T` or `none`.
- `T!` result: either `ok(value)` or `err("message")`.

```gw
let maybe: int? = none
print(maybe ?? 42)               // 42

record User { name: str }
let user: User? = User{name: "Rina"}
print(user?.name ?? "-")         // Rina, ?. is safe on none
if let name = user?.name { print(name) }

fn parse_age(text: str) -> int! {
    let n = parse_int_try(text)
    if len(n) == 0 { return err("not a number: " + text) }
    return ok(n[0])
}
if ok age = parse_age("33") { print(age) } else { print("failed") }
print(parse_age("x"))            // err(not a number: x)
```

Inside a `-> T!` function, `try expr` propagates errors
automatically. A third pattern shows up across the stdlib: `[T]`
with one element on success and empty on failure — `parse_int_try`
above, `json_parse`, `base64_decode`, the `_try` decrypt
functions, and compression. Always check `len(...) == 0` before
taking `[0]`.

## 9. Text, regex, JSON

```gw
print(split("a,b,c", ","))       // [a, b, c]
print(join(["a", "b"], "-"))     // a-b
print(trim("  hello  "), upper("hello"), replace("aaa", "a", "b"))
print(contains("hello", "ell"), substr("hello world", 6, 11))  // true world
print("hello"[0], "hello"[1:3])  // h el
print(len("héllo"))              // 5, len on str counts code points
```

Regex is anti-ReDoS (no backtracking), so hostile patterns cannot
hang the program. An invalid pattern never aborts it either:

```gw
print(regex_find("^\\.([a-z]+) (.+)$", ".menu hello"))  // [.menu hello, menu, hello]
print(regex_match("^[0-9]+$", "12345"))                // true
print(regex_replace("[0-9]+", "a1b22", "#"))           // a#b#
print(regex_valid("(a+)+$"))                           // [] = valid
```

JSON comes in two levels: quick getters over JSON text, or a
`Json` document to build and walk:

```gw
print(json_get_str("{\"name\":\"Rina\"}", "name", "-"))  // Rina
let doc = json_parse("[1,2,3]")
if len(doc) > 0 { print(json_stringify(doc[0])) }          // [1,2,3]
print(json_stringify({"a": 1}))                            // {"a":1}
```

The full list of text/array/JSON/date/math/encoding functions is
in `STDLIB.md`.

## 10. Files, arguments, environment

```gw
print(args())                    // arguments after --
print(env_get("HOME", "-"))      // environment variable + fallback
print(write_file("notes.txt", "hello"))
print(read_file("notes.txt"))    // hello
print(exists("notes.txt"))       // true
```

`read_file` on a missing file aborts the program; check `exists`
first for optional files. For important data use an atomic write —
readers never see a half-written file, and the permission mode is
exact:

```gw
print(write_file_atomic("data.json", "{}", 0o600))
print(file_mode("data.json"))    // 384
```

`input()` reads one line from stdin. Run other programs without a
shell (no command injection):

```gw
let r = run_cmd(["echo", "hello"], 5000, 4096)
print(r[0], trim(r[1]))          // 0 hello
```

## 11. Modules and packages

Split larger programs across files: an imported file contains only
functions, records, enums, and consts — no top-level statements
and no `main`.

```gw
// stock.gw
fn stock_get(db: str, name: str) -> int = int(db_get(db, name, "0"))
```

```gw
// main.gw
import "stock.gw"
import "std:db"
fn main() { print(stock_get("/tmp/stock.json", "coffee")) }
```

Available built-in `std:` modules include: `std:queue` (FIFO
queue), `std:set` (string set), `std:http` (client and routed
server) / `std:https`, `std:db` (persistent JSON key-value
database), `std:task`, `std:sql` (SQLite with bound parameters),
`std:ui` (terminal tables/menus), `std:uuid`, `std:base32`,
`std:jsonpath`. The full list is in `STDLIB.md`; see
`examples/stdlib3.gw` and `examples/sqlite.gw`.

Local packages: `gw pkg init`, then `gw pkg add NAME PATH` copies
a folder of `.gw` files into `.gw-packages/NAME`, imported with
`import "pkg:NAME/file.gw"`. There is no public registry yet;
packages are local folders you control.

Check a module without an entry point with `gw check --lib stock.gw`.

## 12. Reading errors

`gw check` stops at the first error, one line, with a location:

```text
hello.gw:1:9 E213 cannot apply '+' to int and bool
```

The format is `file:line:column CODE message`. `E...` codes are
check-time errors (the program never ran), `R...` codes are
runtime errors (overflow, index out of bounds, missing map key,
integer division by zero, recursion too deep). For tools/AI there
is a JSON mode: `gw check hello.gw --json` yields `file`, `line`,
`column`, `code`, `message`.

A habit that saves you: run `gw check` before `gw run`, and for
outside input (network, files, users) use the non-aborting
variants — `parse_int_try`, `json_parse`, `*_decrypt_try`,
`zlib_decompress(data, cap)` with an explicit cap; even invalid
regex is safe.

## 13. Tests and formatting

```gw
// calc_test.gw
fn total(price, qty: int) = price * qty
assert_eq(total(12000, 3), 36000)
assert(total(0, 5) == 0, "free stays zero")
print("ok")
```

```sh
./gw test calc_test.gw     # ok calc_test.gw, failure = nonzero exit
./gw fmt calc_test.gw      # format in place
./gw fmt calc_test.gw --check   # check only, changes nothing
```

## 14. A whole project: the notes app

The second example project lives in `examples/notes-project/`
(the first is `examples/cashier-project/`). It has three `.gw` files:

- `notes.gw` — the module: a `Note` record with a `label()`
  method, atomic JSON load/save at mode `0600`,
  add/search/done/delete.
- `main.gw` — the entry point: reads `args()`, dispatches commands.
- `notes_test.gw` — tests for the module.

Run it:

```sh
./gw run examples/notes-project/main.gw -- add buy coffee
./gw run examples/notes-project/main.gw -- add learn Gwejh Code
./gw run examples/notes-project/main.gw -- list
# [ ] 1. buy coffee
# [ ] 2. learn Gwejh Code
./gw run examples/notes-project/main.gw -- search coffee
./gw run examples/notes-project/main.gw -- done 1
./gw run examples/notes-project/main.gw -- delete 2
./gw run examples/notes-project/main.gw -- list
# [x] 1. buy coffee
./gw test examples/notes-project/notes_test.gw
./gw build examples/notes-project/main.gw -o notes
./notes list
```

Data is stored in `notes.json` in the current folder; override
with `NOTES_DB=/tmp/notes.json`. Read `notes.gw` slowly: the
pattern `json_parse` → check `len == 0` → `json_at`/`json_get` →
`json_as_*_or`, and in reverse `json_array`/`json_object` →
`json_set`/`json_push` → `json_stringify` → `write_file_atomic`,
is the standard way to persist structured data in Gwejh Code.

Follow-up exercises for this project:

1. Add a `list done` command showing only finished notes (use a
   comprehension with a filter).
2. Add a `created: int` field holding `wall_ms()` and display it
   with `format_wib`.
3. Replace the manual JSON storage with `std:db` and compare which
   is more compact for this case.

## 15. Where to go next

- `LEARN.id.md` — the full memorization guide, including FFI
  `extern`, the TCP event loop, crypto, zlib/gzip, and the arena.
- `STDLIB.md` — per-function reference for every builtin and
  `std:` module.
- `examples/` — `foundations.gw` (0.8 feature tour), `cashier.gw`,
  `stock.gw`, `student-grades.gw`, `voucher.gw`, `schedule.gw`,
  `recap.gw`, `ffi-sdl.gw`, `cashier-project/`, `notes-project/`.
- `./gw guide` — a runnable syntax summary, handy to send to an AI
  that does not know the language yet (`--mini` for the short one).
- `selfhost/` — a lexer, parser, and checker subset written in
  Gwejh Code itself; `sh selfhost/check.sh` diffs them against the
  compiler. The checker follows relative `.gw` imports (cycles and
  missing files are errors; `std:`/`pkg:` are unsupported there).
  `./gw ast file.gw` prints the syntax tree.

Deliberately absent, so the language stays easy for humans and AI
to memorize: inheritance/classes (record composition is enough),
closure capture (state travels in records),
generics/interfaces/traits, async/threads (single-threaded event
loop + `fd_poll`), exceptions (use `T!`/`try`),
reflection/macros/operator overloading.
