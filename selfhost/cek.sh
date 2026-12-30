#!/bin/sh
# Kesetaraan self-hosting lawan compiler Rust:
# 1. lexer.gw pada fixture harus sama persis dengan fixture-tokens.txt,
#    dan sanggup men-tokenisasi dirinya sendiri serta contoh repo.
# 2. parser.gw (AST teks) harus sama byte-per-byte dengan `gw ast`
#    pada fixture, semua examples, guide, game, dan berkas selfhost.
# 3. checker.gw harus setuju dengan `gw check`: berkas subset lulus,
#    kasus galat di selfhost/cases/ ditolak dua-duanya dengan pesan
#    inti yang sama (baris pertama cases/<nama>.txt), dan import
#    relatif multi-berkas diikuti transitif; std: dikenal dan
#    pkg: dari .gw-packages diterima, siklus/hilang ditolak.
set -eu
cd "$(dirname "$0")/.."

./gw run selfhost/lexer.gw -- selfhost/fixture.gw > /tmp/gw-lexer-out.txt
diff -u selfhost/fixture-tokens.txt /tmp/gw-lexer-out.txt
./gw run selfhost/lexer.gw -- selfhost/lexer.gw > /tmp/gw-lexer-self.txt
grep -q '^keyword:fn$' /tmp/gw-lexer-self.txt
for f in examples/*.gw; do ./gw run selfhost/lexer.gw -- "$f" > /dev/null; done
echo "selfhost lexer ok"

ast_files="selfhost/fixture.gw examples/*.gw examples/proyek-kasir/*.gw
examples/proyek-catatan/*.gw guide.gw guide-mini.gw
selfhost/lexer.gw selfhost/lexlib.gw selfhost/parser.gw
selfhost/parselib.gw selfhost/checker.gw selfhost/emit.gw
selfhost/driver.gw selfhost/bootstrap-src.gw"
# game/ lokal dan gitignored: di clone bersih tidak ada, jadi hanya
# dimasukkan bila berkasnya memang ada.
for f in game/*.gw; do
    if [ -e "$f" ]; then ast_files="$ast_files $f"; fi
done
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

# Subset checker: semua examples, guide, proyek contoh, dan berkas
# selfhost tingkat masuk (termasuk checker.gw mengecek dirinya
# sendiri) harus lulus dua-duanya; import relatif diikuti (kasus
# multi-berkas di bawah). Berkas pustaka impor (proyek-*/stok.gw,
# catatan.gw, lexlib/parselib.gw) tidak berdiri sendiri di
# `gw check`, jadi tidak masuk daftar ini.
check_files="selfhost/fixture.gw examples/async.gw examples/closure.gw
examples/effects.gw examples/exceptions.gw examples/ffi-sdl.gw
examples/ffi.gw examples/fondasi.gw examples/gc.gw
examples/generics.gw examples/https.gw examples/inheritance.gw
examples/jadwal.gw examples/kasir.gw examples/nilai-siswa.gw
examples/ownership.gw examples/rekap.gw examples/sqlite.gw
examples/stdlib.gw examples/stdlib2.gw examples/stdlib3.gw
examples/stdlib4.gw examples/stdlib5.gw examples/stdlib6.gw
examples/stdlib7.gw examples/stdlib8.gw examples/stdlib9.gw examples/stdlib10.gw
examples/stdlib11.gw
examples/stok.gw
examples/voucher.gw examples/wasm.gw examples/wasm2.gw
examples/wasm3.gw examples/wasm4.gw examples/wasm5.gw
examples/wasm6.gw examples/wasm7.gw guide.gw guide-mini.gw
examples/proyek-kasir/main.gw examples/proyek-catatan/main.gw
examples/proyek-catatan/catatan_test.gw selfhost/lexer.gw
selfhost/parser.gw selfhost/emit.gw selfhost/checker.gw
selfhost/driver.gw selfhost/bootstrap-src.gw"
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

# Import relatif: transitif, relatif terhadap pengimpor (lib/tengah
# mengimpor base di foldernya sendiri), deklarasi fungsi/const/
# record/enum digabung, berkas sama lewat dua jalur dimuat sekali.
rm -rf /tmp/gw-check-import
mkdir -p /tmp/gw-check-import/lib
cat > /tmp/gw-check-import/lib/base.gw <<'EOF'
const BATAS: int = 10
record Titik { x: int, y: int }
enum Warna { Merah, Biru }
fn jumlah(t: Titik) -> int = t.x + t.y
EOF
cat > /tmp/gw-check-import/lib/tengah.gw <<'EOF'
import "base.gw"
fn total(t: Titik) -> int = jumlah(t) + BATAS
fn warna() -> Warna = Warna.Merah
EOF
cat > /tmp/gw-check-import/main.gw <<'EOF'
import "lib/tengah.gw"
import "lib/base.gw"
let t = Titik{x: 1, y: 2}
print(total(t), warna())
EOF
./gw check /tmp/gw-check-import/main.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/main.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))

