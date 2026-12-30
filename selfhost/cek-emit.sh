#!/bin/sh
# Korpus emitter C self-hosting (terpisah dari cek.sh): tiap program
# di selfhost/emit-cases/*.gw hanya memakai subset yang sudah
# didukung emit.gw (fungsi/rekursi, while/for-range, if/else/choose,
# str concat, str? some/none/??/is_none, bool/logika, perbandingan).
# Hasil emit.gw dikompilasi cc dan keluarannya dibandingkan byte
# per byte dengan `gw run` program yang sama; beda sedikit pun
# menggagalkan harness. Program valid di luar subset ada di
# emit-cases/tolak/: gw run harus menerimanya, emit.gw harus
# menolaknya dengan pesan "error: emit subset: ...", bukan C salah
# diam-diam (interpolasi string termasuk yang ditolak saat ini).
set -eu
cd "$(dirname "$0")/.."

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

count=0
for f in selfhost/emit-cases/*.gw; do
    if [ ! -e "$f" ]; then
        echo "GAGAL: tidak ada kasus positif di selfhost/emit-cases/" >&2
        exit 1
    fi
    name=$(basename "$f" .gw)
    if ! ./gw run "$f" > "$tmp/$name.want" 2> "$tmp/$name.want.err"; then
        echo "GAGAL: gw run menolak kasus positif $f" >&2
        cat "$tmp/$name.want.err" >&2
        exit 1
    fi
    if ! ./gw run selfhost/emit.gw -- "$f" > "$tmp/$name.c" 2> "$tmp/$name.emit.err"; then
        echo "GAGAL: emit.gw menolak kasus positif $f" >&2
        cat "$tmp/$name.c" "$tmp/$name.emit.err" >&2
        exit 1
    fi
    if ! cc -o "$tmp/$name.bin" "$tmp/$name.c" 2> "$tmp/$name.cc.err"; then
        echo "GAGAL: cc menolak C hasil emit untuk $f" >&2
        cat "$tmp/$name.cc.err" >&2
        exit 1
    fi
    if ! "$tmp/$name.bin" > "$tmp/$name.got" 2> "$tmp/$name.got.err"; then
        echo "GAGAL: biner C keluar bukan nol untuk $f" >&2
        cat "$tmp/$name.got.err" >&2
        exit 1
    fi
    if ! cmp -s "$tmp/$name.want" "$tmp/$name.got"; then
        echo "GAGAL: keluaran C beda dengan gw run untuk $f" >&2
        diff -u "$tmp/$name.want" "$tmp/$name.got" >&2 || true
        exit 1
    fi
    count=$((count + 1))
    echo "ok $f"
done
if [ "$count" -lt 8 ]; then
    echo "GAGAL: kasus positif cuma $count, minimal 8" >&2
    exit 1
fi

neg=0
for f in selfhost/emit-cases/tolak/*.gw; do
    if [ ! -e "$f" ]; then
        echo "GAGAL: tidak ada kasus negatif di selfhost/emit-cases/tolak/" >&2
        exit 1
    fi
    name=$(basename "$f" .gw)
    if ! ./gw run "$f" > "$tmp/tolak-$name.want" 2> "$tmp/tolak-$name.want.err"; then
        echo "GAGAL: kasus negatif $f harus program valid untuk gw run" >&2
        cat "$tmp/tolak-$name.want.err" >&2
        exit 1
    fi
    if ./gw run selfhost/emit.gw -- "$f" > "$tmp/tolak-$name.c" 2> "$tmp/tolak-$name.emit.err"; then
        echo "GAGAL: emit.gw harus menolak program di luar subset $f" >&2
        exit 1
    fi
    if ! grep -qF 'error: emit subset:' "$tmp/tolak-$name.c" "$tmp/tolak-$name.emit.err"; then
        echo "GAGAL: penolakan emit.gw untuk $f tidak jelas" >&2
        cat "$tmp/tolak-$name.c" "$tmp/tolak-$name.emit.err" >&2
        exit 1
    fi
    neg=$((neg + 1))
    echo "ok tolak $f ($(grep -hF 'error: emit subset:' "$tmp/tolak-$name.c" "$tmp/tolak-$name.emit.err" | head -1))"
done

for f in selfhost/emit-cases/tolak-invalid/*.gw; do
    if ./gw run selfhost/emit.gw -- "$f" > "$tmp/ti.c" 2> "$tmp/ti.err"; then
        echo "GAGAL: emit.gw harus menolak $f" >&2; exit 1
    fi
    grep -qF "error: emit subset:" "$tmp/ti.c" "$tmp/ti.err" || { echo "GAGAL: penolakan tidak jelas $f" >&2; exit 1; }
    neg=$((neg + 1)); echo "ok tolak-invalid $f"
done

echo "selfhost emit korpus ok ($count kasus positif sama persis dengan gw run, $neg kasus negatif ditolak jelas)"
