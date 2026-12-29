# gameGw — library game buat Gwejh Code

Library game pertama Gwejh Code: layar terminal ANSI berwarna,
input keyboard langsung (tanpa Enter), loop game, kanvas teks
(framebuffer), sprite kotak, dan tabrakan AABB.

**Batas jujur:** ini game terminal, belum jendela grafis dan belum
Android. Gambarnya karakter teks berwarna, suaranya belum ada.
Fondasinya sengaja sederhana supaya logika game (gerak, tabrakan,
skor, loop) bisa ditulis dan dites sekarang; render grafis beneran
butuh FFI ke C/SDL yang belum ada di compiler.

## Cara pakai

Taruh `gamegw.gw` satu folder dengan programmu, lalu:

```gw
import "gamegw.gw"

if !gg_mulai() { print("butuh terminal"); exit(1) }
let k = gg_kanvas(20, 10, " ")
let x = 10
let jalan = true
while jalan {
    let mulai = now_ms()
    let kanvas = gg_kanvas(20, 10, " ")
    gg_titik(kanvas, x, 9, "@")
    gg_tampil(kanvas)
    let tombol = gg_tombol(50)
    if tombol == "kiri" { x -= 1 }
    if tombol == "kanan" { x += 1 }
    if tombol == "q" { jalan = false }
    gg_tunggu_frame(mulai, 20)
}
gg_selesai()
```

## Fungsi

Terminal:
- `gg_mulai() -> bool` mode raw + sembunyi kursor + bersihkan layar; false kalau bukan terminal
- `gg_selesai()` pulihkan terminal (warna, kursor, mode normal)
- `gg_bersihkan()`, `gg_ke_pojok()`, `gg_sembunyi_kursor()`, `gg_tampil_kursor()`
- `gg_warna(kode) -> str` kode ANSI: 31 merah, 32 hijau, 33 kuning, 34 biru, 35 ungu, 36 cyan, 0 reset
- `gg_teks_di(x, y, teks)` tulis teks di posisi layar

Input:
- `gg_tombol(ms) -> str` tunggu tombol maks ms; hasil: `"atas" "bawah" "kiri" "kanan" "enter" "spasi" "esc"`, hurufnya sendiri, atau `""` kalau tidak ada
- `gg_nama_tombol(mentah) -> str` ubah byte mentah jadi nama tombol

Logika:
- `gg_jepit(v, lo, hi)` batasi nilai dalam rentang
- `gg_tabrak(a, b: Kotak) -> bool` tabrakan dua kotak
- `gg_di_dalam(x, y, kotak) -> bool`
- `gg_acak(lo, hi)` angka acak inklusif
- `gg_tunggu_frame(mulai_ms, fps)` jaga kecepatan frame

Kanvas (framebuffer teks, simbol 1 karakter ASCII):
- `gg_kanvas(w, h, isi) -> Kanvas`
- `gg_titik(k, x, y, simbol)`, `gg_kotak_isi(k, kotak, simbol)`, `gg_teks_kanvas(k, x, y, teks)`
- `gg_render(k) -> str` gambar berbingkai (enak buat tes)
- `gg_tampil(k)` gambar ke terminal

Record: `Kotak{x, y, w, h}`, `Kanvas{w, h, baris}`.

## Contoh dan tes

```bash
./gw run game/contoh-tangkap.gw          # main Tangkap Bintang (A/D/panah, Q keluar)
./gw run game/contoh-tangkap.gw -- demo  # demo otomatis tanpa keyboard
./gw run game/gamegw_test.gw             # tes library
```

## Fondasi compiler yang ditambah

Tiga builtin baru di runtime (28 Des 2026), karena sebelumnya
belum ada cara baca tombol tunggal atau nulis tanpa Enter:

- `term_raw(bool) -> bool` mode raw terminal, pulih otomatis saat program keluar
- `read_key(ms) -> str` baca byte keyboard dengan timeout, `""` kalau kosong
- `write_str(str)` tulis ke layar tanpa baris baru, langsung flush