# Siklus import ditolak checker.gw (compiler Rust memuat tiap berkas
# sekali sehingga menerima siklus; checker subset lebih ketat).
printf 'import "b.gw"\nfn fa() -> int = fb()\nprint(fa())\n' > /tmp/gw-check-import/a.gw
printf 'import "a.gw"\nfn fb() -> int = 1\n' > /tmp/gw-check-import/b.gw
if ./gw run selfhost/checker.gw -- /tmp/gw-check-import/a.gw > /tmp/gw-check-gw.txt 2>&1; then
    echo "checker.gw harus menolak siklus import" >&2; exit 1
fi
grep -qF 'import cycle detected: a.gw -> b.gw -> a.gw' /tmp/gw-check-gw.txt
count=$((count + 1))

# Import hilang ditolak dua-duanya dengan pesan inti yang sama.
printf 'import "hilang.gw"\nprint(1)\n' > /tmp/gw-check-import/hilang-main.gw
if ./gw check /tmp/gw-check-import/hilang-main.gw > /tmp/gw-check-rust.txt 2>&1; then
    echo "gw check harus menolak import hilang" >&2; exit 1
fi
grep -qF "cannot import 'hilang.gw'" /tmp/gw-check-rust.txt
if ./gw run selfhost/checker.gw -- /tmp/gw-check-import/hilang-main.gw > /tmp/gw-check-gw.txt 2>&1; then
    echo "checker.gw harus menolak import hilang" >&2; exit 1
fi
grep -qF "cannot import 'hilang.gw'" /tmp/gw-check-gw.txt
count=$((count + 1))

# Galat tipe di berkas impor ditolak dua-duanya, pesan inti sama.
printf 'fn rusak(a: int) -> int = a + "x"\n' > /tmp/gw-check-import/lib/rusak.gw
printf 'import "lib/rusak.gw"\nprint(rusak(1))\n' > /tmp/gw-check-import/rusak-main.gw
if ./gw check /tmp/gw-check-import/rusak-main.gw > /tmp/gw-check-rust.txt 2>&1; then
    echo "gw check harus menolak galat tipe di berkas impor" >&2; exit 1
fi
grep -qF "cannot apply '+' to int and str" /tmp/gw-check-rust.txt
if ./gw run selfhost/checker.gw -- /tmp/gw-check-import/rusak-main.gw > /tmp/gw-check-gw.txt 2>&1; then
    echo "checker.gw harus menolak galat tipe di berkas impor" >&2; exit 1
fi
grep -qF "cannot apply '+' to int and str" /tmp/gw-check-gw.txt
count=$((count + 1))

# Assignment ke const impor ditolak dua-duanya, pesan inti sama
# (BATAS dari lib/base.gw di atas).
printf 'import "lib/base.gw"\nBATAS = 11\nprint(BATAS)\n' > /tmp/gw-check-import/const-main.gw
if ./gw check /tmp/gw-check-import/const-main.gw > /tmp/gw-check-rust.txt 2>&1; then
    echo "gw check harus menolak assignment ke const impor" >&2; exit 1
fi
grep -qF "cannot assign to const 'BATAS'" /tmp/gw-check-rust.txt
if ./gw run selfhost/checker.gw -- /tmp/gw-check-import/const-main.gw > /tmp/gw-check-gw.txt 2>&1; then
    echo "checker.gw harus menolak assignment ke const impor" >&2; exit 1
fi
grep -qF "cannot assign to const 'BATAS'" /tmp/gw-check-gw.txt
count=$((count + 1))

# Import std: yang dikenal diterima (fungsi std terdaftar dari
# tabel compiler), modul tak dikenal ditolak dua-duanya.
printf 'import "std:queue"\nlet q = queue_new()\nprint(q.size())\n' > /tmp/gw-check-import/std-main.gw
./gw check /tmp/gw-check-import/std-main.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std-main.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "std:nope"\nprint(1)\n' > /tmp/gw-check-import/std-bad.gw
if ./gw check /tmp/gw-check-import/std-bad.gw > /tmp/gw-check-rust.txt 2>&1; then
    echo "gw check harus menolak std:nope" >&2; exit 1
