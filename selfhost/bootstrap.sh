#!/bin/sh
# Bootstrap self-hosting: membuktikan rantai yang sanggup jalan
# hari ini, dan melaporkan tahap yang belum bisa apa adanya.
#
# Tahap 1 (diklaim lulus, gagal keras bila beda):
#   emit.gw mengompilasi selfhost/bootstrap-src.gw (program subset:
#   fungsi + loop + str) menjadi C, cc membangunnya, dan keluaran
#   binernya harus sama persis dengan `gw run` berkas yang sama.
#
# Tahap 2 (belum bisa, dilaporkan saja, bukan kegagalan skrip):
#   emit.gw mengompilasi checker.gw dan emit.gw sendiri. Keduanya
#   dicoba apa adanya dan penolakan subset persisnya dicetak;
#   lalu dicoba lagi pada salinan tanpa baris import (di folder
#   sementara, berkas aslinya tidak disentuh) supaya penolakan
#   berikutnya sesudah import juga tercatat. Selama tahap ini
#   belum lulus, compiler Rust (./gw) tetap bootstrap-nya: lexer,
#   parser, checker, dan emitter .gw di atasnya, tapi belum ada
#   biner compiler yang lahir dari emit.gw sendiri.
set -eu
cd "$(dirname "$0")/.."

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-bootstrap.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

fail() {
    echo "bootstrap GAGAL: $*" >&2
    exit 1
}

[ -x ./gw ] || fail "./gw tidak ada/tidak bisa dieksekusi di $(pwd)"
command -v cc > /dev/null 2>&1 || fail "cc tidak ditemukan di PATH"

echo "== tahap 1: emit.gw -> C -> cc -> jalan (diklaim lulus)"
./gw run selfhost/emit.gw -- selfhost/bootstrap-src.gw \
    > "$work/bootstrap.c" 2> "$work/emit.err" \
    || { cat "$work/bootstrap.c" "$work/emit.err" >&2; \
         fail "emit.gw menolak selfhost/bootstrap-src.gw"; }
grep -q 'int main' "$work/bootstrap.c" \
    || fail "hasil emit bootstrap-src.gw tidak memuat main"
cc -o "$work/bootstrap-bin" "$work/bootstrap.c" \
    || fail "cc gagal membangun C hasil emit bootstrap-src.gw"
"$work/bootstrap-bin" > "$work/out.txt" \
    || fail "biner hasil emit bootstrap-src.gw keluar nonzero"
./gw run selfhost/bootstrap-src.gw > "$work/want.txt" \
    || fail "gw run selfhost/bootstrap-src.gw keluar nonzero"
if ! cmp -s "$work/want.txt" "$work/out.txt"; then
    diff -u "$work/want.txt" "$work/out.txt" >&2 || true
    fail "keluaran biner hasil emit beda dari gw run bootstrap-src.gw"
fi
echo "keluaran biner hasil emit (sama persis dengan gw run):"
sed 's/^/  /' "$work/out.txt"
echo "tahap 1 ok: emit.gw + cc menghasilkan biner yang sama keluarannya dengan gw run"

# Coba emit satu berkas yang belum diklaim bisa. Apa pun hasilnya
# dilaporkan apa adanya dan tidak menggagalkan skrip: penolakan
# subset dicetak persis, dan bila suatu hari emit+cc ternyata
# lulus, binernya tetap dibandingkan lawan gw run (tanpa argumen)
# sebelum disebut lulus.
probe() {
    label=$1
    file=$2
    echo "-- coba emit $label"
    if ./gw run selfhost/emit.gw -- "$file" \
            > "$work/probe.c" 2> "$work/probe.err"; then
        if ! cc -o "$work/probe-bin" "$work/probe.c" \
                2> "$work/probe-cc.err"; then
            echo "   BELUM BISA: emit lulus tapi cc menolak C-nya:"
            sed 's/^/   /' "$work/probe-cc.err"
            return
        fi
        set +e
        "$work/probe-bin" > "$work/probe-out.txt" 2>&1
        probe_rc=$?
        ./gw run "$file" > "$work/probe-want.txt" 2>&1
        want_rc=$?
        set -e
        if [ "$probe_rc" -eq "$want_rc" ] \
                && cmp -s "$work/probe-want.txt" "$work/probe-out.txt"; then
            echo "   LULUS: emit + cc jalan dan keluaran tanpa argumen sama dengan gw run (exit $probe_rc)"
        else
            echo "   BELUM BISA: emit + cc jalan tapi keluaran/exit tanpa argumen beda dari gw run (biner exit $probe_rc, gw run exit $want_rc):"
            diff -u "$work/probe-want.txt" "$work/probe-out.txt" \
                | sed 's/^/   /' || true
        fi
    else
        echo "   BELUM BISA: emit.gw menolak, penolakan persisnya:"
        sed 's/^/   /' "$work/probe.c"
        if [ -s "$work/probe.err" ]; then
            sed 's/^/   /' "$work/probe.err"
        fi
    fi
}

echo "== tahap 2: emit checker.gw/emit.gw sendiri (belum diklaim bisa)"
for f in selfhost/checker.gw selfhost/emit.gw; do
    probe "$f (apa adanya)" "$f"
    # Diagnostik: import adalah penolakan pertama; salinan tanpa
    # baris import menunjukkan penghalang berikutnya, supaya
    # jelas import bukan satu-satunya yang kurang.
    grep -v '^import ' "$f" > "$work/tanpa-import.gw" || true
    probe "$f (salinan tanpa baris import, diagnostik)" \
        "$work/tanpa-import.gw"
done

echo "== ringkasan bootstrap"
echo "tahap 1 LULUS: program subset bootstrap-src.gw lewat emit.gw + cc sama keluarannya dengan gw run"
echo "tahap 2 BELUM BISA: emit.gw belum sanggup mengompilasi checker.gw/emit.gw sendiri (penolakan persis di atas); ./gw Rust tetap bootstrap-nya"
