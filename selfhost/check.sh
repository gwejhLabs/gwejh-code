#!/bin/sh
# Self-hosting parity against the Rust compiler:
# 1. lexer.gw on the fixture must match fixture-tokens.txt exactly,
#    and must tokenise itself and the repo examples.
# 2. parser.gw (AST text) must match `gw ast` byte for byte
#    on the fixture, all examples, the guide, game, and selfhost files.
# 3. checker.gw must agree with `gw check`: subset files pass,
#    error cases in selfhost/cases/ are rejected by both with the
#    same core message (first line of cases/<name>.txt), accepted
#    cases in selfhost/ok-cases/ pass both, and relative
#    multi-file imports are followed transitively; known std: and
#    pkg: from .gw-packages are accepted, cycles load once like
#    the Rust compiler, missing imports rejected. The std:
#    sources the checker and emitter share are proven
#    byte-identical to src/main.rs by check-std-table.sh.
set -eu
cd "$(dirname "$0")/.."

./gw run selfhost/lexer.gw -- selfhost/fixture.gw > /tmp/gw-lexer-out.txt
diff -u selfhost/fixture-tokens.txt /tmp/gw-lexer-out.txt
./gw run selfhost/lexer.gw -- selfhost/lexer.gw > /tmp/gw-lexer-self.txt
grep -q '^keyword:fn$' /tmp/gw-lexer-self.txt
for f in examples/*.gw; do ./gw run selfhost/lexer.gw -- "$f" > /dev/null; done
echo "selfhost lexer ok"

ast_files="selfhost/fixture.gw examples/*.gw examples/cashier-project/*.gw
examples/notes-project/*.gw guide.gw guide-mini.gw
selfhost/lexer.gw selfhost/lexlib.gw selfhost/parser.gw
selfhost/parselib.gw selfhost/std-dispatch.gw
selfhost/checker.gw selfhost/checker/*.gw
selfhost/emit.gw selfhost/emit/*.gw
selfhost/wasm.gw selfhost/wasm/*.gw selfhost/tools/*.gw
selfhost/driver.gw selfhost/bootstrap-src.gw selfhost/gwc.gw"
# game/ is local and gitignored: absent in a clean clone, so it is
# only included when the files actually exist.
for f in game/*.gw; do
    if [ -e "$f" ]; then ast_files="$ast_files $f"; fi
done
count=0
for f in $ast_files; do
    ./gw ast "$f" > /tmp/gw-ast-rust.txt
    ./gw run selfhost/parser.gw -- "$f" > /tmp/gw-ast-gw.txt
    if ! cmp -s /tmp/gw-ast-rust.txt /tmp/gw-ast-gw.txt; then
        echo "AST differs: $f" >&2
        diff -u /tmp/gw-ast-rust.txt /tmp/gw-ast-gw.txt | head -40 >&2
        exit 1
    fi
    count=$((count + 1))
done
./gw ast selfhost/fixture.gw > /tmp/gw-ast-fixture.txt
diff -u selfhost/fixture-ast.txt /tmp/gw-ast-fixture.txt
echo "selfhost parser ok ($count files match gw ast)"
sh selfhost/check-std-table.sh

# Broken files: both must reject (messages may differ in wording).
for bad in 'let x = ' 'fn f(x) {}' 'if true {' 'let s = "abc' 'print(1 +)'; do
    printf '%s\n' "$bad" > /tmp/gw-bad.gw
    if ./gw ast /tmp/gw-bad.gw > /dev/null 2>&1; then
        echo "gw ast must reject: $bad" >&2; exit 1
    fi
    if ./gw run selfhost/parser.gw -- /tmp/gw-bad.gw > /dev/null 2>&1; then
        echo "parser.gw must reject: $bad" >&2; exit 1
    fi
done
echo "selfhost parser rejects 5 broken files, same as gw ast"

# Parse diagnostics: checker.gw prints the Rust line exactly
# ("path:line:column CODE message", code-point columns), and
# a match guard is rejected, not looped on. The timeout turns
# a parser hang regression into a failure instead of a stall.
for bad in \
    'fn main() { match 1 { case 1 if true { print(1) } } }' \
    'enum E { 1 } fn main() { print(1) }' \
    'record P { } fn main() { print(1) }' \
    'fn main() { print(1 @ 2) }' \
    'print(1) fn main() { print(2) }' \
    'fn main() { let x = }' \
    'fn main() { print("x ${1 +} y") }' \
    'fn main() { print("x ${} y") }' \
    'fn main() { print("x ${1 @ 2} y") }' \
    'record Box[T] { v: T } fn main() { let p = Box[int]{v: 1, match: 2} print(1) }'
do
    printf '%s\n' "$bad" > /tmp/gw-bad.gw
    if ./gw check /tmp/gw-bad.gw > /tmp/gw-bad-rust.txt 2>&1; then
        echo "gw check must reject: $bad" >&2; exit 1
    fi
    if timeout 30 ./gw run selfhost/checker.gw -- /tmp/gw-bad.gw \
        > /tmp/gw-bad-gw.txt 2>&1; then
        echo "checker.gw must reject: $bad" >&2; exit 1
    fi
    if ! cmp -s /tmp/gw-bad-rust.txt /tmp/gw-bad-gw.txt; then
        echo "parse diagnostic differs: $bad" >&2
        diff -u /tmp/gw-bad-rust.txt /tmp/gw-bad-gw.txt >&2
        exit 1
    fi
done
echo "selfhost checker parse diagnostics match gw check exactly"

# Parser residuals against the Rust parser, differentially:
# template fragment errors keep the Rust fragment-relative
# position (the cases above), a generic record literal that
# fails partway falls back to a variable plus a map literal,
# and the nesting depth (48) limit rejects at the same token
# with the same diagnostic, while boundary cases just inside
# the limit still parse to the same AST. Flat chains (binary,
# field, pipe, ??) have no length limit in either parser: a
# long chain parses to the same AST and checks in both.
parse_diag_exact() {
    if ./gw check /tmp/gw-bad.gw > /tmp/gw-bad-rust.txt 2>&1; then
        echo "gw check must reject: $1" >&2; exit 1
    fi
    if timeout 30 ./gw run selfhost/checker.gw -- /tmp/gw-bad.gw \
        > /tmp/gw-bad-gw.txt 2>&1; then
        echo "checker.gw must reject: $1" >&2; exit 1
    fi
    if ! cmp -s /tmp/gw-bad-rust.txt /tmp/gw-bad-gw.txt; then
        echo "parse diagnostic differs: $1" >&2
        diff -u /tmp/gw-bad-rust.txt /tmp/gw-bad-gw.txt >&2
        exit 1
    fi
}
ast_exact() {
    ./gw ast /tmp/gw-bad.gw > /tmp/gw-ast-rust.txt
    timeout 30 ./gw run selfhost/parser.gw -- /tmp/gw-bad.gw \
        > /tmp/gw-ast-gw.txt
    if ! cmp -s /tmp/gw-ast-rust.txt /tmp/gw-ast-gw.txt; then
        echo "AST differs: $1" >&2
        diff -u /tmp/gw-ast-rust.txt /tmp/gw-ast-gw.txt | head -40 >&2
        exit 1
    fi
}
printf '%s\n' 'record Box[T] { v: T }' \
    'fn main() { let p = Box[int]{v: 1, "w": 2} print(1) }' \
    > /tmp/gw-bad.gw
ast_exact "generic record literal falls back to variable plus map"
if ./gw check /tmp/gw-bad.gw > /tmp/gw-bad-rust.txt 2>&1; then
    echo "gw check must reject generic record fallback" >&2; exit 1
fi
grep -qF "unknown variable 'Box'" /tmp/gw-bad-rust.txt
if timeout 30 ./gw run selfhost/checker.gw -- /tmp/gw-bad.gw \
    > /tmp/gw-bad-gw.txt 2>&1; then
    echo "checker.gw must reject generic record fallback" >&2; exit 1
fi
grep -qF "unknown variable 'Box'" /tmp/gw-bad-gw.txt
printf '%s\n' \
    'fn main() { print("${(fn(x: int) -> int = x + 1)(2)}") }' \
    > /tmp/gw-bad.gw
ast_exact "lambda inside a template fragment"
printf 'fn main() { print("${1 // hi\n + 2}") }\n' > /tmp/gw-bad.gw
ast_exact "comment inside a template fragment"
printf '%s\n' \
    'fn main() { print("a ${\"b ${1 + 2} c\"} d") }' \
    > /tmp/gw-bad.gw
ast_exact "nested template fragment"
deep=1; i=0
while [ $i -lt 60 ]; do deep="($deep)"; i=$((i + 1)); done
printf 'fn main() { print(%s) }\n' "$deep" > /tmp/gw-bad.gw
parse_diag_exact "parentheses nested past depth 48"
deep=1; i=0
while [ $i -lt 45 ]; do deep="($deep)"; i=$((i + 1)); done
printf 'fn main() { print(%s) }\n' "$deep" > /tmp/gw-bad.gw
ast_exact "parentheses nested at the depth boundary"
deep=""; close=""; i=0
while [ $i -lt 60 ]; do
    deep="${deep}if true { "; close="$close }"; i=$((i + 1))
done
printf 'fn main() { %sprint(1)%s }\n' "$deep" "$close" > /tmp/gw-bad.gw
parse_diag_exact "blocks nested past depth 48"
deep=""; close=""; i=0
while [ $i -lt 60 ]; do
    deep="${deep}["; close="$close]"; i=$((i + 1))
done
printf 'fn main() { let x: %sint%s = [] print(1) }\n' \
    "$deep" "$close" > /tmp/gw-bad.gw
parse_diag_exact "types nested past depth 48"
chain=1; i=0
while [ $i -lt 499 ]; do chain="$chain + 1"; i=$((i + 1)); done
printf 'fn main() { print(%s) }\n' "$chain" > /tmp/gw-bad.gw
ast_exact "long binary chain"
./gw check /tmp/gw-bad.gw > /dev/null
timeout 30 ./gw run selfhost/checker.gw -- /tmp/gw-bad.gw \
    > /dev/null
chain=a; i=0
while [ $i -lt 499 ]; do chain="$chain.b"; i=$((i + 1)); done
printf 'fn main() { print(%s) }\n' "$chain" > /tmp/gw-bad.gw
ast_exact "long field chain"
chain='0'; i=0
while [ $i -lt 499 ]; do chain="$chain |> inc"; i=$((i + 1)); done
printf 'fn inc(n: int) -> int = n + 1\nfn main() { print(%s) }\n' \
    "$chain" > /tmp/gw-bad.gw
ast_exact "long pipe chain"
./gw check /tmp/gw-bad.gw > /dev/null
timeout 30 ./gw run selfhost/checker.gw -- /tmp/gw-bad.gw \
    > /dev/null
chain='x'; i=0
while [ $i -lt 499 ]; do chain="$chain ?? x"; i=$((i + 1)); done
printf 'fn main() { let x: int? = none print(%s ?? 7) }\n' \
    "$chain" > /tmp/gw-bad.gw
ast_exact "long coalesce chain"
./gw check /tmp/gw-bad.gw > /dev/null
timeout 30 ./gw run selfhost/checker.gw -- /tmp/gw-bad.gw \
    > /dev/null
echo "selfhost parser residuals match gw ast/check"

# Checker diagnostics: type, import, and std: collision
# rejections print the Rust line exactly
# ("path:line:column CODE message"), naming the file the
# error came from, and non-ASCII input follows the Rust
# lexer (Unicode whitespace separates tokens, other
# non-ASCII characters are named whole in E_LEX).
diag_exact() { parse_diag_exact "$1"; }
printf 'fn main() {\n    print(nope)\n}\n' > /tmp/gw-bad.gw
diag_exact "unknown variable position and code"
printf '%s\n' 'fn main() { print(box[int]{v: 1}) }' > /tmp/gw-bad.gw
diag_exact "unknown generic record named as written"
printf 'fn main() { print("\303\251\360\237\215\214", nope) }\n' \
    > /tmp/gw-bad.gw
diag_exact "column counts code points after non-ASCII"
printf 'fn main() { print(\360\237\215\214) }\n' > /tmp/gw-bad.gw
diag_exact "non-ASCII character named whole"
printf 'fn main() { print("a\\\303\251b") }\n' > /tmp/gw-bad.gw
diag_exact "non-ASCII unknown escape named whole"
printf 'import "std:nope"\nfn main() { print(1) }\n' > /tmp/gw-bad.gw
diag_exact "unknown std module with the available list"
printf 'import "missing.gw"\nfn main() { print(1) }\n' > /tmp/gw-bad.gw
diag_exact "missing import at the import statement"
printf 'import "std:queue"\nfn queue_new() -> int = 1\nfn main() { print(1) }\n' \
    > /tmp/gw-bad.gw
diag_exact "std function collision at the std declaration"
printf 'import "std:sql"\nextern "sqlite3" fn sqlite3_open(filename: str, db: ptr) -> int\nfn main() { print(1) }\n' \
    > /tmp/gw-bad.gw
diag_exact "std extern collision at the std declaration"
printf 'fn main() { print(\377) }\n' > /tmp/gw-bad.gw
diag_exact "invalid UTF-8 is E_IO, not a lex error"
rm -rf /tmp/gw-diag-lib
mkdir -p /tmp/gw-diag-lib
printf 'fn broken(a: int) -> int = a + "x"\n' > /tmp/gw-diag-lib/broken.gw
printf 'import "gw-diag-lib/broken.gw"\nfn main() { print(broken(1)) }\n' \
    > /tmp/gw-bad.gw
diag_exact "type error in an imported file names that file"
printf 'fn main() { print(select_recv()) }\n' > /tmp/gw-bad.gw
diag_exact "select_recv arity is E207 in both checkers"
printf 'fn main() { let select_recv = 1\n print(select_recv(1, 0)) }\n' > /tmp/gw-bad.gw
diag_exact "shadowed select_recv non-function is E206 in both checkers"
printf 'fn main() { let x: int? = some("hi")\n print(x) }\n' > /tmp/gw-bad.gw
diag_exact "some value type error matches exactly"
printf 'record Counter { n: int }\nfn main() { let counter = Counter{n: 1}\n let job = true ? fn() -> int { counter.n = 2\n return counter.n } : fn() -> int = 0\n print(await spawn(job)) }\n' > /tmp/gw-bad.gw
diag_exact "spawn ternary writing branch is E233 in both checkers"
printf 'fn main() {\302\240print(1)\343\200\200print(2)\013print(3)\014}\n' \
    > /tmp/gw-bad.gw
./gw check /tmp/gw-bad.gw
./gw run selfhost/checker.gw -- /tmp/gw-bad.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
./gw run selfhost/lexer.gw -- /tmp/gw-bad.gw > /tmp/gw-lexer-out.txt
grep -qx 'ident:print' /tmp/gw-lexer-out.txt
printf '\357\273\277fn main() { print(1) }\n' > /tmp/gw-bad.gw
./gw check /tmp/gw-bad.gw
./gw run selfhost/checker.gw -- /tmp/gw-bad.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
./gw run selfhost/parser.gw -- /tmp/gw-bad.gw > /tmp/gw-ast-gw.txt
grep -qx '  fn main' /tmp/gw-ast-gw.txt
printf '\357\273\277\357\273\277fn main() { print(1) }\n' > /tmp/gw-bad.gw
./gw check /tmp/gw-bad.gw
./gw run selfhost/checker.gw -- /tmp/gw-bad.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
echo "selfhost checker diagnostics match gw check exactly"

# Checker subset: all examples, the guide, example projects, and
# entry-level selfhost files (including checker.gw checking itself)
# must pass both; relative imports are followed (multi-file cases
# below). Imported library files (examples/*-project/stock.gw,
# notes.gw, lexlib/parselib.gw) do not stand alone under
# `gw check`, so they are not in this list.
check_files="selfhost/fixture.gw examples/async.gw examples/closure.gw
examples/effects.gw examples/exceptions.gw examples/ffi-sdl.gw
examples/ffi.gw examples/foundations.gw examples/gc.gw
examples/generics.gw examples/https.gw examples/inheritance.gw
examples/nested-maps.gw
examples/schedule.gw examples/scheduler.gw examples/cashier.gw examples/student-grades.gw
examples/ownership.gw examples/recap.gw examples/sqlite.gw
examples/stdlib.gw examples/stdlib2.gw examples/stdlib3.gw
examples/stdlib4.gw examples/stdlib5.gw examples/stdlib6.gw
examples/stdlib7.gw examples/stdlib8.gw examples/stdlib9.gw examples/stdlib10.gw
examples/stdlib11.gw examples/stdlib12.gw examples/stdlib13.gw examples/stdlib14.gw
examples/stock.gw
examples/voucher.gw examples/wasm.gw examples/wasm2.gw
examples/wasm3.gw examples/wasm4.gw examples/wasm5.gw
examples/wasm6.gw examples/wasm7.gw examples/wasm8.gw
examples/wasm9.gw examples/wasm10.gw examples/wasm11.gw
examples/wasm12.gw examples/async-bool-void.gw
examples/optional-record.gw guide.gw guide-mini.gw
selfhost/emit-cases/01-array-int.gw
selfhost/emit-cases/13-record-array.gw
selfhost/emit-cases/14-map-nested-record.gw
selfhost/emit-cases/24-async-spawn.gw
selfhost/emit-cases/25-async-channel.gw
selfhost/emit-cases/27-ffi-record.gw
selfhost/emit-cases/29-std-import.gw
selfhost/emit-cases/33-async-bool-void.gw
selfhost/emit-cases/37-inferred-return.gw
selfhost/emit-cases/import/main.gw
examples/cashier-project/main.gw examples/notes-project/main.gw
examples/notes-project/notes_test.gw selfhost/lexer.gw
selfhost/parser.gw selfhost/emit.gw selfhost/checker.gw
selfhost/wasm.gw
selfhost/driver.gw selfhost/bootstrap-src.gw selfhost/gwc.gw"
count=0
for f in $check_files; do
    ./gw check "$f"
    ./gw run selfhost/checker.gw -- "$f" > /tmp/gw-check-out.txt
    grep -qx 'ok' /tmp/gw-check-out.txt
    count=$((count + 1))
done
for f in selfhost/cases/*.gw; do
    want=$(cat "${f%.gw}.txt")
    if ./gw check "$f" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check must reject $f" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "$f" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw must reject $f" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

for f in selfhost/ok-cases/*.gw; do
    ./gw check "$f"
    ./gw run selfhost/checker.gw -- "$f" > /tmp/gw-check-out.txt
    grep -qx 'ok' /tmp/gw-check-out.txt
    count=$((count + 1))
done

# Strict effects: both checkers under --strict-effects must
# agree; a .txt holding exactly "ok" means both accept,
# otherwise both reject with that core message.
for f in selfhost/strict-cases/*.gw; do
    want=$(cat "${f%.gw}.txt")
    if [ "$want" = "ok" ]; then
        ./gw check --strict-effects "$f"
        ./gw run selfhost/checker.gw -- --strict-effects "$f" > /tmp/gw-check-out.txt
        grep -qx 'ok' /tmp/gw-check-out.txt
    else
        if ./gw check --strict-effects "$f" > /tmp/gw-check-rust.txt 2>&1; then
            echo "gw check --strict-effects must reject $f" >&2; exit 1
        fi
        grep -qF "$want" /tmp/gw-check-rust.txt
        if ./gw run selfhost/checker.gw -- --strict-effects "$f" > /tmp/gw-check-gw.txt 2>&1; then
            echo "checker.gw --strict-effects must reject $f" >&2; exit 1
        fi
        grep -qF "$want" /tmp/gw-check-gw.txt
    fi
    count=$((count + 1))
done

# Relative imports: transitive, relative to the importer (lib/middle
# imports base from its own folder), function/const/record/enum
# declarations merged, a file reached two ways loads once.
rm -rf /tmp/gw-check-import
mkdir -p /tmp/gw-check-import/lib
cat > /tmp/gw-check-import/lib/base.gw <<'EOF'
const LIMIT: int = 10
record Point { x: int, y: int }
enum Color { Red, Blue }
fn quantity(t: Point) -> int = t.x + t.y
EOF
cat > /tmp/gw-check-import/lib/middle.gw <<'EOF'
import "base.gw"
fn total(t: Point) -> int = quantity(t) + LIMIT
fn color() -> Color = Color.Red
EOF
cat > /tmp/gw-check-import/main.gw <<'EOF'
import "lib/middle.gw"
import "lib/base.gw"
let t = Point{x: 1, y: 2}
print(total(t), color())
EOF
./gw check /tmp/gw-check-import/main.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/main.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))

# Import cycles load each file once and are accepted, matching
# the Rust compiler (cross-file mutual recursion included).
printf 'import "b.gw"\nfn fa() -> int = fb()\nprint(fa())\n' > /tmp/gw-check-import/a.gw
printf 'import "a.gw"\nfn fb() -> int = 1\n' > /tmp/gw-check-import/b.gw
./gw check /tmp/gw-check-import/a.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/a.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))

# Missing imports are rejected by both with the same core message.
printf 'import "missing.gw"\nprint(1)\n' > /tmp/gw-check-import/missing-main.gw
if ./gw check /tmp/gw-check-import/missing-main.gw > /tmp/gw-check-rust.txt 2>&1; then
    echo "gw check must reject missing import" >&2; exit 1
fi
grep -qF "cannot import 'missing.gw'" /tmp/gw-check-rust.txt
if ./gw run selfhost/checker.gw -- /tmp/gw-check-import/missing-main.gw > /tmp/gw-check-gw.txt 2>&1; then
    echo "checker.gw must reject missing import" >&2; exit 1
fi
grep -qF "cannot import 'missing.gw'" /tmp/gw-check-gw.txt
count=$((count + 1))

# Type errors in imported files are rejected by both, same core message.
printf 'fn broken(a: int) -> int = a + "x"\n' > /tmp/gw-check-import/lib/broken.gw
printf 'import "lib/broken.gw"\nprint(broken(1))\n' > /tmp/gw-check-import/broken-main.gw
if ./gw check /tmp/gw-check-import/broken-main.gw > /tmp/gw-check-rust.txt 2>&1; then
    echo "gw check must reject type error in imported file" >&2; exit 1
fi
grep -qF "cannot apply '+' to int and str" /tmp/gw-check-rust.txt
if ./gw run selfhost/checker.gw -- /tmp/gw-check-import/broken-main.gw > /tmp/gw-check-gw.txt 2>&1; then
    echo "checker.gw must reject type error in imported file" >&2; exit 1
fi
grep -qF "cannot apply '+' to int and str" /tmp/gw-check-gw.txt
count=$((count + 1))

# Assignment to an imported const is rejected by both, same core
# message (LIMIT from lib/base.gw above).
printf 'import "lib/base.gw"\nLIMIT = 11\nprint(LIMIT)\n' > /tmp/gw-check-import/const-main.gw
if ./gw check /tmp/gw-check-import/const-main.gw > /tmp/gw-check-rust.txt 2>&1; then
    echo "gw check must reject assignment to imported const" >&2; exit 1
fi
grep -qF "cannot assign to const 'LIMIT'" /tmp/gw-check-rust.txt
if ./gw run selfhost/checker.gw -- /tmp/gw-check-import/const-main.gw > /tmp/gw-check-gw.txt 2>&1; then
    echo "checker.gw must reject assignment to imported const" >&2; exit 1
fi
grep -qF "cannot assign to const 'LIMIT'" /tmp/gw-check-gw.txt
count=$((count + 1))

# Known std: imports are accepted (std functions registered
# from the inline sources), unknown modules rejected by both.
printf 'import "std:queue"\nlet q = queue_new()\nprint(q.size())\n' > /tmp/gw-check-import/std-main.gw
./gw check /tmp/gw-check-import/std-main.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std-main.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "std:nope"\nprint(1)\n' > /tmp/gw-check-import/std-bad.gw
if ./gw check /tmp/gw-check-import/std-bad.gw > /tmp/gw-check-rust.txt 2>&1; then
    echo "gw check must reject std:nope" >&2; exit 1
fi
grep -qF "unknown std module 'std:nope'" /tmp/gw-check-rust.txt
if ./gw run selfhost/checker.gw -- /tmp/gw-check-import/std-bad.gw > /tmp/gw-check-gw.txt 2>&1; then
    echo "checker.gw must reject std:nope" >&2; exit 1
fi
grep -qF "unknown std module 'std:nope'" /tmp/gw-check-gw.txt
count=$((count + 1))

# pkg: imports are followed from .gw-packages upward like the
# compiler; missing packages are rejected by both.
mkdir -p /tmp/gw-check-import/.gw-packages/demo
printf 'fn demo_val() -> int = 42\n' > /tmp/gw-check-import/.gw-packages/demo/lib.gw
printf 'import "pkg:demo/lib.gw"\nprint(demo_val())\n' > /tmp/gw-check-import/pkg-main.gw
./gw check /tmp/gw-check-import/pkg-main.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/pkg-main.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "pkg:missing/lib.gw"\nprint(1)\n' > /tmp/gw-check-import/pkg-bad.gw
if ./gw check /tmp/gw-check-import/pkg-bad.gw > /tmp/gw-check-rust.txt 2>&1; then
    echo "gw check must reject missing pkg" >&2; exit 1
fi
grep -qF "package 'pkg:missing/lib.gw' not found" /tmp/gw-check-rust.txt
if ./gw run selfhost/checker.gw -- /tmp/gw-check-import/pkg-bad.gw > /tmp/gw-check-gw.txt 2>&1; then
    echo "checker.gw must reject missing pkg" >&2; exit 1
fi
grep -qF "package 'pkg:missing/lib.gw' not found" /tmp/gw-check-gw.txt
count=$((count + 1))

# Std arguments are checked from the inline sources: wrong type,
# wrong count, and std record methods rejected by both, same core.
printf 'import "std:math"\nprint(math_mean(1))\n' > /tmp/gw-check-import/std-arg.gw
printf 'import "std:math"\nprint(math_mean())\n' > /tmp/gw-check-import/std-count.gw
printf 'import "std:queue"\nlet q = queue_new()\nq.push(1)\n' > /tmp/gw-check-import/std-method.gw
printf 'import "std:math"\nimport "std:text"\nprint(math_mean([1.0, 2.0]), text_slug("Hello World"))\n' > /tmp/gw-check-import/std-ok.gw
./gw check /tmp/gw-check-import/std-ok.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std-ok.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
for spec in "std-arg.gw|argument 'xs': expected [float], got int" \
    "std-count.gw|'math_mean' expects 1 arguments, got 0" \
    "std-method.gw|argument 'text': expected str, got int"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

# std heap/bloom/trie modules: correct use accepted by both;
# wrong arguments on each module rejected by both, same core.
printf 'import "std:heap"\nimport "std:bloom"\nimport "std:trie"\nlet h = heap_new()\nh.push("x", 1)\nlet b = bloom_new(128, 3)\nb.add("x")\nlet t = trie_new()\nprint(h.peek(), b.has("x"), t.complete("x", 0))\n' > /tmp/gw-check-import/std9-ok.gw
./gw check /tmp/gw-check-import/std9-ok.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std9-ok.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "std:heap"\nlet h = heap_new()\nh.push("x", "high")\n' > /tmp/gw-check-import/std9-heap.gw
printf 'import "std:bloom"\nprint(bloom_new("big", 7))\n' > /tmp/gw-check-import/std9-bloom.gw
printf 'import "std:trie"\nlet t = trie_new()\nprint(t.complete("me", "two"))\n' > /tmp/gw-check-import/std9-trie.gw
for spec in "std9-heap.gw|argument 'priority': expected int, got str" \
    "std9-bloom.gw|argument 'size_bits': expected int, got str" \
    "std9-trie.gw|argument 'limit': expected int, got str"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

# std hash/color modules: correct use accepted by both;
# wrong arguments on each module rejected by both, same core.
printf 'import "std:hash"\nimport "std:color"\nprint(hash_hex("hello"), hash_bucket("hello", 16), color_mix("#000000", "#ffffff", 0.5), color_text_on("#111111"))\n' > /tmp/gw-check-import/std10-ok.gw
./gw check /tmp/gw-check-import/std10-ok.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std10-ok.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "std:hash"\nprint(hash_bucket("hello", "many"))\n' > /tmp/gw-check-import/std10-hash.gw
printf 'import "std:color"\nprint(color_mix("#000000", "#ffffff", "half"))\n' > /tmp/gw-check-import/std10-color.gw
for spec in "std10-hash.gw|argument 'buckets': expected int, got str" \
    "std10-color.gw|argument 't': expected float, got str"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

# std fuzzy/glob modules: correct use accepted by both;
# wrong arguments on each module rejected by both, same core.
printf 'import "std:fuzzy"\nimport "std:glob"\nprint(fuzzy_distance("coffee", "coffx"), fuzzy_closest("coffx", ["coffee"]), glob_match("*.gw", "main.gw"), glob_filter("*.gw", ["main.gw"]))\n' > /tmp/gw-check-import/std11-ok.gw
./gw check /tmp/gw-check-import/std11-ok.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std11-ok.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "std:fuzzy"\nprint(fuzzy_matches("coffx", ["coffee"], "near"))\n' > /tmp/gw-check-import/std11-fuzzy.gw
printf 'import "std:glob"\nprint(glob_match("*.gw", 42))\n' > /tmp/gw-check-import/std11-glob.gw
for spec in "std11-fuzzy.gw|argument 'max_distance': expected int, got str" \
    "std11-glob.gw|argument 'text': expected str, got int"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

# std stack/graph/unionfind modules: correct use accepted by
# both; wrong arguments on each module rejected by both.
printf 'import "std:stack"\nimport "std:graph"\nimport "std:unionfind"\nlet s = stack_from(["a", "b"])\nlet g = graph_new()\ng.link("a", "b")\nlet u = unionfind_new()\nu.union("a", "b")\nprint(s.peek(), g.bfs("a"), u.connected("a", "b"))\n' > /tmp/gw-check-import/std12-ok.gw
./gw check /tmp/gw-check-import/std12-ok.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std12-ok.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "std:stack"\nlet s = stack_new()\ns.push(1)\n' > /tmp/gw-check-import/std12-stack.gw
printf 'import "std:graph"\nlet g = graph_new()\nprint(g.add_edge("a", "b", "far"))\n' > /tmp/gw-check-import/std12-graph.gw
printf 'import "std:unionfind"\nlet u = unionfind_new()\nprint(u.union("a", 2))\n' > /tmp/gw-check-import/std12-unionfind.gw
for spec in "std12-stack.gw|argument 'text': expected str, got int" \
    "std12-graph.gw|argument 'weight': expected int, got str" \
    "std12-unionfind.gw|argument 'b': expected str, got int"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done


# std deque/bitset modules: correct use accepted by both;
# wrong arguments on each module rejected by both.
printf 'import "std:deque"\nimport "std:bitset"\nlet d = deque_from(["a", "b"])\nd.push_front("z")\nlet b = bitset_from(4, [1])\nprint(d.peek_back(), b.indices())\n' > /tmp/gw-check-import/std13-ok.gw
./gw check /tmp/gw-check-import/std13-ok.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std13-ok.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "std:deque"\nlet d = deque_new()\nd.push_back(1)\n' > /tmp/gw-check-import/std13-deque.gw
printf 'import "std:bitset"\nlet b = bitset_new(4)\nprint(b.set("x"))\n' > /tmp/gw-check-import/std13-bitset.gw
for spec in "std13-deque.gw|argument 'text': expected str, got int" \
    "std13-bitset.gw|argument 'at': expected int, got str"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

# std dotenv/roman modules: correct use accepted by both;
# wrong arguments on each module rejected by both.
printf 'import "std:dotenv"\nimport "std:roman"\nlet env = dotenv_parse("A=1")\nprint(dotenv_get(env, "A", "?"), roman_encode(14))\n' > /tmp/gw-check-import/std14-ok.gw
./gw check /tmp/gw-check-import/std14-ok.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std14-ok.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "std:dotenv"\nprint(dotenv_parse(1))\n' > /tmp/gw-check-import/std14-dotenv.gw
printf 'import "std:roman"\nprint(roman_encode("x"))\n' > /tmp/gw-check-import/std14-roman.gw
for spec in "std14-dotenv.gw|argument 'text': expected str, got int" \
    "std14-roman.gw|argument 'value': expected int, got str"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

# Errors on new subset features rejected by both, same core message:
# reversed subtype, unknown variable in a lambda, typed catch
# used wrongly.
printf 'record Animal { label: str }\nrecord Dog extends Animal { breed: str }\nlet d: Dog = Animal{label: "x"}\nprint(d)\n' > /tmp/gw-check-import/subtype-bad.gw
printf 'let f = fn(x: int) = x + missing\nprint(f(1))\n' > /tmp/gw-check-import/lambda-bad.gw
printf 'try { throw 1 } catch (code: int) { print(code + "x") }\n' > /tmp/gw-check-import/catch-bad.gw
for spec in "subtype-bad.gw|expected Dog, got Animal" \
    "lambda-bad.gw|unknown variable 'missing'" \
    "catch-bad.gw|cannot apply '+' to int and str"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw must reject $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

# Discard `_` binds nothing and may repeat in every binding
# position; both checkers accept it (reading it is a case above).
printf 'fn f(_, _: int) -> int { return 7 }\nfn main() { let _ = 1; let _ = "x"; for _ in [1] { let _ = 2 }; for _, _ in [3] {}; let (_, _) = (1, "y"); let _ = f(1, 2) }\n' > /tmp/gw-check-import/discard-ok.gw
./gw check /tmp/gw-check-import/discard-ok.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/discard-ok.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))

echo "selfhost checker ok ($count cases; subset agrees with gw check)"

# C emitter subset: emit.gw output is compiled with cc, its output
# must match gw run on the same program.
cat > /tmp/gw-emit-src.gw <<'EOF'
fn fib(n: int) -> int {
    if n < 2 { return n }
    return fib(n - 1) + fib(n - 2)
}
let x = 0
while x < 3 {
    x += 1
}
for i in range(3) {
    print(i, fib(10), "hello")
}
EOF
./gw run selfhost/emit.gw -- /tmp/gw-emit-src.gw > /tmp/gw-emit.c
cc -o /tmp/gw-emit-bin /tmp/gw-emit.c -lm
/tmp/gw-emit-bin > /tmp/gw-emit-out.txt
./gw run /tmp/gw-emit-src.gw > /tmp/gw-emit-want.txt
diff -u /tmp/gw-emit-want.txt /tmp/gw-emit-out.txt
echo "selfhost emit ok (C from emit.gw matches gw run output)"

# str? emitter: annotated let some/none, str? parameters and results,
# print some(...)/none, ??, is_none, and content equality must match
# gw run exactly.
cat > /tmp/gw-emit-opt.gw <<'EOF'
fn greet(x: str?) -> str? {
    if is_none(x) { return none }
    return x
}
fn get(ok: bool) -> str? {
    if ok { return "contents" }
    return none
}
let a: str? = "hello"
let b: str? = none
print(a)
print(b)
print(a, b, greet("hi"), greet(b), get(true), get(false))
let c = a
print(c, c == a, c != b, is_none(a), is_none(b))
b = "new"
print(b, a ?? "backup", get(false) ?? "backup")
let d: str? = greet(a)
print(d)
EOF
./gw run selfhost/emit.gw -- /tmp/gw-emit-opt.gw > /tmp/gw-emit-opt.c
cc -o /tmp/gw-emit-opt-bin /tmp/gw-emit-opt.c -lm
/tmp/gw-emit-opt-bin > /tmp/gw-emit-opt-out.txt
./gw run /tmp/gw-emit-opt.gw > /tmp/gw-emit-opt-want.txt
diff -u /tmp/gw-emit-opt-want.txt /tmp/gw-emit-opt-out.txt
# Outside the str? subset is rejected clearly, not silently wrong C.
printf 'let a: str? = "x"\nprint(a + "y")\n' > /tmp/gw-emit-bad.gw
if ./gw run selfhost/emit.gw -- /tmp/gw-emit-bad.gw > /tmp/gw-emit-bad.c 2>&1; then
    echo "emit.gw must reject str? + str" >&2; exit 1
fi
grep -qF 'error: emit subset:' /tmp/gw-emit-bad.c
echo "selfhost emit str? ok (some/none matches gw run, outside subset rejected)"

sh selfhost/check-emit.sh
sh selfhost/bootstrap.sh