fi
grep -qF "unknown std module 'std:nope'" /tmp/gw-check-rust.txt
if ./gw run selfhost/checker.gw -- /tmp/gw-check-import/std-bad.gw > /tmp/gw-check-gw.txt 2>&1; then
    echo "checker.gw harus menolak std:nope" >&2; exit 1
fi
grep -qF "unknown std module 'std:nope'" /tmp/gw-check-gw.txt
count=$((count + 1))

# Import pkg: diikuti dari .gw-packages ke atas seperti compiler;
# paket hilang ditolak dua-duanya.
mkdir -p /tmp/gw-check-import/.gw-packages/demo
printf 'fn demo_val() -> int = 42\n' > /tmp/gw-check-import/.gw-packages/demo/lib.gw
printf 'import "pkg:demo/lib.gw"\nprint(demo_val())\n' > /tmp/gw-check-import/pkg-main.gw
./gw check /tmp/gw-check-import/pkg-main.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/pkg-main.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "pkg:hilang/lib.gw"\nprint(1)\n' > /tmp/gw-check-import/pkg-bad.gw
if ./gw check /tmp/gw-check-import/pkg-bad.gw > /tmp/gw-check-rust.txt 2>&1; then
    echo "gw check harus menolak pkg hilang" >&2; exit 1
fi
grep -qF "package 'pkg:hilang/lib.gw' not found" /tmp/gw-check-rust.txt
if ./gw run selfhost/checker.gw -- /tmp/gw-check-import/pkg-bad.gw > /tmp/gw-check-gw.txt 2>&1; then
    echo "checker.gw harus menolak pkg hilang" >&2; exit 1
fi
grep -qF "package 'pkg:hilang/lib.gw' not found" /tmp/gw-check-gw.txt
count=$((count + 1))

# Argumen std dicek dari tabel signature: tipe salah, jumlah
# salah, dan method record std ditolak dua-duanya, pesan inti sama.
printf 'import "std:math"\nprint(math_mean(1))\n' > /tmp/gw-check-import/std-arg.gw
printf 'import "std:math"\nprint(math_mean())\n' > /tmp/gw-check-import/std-count.gw
printf 'import "std:queue"\nlet q = queue_new()\nq.push(1)\n' > /tmp/gw-check-import/std-method.gw
printf 'import "std:math"\nimport "std:text"\nprint(math_mean([1.0, 2.0]), text_slug("Halo Dunia"))\n' > /tmp/gw-check-import/std-ok.gw
./gw check /tmp/gw-check-import/std-ok.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std-ok.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
for spec in "std-arg.gw|argument 'xs': expected [float], got int" \
    "std-count.gw|'math_mean' expects 1 arguments, got 0" \
    "std-method.gw|argument 'text': expected str, got int"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check harus menolak $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw harus menolak $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

# Modul std heap/bloom/trie: pemakaian benar diterima dua-duanya;
# argumen salah pada tiap modul ditolak dua-duanya, pesan inti sama.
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
        echo "gw check harus menolak $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw harus menolak $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

# Modul std hash/color: pemakaian benar diterima dua-duanya;
# argumen salah pada tiap modul ditolak dua-duanya, pesan inti sama.
printf 'import "std:hash"\nimport "std:color"\nprint(hash_hex("halo"), hash_bucket("halo", 16), color_mix("#000000", "#ffffff", 0.5), color_text_on("#111111"))\n' > /tmp/gw-check-import/std10-ok.gw
./gw check /tmp/gw-check-import/std10-ok.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std10-ok.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "std:hash"\nprint(hash_bucket("halo", "banyak"))\n' > /tmp/gw-check-import/std10-hash.gw
printf 'import "std:color"\nprint(color_mix("#000000", "#ffffff", "setengah"))\n' > /tmp/gw-check-import/std10-color.gw
for spec in "std10-hash.gw|argument 'buckets': expected int, got str" \
    "std10-color.gw|argument 't': expected float, got str"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check harus menolak $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw harus menolak $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

