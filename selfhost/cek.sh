#!/bin/sh
# Kesetaraan self-hosting lawan compiler Rust:
# 1. lexer.gw pada fixture harus sama persis dengan fixture-tokens.txt,
#    dan sanggup men-tokenisasi dirinya sendiri serta contoh repo.
# 2. parser.gw (AST teks) harus sama byte-per-byte dengan `gw ast`
#    pada fixture, semua examples, guide, game, dan berkas selfhost.
# 3. checker.gw harus setuju dengan `gw check`: berkas subset lulus,
#    dan kasus galat di selfhost/cases/ ditolak dua-duanya dengan
#    pesan inti yang sama (baris pertama cases/<nama>.txt).
set -eu
cd "$(dirname "$0")/.."

./gw run selfhost/lexer.gw -- selfhost/fixture.gw > /tmp/gw-lexer-out.txt
diff -u selfhost/fixture-tokens.txt /tmp/gw-lexer-out.txt
./gw run selfhost/lexer.gw -- selfhost/lexer.gw > /tmp/gw-lexer-self.txt
grep -q '^keyword:fn$' /tmp/gw-lexer-self.txt
for f in examples/*.gw; do ./gw run selfhost/lexer.gw -- "$f" > /dev/null; done
echo "selfhost lexer ok"

ast_files="selfhost/fixture.gw examples/*.gw examples/proyek-kasir/*.gw
examples/proyek-catatan/*.gw guide.gw guide-mini.gw game/*.gw
selfhost/lexer.gw selfhost/lexlib.gw selfhost/parser.gw
selfhost/parselib.gw selfhost/checker.gw selfhost/emit.gw"
count=0
for f in $ast_files; do
    ./gw ast "$f" > /tmp/gw-ast-rust.txt
    ./gw run selfhost/parser.gw -- "$f" > /tmp/gw-ast-gw.txt
    if ! cmp -s /tmp/gw-ast-rust.txt /tmp/gw-ast-gw.txt; then
        echo "AST beda: $f" >&2
        diff -u /tmp/gw-ast-rust.txt /tmp/gw-ast-gw.txt | head -40 >&2
        exit 1
    fi
    count=$((count + 1))
done
./gw ast selfhost/fixture.gw > /tmp/gw-ast-fixture.txt
diff -u selfhost/fixture-ast.txt /tmp/gw-ast-fixture.txt
echo "selfhost parser ok ($count berkas sama dengan gw ast)"

# Berkas rusak: dua-duanya harus menolak (pesan boleh beda kata).
for bad in 'let x = ' 'fn f(x) {}' 'if true {' 'let s = "abc' 'print(1 +)'; do
    printf '%s\n' "$bad" > /tmp/gw-bad.gw
    if ./gw ast /tmp/gw-bad.gw > /dev/null 2>&1; then
        echo "gw ast harus menolak: $bad" >&2; exit 1
    fi
    if ./gw run selfhost/parser.gw -- /tmp/gw-bad.gw > /dev/null 2>&1; then
        echo "parser.gw harus menolak: $bad" >&2; exit 1
    fi
done
echo "selfhost parser menolak 5 berkas rusak, sama dengan gw ast"

# Subset checker: program kecil tanpa record/enum/extern/import dan
# tanpa builtin di luar tabel checker.gw. fondasi.gw dan ffi-sdl.gw
# sengaja di luar subset ini; parser tetap mencakup keduanya di atas.
check_files="selfhost/fixture.gw examples/kasir.gw examples/voucher.gw
examples/stok.gw examples/jadwal.gw examples/nilai-siswa.gw
examples/rekap.gw"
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
        echo "gw check harus menolak $f" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "$f" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw harus menolak $f" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done
echo "selfhost checker ok ($count berkas setuju dengan gw check)"

# Emitter C subset: hasil emit.gw dikompilasi cc, keluarannya harus
# sama dengan gw run pada program yang sama.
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
    print(i, fib(10), "halo")
}
EOF
./gw run selfhost/emit.gw -- /tmp/gw-emit-src.gw > /tmp/gw-emit.c
cc -o /tmp/gw-emit-bin /tmp/gw-emit.c
/tmp/gw-emit-bin > /tmp/gw-emit-out.txt
./gw run /tmp/gw-emit-src.gw > /tmp/gw-emit-want.txt
diff -u /tmp/gw-emit-want.txt /tmp/gw-emit-out.txt
echo "selfhost emit ok (C dari emit.gw sama keluaran dengan gw run)"