# Modul std fuzzy/glob: pemakaian benar diterima dua-duanya;
# argumen salah pada tiap modul ditolak dua-duanya, pesan inti sama.
printf 'import "std:fuzzy"\nimport "std:glob"\nprint(fuzzy_distance("kopi", "kopu"), fuzzy_closest("kopu", ["kopi"]), glob_match("*.gw", "main.gw"), glob_filter("*.gw", ["main.gw"]))\n' > /tmp/gw-check-import/std11-ok.gw
./gw check /tmp/gw-check-import/std11-ok.gw
./gw run selfhost/checker.gw -- /tmp/gw-check-import/std11-ok.gw > /tmp/gw-check-out.txt
grep -qx 'ok' /tmp/gw-check-out.txt
count=$((count + 1))
printf 'import "std:fuzzy"\nprint(fuzzy_matches("kopu", ["kopi"], "dekat"))\n' > /tmp/gw-check-import/std11-fuzzy.gw
printf 'import "std:glob"\nprint(glob_match("*.gw", 42))\n' > /tmp/gw-check-import/std11-glob.gw
for spec in "std11-fuzzy.gw|argument 'max_distance': expected int, got str" \
    "std11-glob.gw|argument 'text': expected str, got int"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check harus menolak $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw harus menolak $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

# Galat pada fitur subset baru ditolak dua-duanya, pesan inti sama:
# subtype terbalik, variabel tak dikenal di lambda, catch bertipe
# dipakai salah.
printf 'record Animal { label: str }\nrecord Dog extends Animal { breed: str }\nlet d: Dog = Animal{label: "x"}\nprint(d)\n' > /tmp/gw-check-import/subtype-bad.gw
printf 'let f = fn(x: int) = x + tidakada\nprint(f(1))\n' > /tmp/gw-check-import/lambda-bad.gw
printf 'try { throw 1 } catch (code: int) { print(code + "x") }\n' > /tmp/gw-check-import/catch-bad.gw
for spec in "subtype-bad.gw|expected Dog, got Animal" \
    "lambda-bad.gw|unknown variable 'tidakada'" \
    "catch-bad.gw|cannot apply '+' to int and str"; do
    file=${spec%%|*}; want=${spec#*|}
    if ./gw check "/tmp/gw-check-import/$file" > /tmp/gw-check-rust.txt 2>&1; then
        echo "gw check harus menolak $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-rust.txt
    if ./gw run selfhost/checker.gw -- "/tmp/gw-check-import/$file" > /tmp/gw-check-gw.txt 2>&1; then
        echo "checker.gw harus menolak $file" >&2; exit 1
    fi
    grep -qF "$want" /tmp/gw-check-gw.txt
    count=$((count + 1))
done

echo "selfhost checker ok ($count kasus; subset setuju dengan gw check)"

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

# Emitter str?: let anotasi some/none, parameter dan hasil str?,
# print some(...)/none, ??, is_none, dan kesamaan isi harus sama
# persis dengan gw run.
cat > /tmp/gw-emit-opt.gw <<'EOF'
fn sapa(x: str?) -> str? {
    if is_none(x) { return none }
    return x
}
fn ambil(ok: bool) -> str? {
    if ok { return "isi" }
    return none
}
let a: str? = "halo"
let b: str? = none
print(a)
print(b)
print(a, b, sapa("hai"), sapa(b), ambil(true), ambil(false))
let c = a
print(c, c == a, c != b, is_none(a), is_none(b))
b = "baru"
print(b, a ?? "cadangan", ambil(false) ?? "cadangan")
let d: str? = sapa(a)
print(d)
EOF
./gw run selfhost/emit.gw -- /tmp/gw-emit-opt.gw > /tmp/gw-emit-opt.c
cc -o /tmp/gw-emit-opt-bin /tmp/gw-emit-opt.c
/tmp/gw-emit-opt-bin > /tmp/gw-emit-opt-out.txt
./gw run /tmp/gw-emit-opt.gw > /tmp/gw-emit-opt-want.txt
diff -u /tmp/gw-emit-opt-want.txt /tmp/gw-emit-opt-out.txt
# Di luar subset str? ditolak jelas, bukan C yang salah diam-diam.
printf 'let a: str? = "x"\nprint(a + "y")\n' > /tmp/gw-emit-bad.gw
if ./gw run selfhost/emit.gw -- /tmp/gw-emit-bad.gw > /tmp/gw-emit-bad.c 2>&1; then
    echo "emit.gw harus menolak str? + str" >&2; exit 1
fi
grep -qF 'error: emit subset:' /tmp/gw-emit-bad.c
echo "selfhost emit str? ok (some/none sama dengan gw run, di luar subset ditolak)"

sh selfhost/cek-emit.sh
sh selfhost/bootstrap.sh
