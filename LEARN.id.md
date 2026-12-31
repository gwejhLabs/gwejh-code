# Belajar Gwejh Code — Panduan Belajar

Gwejh Code itu bahasa kecil bertipe statis buat program CLI kecil: file-nya
`.gw`, perintahnya `gw`, hasil akhirnya executable Linux x86-64. Tipe statis
artinya jenis nilai (angka/teks/benar-salah) dicek **sebelum** program jalan,
jadi salah campur tipe ketahuan lebih awal, bukan pas sudah jalan.

Panduan ini urut dari nol. Semua contoh `gw` di sini sudah dijalankan dan
outputnya persis seperti yang ditulis. Cara menghafalnya jangan dibaca doang:

1. Baca satu bagian, jalankan contohnya.
2. Tutup panduannya, tulis ulang dari ingatan.
3. Ubah angkanya/teksnya, tebak output dulu, baru jalankan.
4. Kalau error, baca pesannya pakai cara di bagian 10 — itu juga latihan.

Buat nyoba: simpan contoh ke file, misalnya `coba.gw`, lalu dari folder
proyek ini jalankan `./gw run coba.gw`. Buat potongan super pendek bisa
langsung `./gw eval '1 + 2'`. Detail perintah ada di bagian 11.

Peta 30 detik, ini yang bakal dihafal:

```text
let nama = nilai            bikin variabel
const nama = literal        konstanta global, inline, tidak bisa diubah
print(nilai)                tampilkan satu nilai
if syarat { } else { }      pilih jalan
syarat ? a : b              pilih nilai (ternari)
for x in xs { }             kelilingi isi array/range
while syarat { }            ulang selama syarat benar
fn nama(a, b: int) = a + b  bikin fungsi
sum(x for x in xs if ...)   saring lalu jumlahkan
```

---

## 1. Halo dan `print`

`print` menampilkan **satu** nilai lalu pindah baris. Bisa angka, teks,
`true`/`false`, bahkan array.

```gw
print("Halo, Rina!")
print(42)
print(true)
print([1, 2, 3])
```

```text
Halo, Rina!
42
true
[1, 2, 3]
```

Yang perlu dihafal:

- Teks ditulis di antara tanda kutip dua: `"halo"`.
- Titik koma `;` boleh ada boleh tidak. Dua perintah sebaris butuh `;`
  pemisah, tapi gaya normalnya satu perintah per baris.
- Komentar diawali `//`, sisanya di baris itu diabaikan compiler.
- `print` cuma terima satu nilai. `print(1, 2)` itu error — gabung dulu
  jadi teks (bagian 9) atau print dua kali.

```gw
// ini komentar, tidak dijalankan
print(1); print(2)
print(3)
```

```text
1
2
3
```

Jebakan: lupa tanda kutip. `print(halo)` artinya "tampilkan variabel bernama
halo", bukan teks — dan kalau variabelnya tidak ada, error.

## 2. Variabel: `let` bikin, `=` ubah

Anggap variabel itu kotak berlabel. `let` bikin kotak baru sekalian isi
awalnya. Sesudah itu, `=` mengganti isinya, dan `+=`/`-=`/`*=`/`/=`/`%=`
itu singkatan "ambil isi lama, hitung, simpan lagi".

```gw
let harga = 12000
let jumlah = 3
let total = harga * jumlah
print(total)
total -= 5000
print(total)
```

```text
36000
31000
```

```gw
let x = 10
x += 5
x *= 2
x /= 3
x %= 4
print(x)
```

```text
2
```

Hitung manual biar nempel: 10+5=15, 15×2=30, 30/3=10, 10%4=2.

Aturan mainnya:

- Nama variabel bebas, tapi tidak boleh pakai nama bawaan: `print`, `len`,
  `sum`, `min`, `max`, `cumsum`, `range`, `str`.
- `let` untuk nama yang sama dua kali di tempat yang sama = error
  (`name 'x' already in use`). Mau ganti isi pakai `=`, bukan `let` lagi.
- `=` ke nama yang belum pernah di-`let` juga error. Urutannya selalu:
  bikin dulu, baru ubah.
- Tipe variabel ditentukan dari isi pertamanya dan tidak bisa ganti jenis.
  `let x = 5` lalu `x = "lima"` ditolak compiler.
- Tidak ada anotasi tipe di `let`. Tulis `let x = 5`, bukan `let x: int = 5`.

## 3. Tipe: `int`, `bool`, `str`, array

Cuma ada empat jenis nilai. Hafalkan tabel ini, sisanya ngikut:

| Tipe | Isinya | Contoh |
|---|---|---|
| `int` | bilangan bulat 64-bit bertanda | `42`, `-7`, `0` |
| `bool` | benar/salah | `true`, `false` |
| `str` | teks UTF-8 | `"halo"` |
| `[int]` `[bool]` `[str]` | array: daftar sejenis | `[80, 90]`, `["teh", "kopi"]` |

Tidak ada float/pecahan desimal di v0.1. `1.5` langsung error.

```gw
let umur = 20
let aktif = true
let nama = "Rina"
let nilai = [80, 90, 75]
let kata = ["teh", "kopi"]
let hadir = [true, false]
print(nama)
print(umur)
print(aktif)
print(nilai[0])
print(kata[1])
print(hadir[0])
print(len(nilai))
```

```text
Rina
20
true
80
kopi
true
3
```

Array, aturan pentingnya:

- Indeks mulai dari **0**. Elemen pertama `nilai[0]`, kedua `nilai[1]`.
  Indeks terakhir selalu `len(nilai) - 1`.
- `len(xs)` menghitung jumlah elemen. Buat teks, `len` menghitung karakter
  Unicode (bagian 9).
- Isi array harus sejenis semua. `[1, false]` error.
- Literal array tidak boleh kosong: `[]` error karena compiler tidak tahu
  itu array apa.
- Array tidak bisa diubah isinya dan tidak bisa bersarang:
  `a[0] = 3` dan `[[1], [2]]` sama-sama ditolak. Mau "mengubah" array,
  bikin array baru (misalnya pakai `cumsum`, bagian 8).
- Indeks boleh hasil hitungan: `a[i + 1]` sah. Indeks di luar batas
  (termasuk negatif) menghentikan program saat jalan.

## 4. Operator

### Hitungan (`int`)

```gw
print(7 + 3)
print(7 - 10)
print(7 * 3)
print(7 / 2)
print(-7 / 2)
print(7 % 3)
print(-7 % 3)
print(2 + 3 * 4)
print((2 + 3) * 4)
```

```text
10
-3
21
3
-3
1
-1
14
20
```

- `/` itu pembagian bulat, dibulatkan **ke arah nol**: `7 / 2` = 3,
  `-7 / 2` = -3 (bukan -4). Sisa pecahannya dibuang.
- `%` sisa bagi: `7 % 3` = 1. Tandanya mengikuti angka kiri: `-7 % 3` = -1.
  Trik mengingat: `x % 2 == 0` artinya x genap.
- Bagi atau modulo dengan nol = program berhenti dengan error saat jalan.
- Urutan hitung seperti matematika: `*` `/` `%` duluan, baru `+` `-`.
  Ragu? Pakai kurung `()`, gratis dan jelas.
- `-x` membalik tanda. Angka terlalu besar sampai lewat batas int 64-bit
  juga berhenti dengan error overflow, tidak diam-diam jadi aneh.

### Perbandingan dan logika (hasilnya `bool`)

```gw
print(5 > 3)
print(5 == 5)
print(5 != 5)
print(10 >= 10)
print(9 <= 10)
print(true && false)
print(true || false)
print(!true)
```

```text
true
true
false
true
true
false
true
false
```

- `==` sama dengan, `!=` tidak sama, `>` `<` `>=` `<=` seperti biasa.
  Ingat: `=` itu mengisi variabel, `==` itu membandingkan. Beda satu `=`,
  beda arti.
- `&&` artinya DAN (dua-duanya harus benar), `||` artinya ATAU (salah satu
  benar cukup), `!` membalik: `!true` = `false`.
- `&&` dan `||` itu malas (short-circuit): kalau hasil sudah ketahuan dari
  sisi kiri, sisi kanan tidak dijalankan. `false && ...` langsung `false`,
  `true || ...` langsung `true`. Ini berguna buat jaga-jaga, misalnya
  cek `x != 0 && 10 / x > 2` aman dari bagi-nol.

Urutan kekuatan operator, dari paling kuat: kurung `()` → `-x`/`!x` →
`*` `/` `%` → `+` `-` → perbandingan → `&&` → `||` → ternari `? :`.
Tidak usah dihafal mati; yang penting ingat kali-bagi sebelum tambah-kurang,
dan kurung selalu menang.

## 5. Pilihan: `if`/`else` dan ternari `? :`

`if` memilih **jalan** (perintah mana yang dijalankan). Syaratnya wajib
`bool`.

```gw
let stok = 3
if stok == 0 {
  print("habis")
} else if stok < 5 {
  print("tipis")
} else {
  print("aman")
}
```

```text
tipis
```

- Kurung kurawal `{ }` wajib, syaratnya tanpa kurung biasa.
- `else if` bisa berantai sebanyak yang perlu, `else` terakhir opsional.
- `if 1 { ... }` error: 1 itu `int`, bukan `bool`. Tulis syaratnya lengkap,
  misalnya `if stok > 0`.

Ternari memilih **nilai**: `syarat ? nilaiKalauBenar : nilaiKalauSalah`.
Cocok buat mengisi variabel atau langsung di dalam `print`.

```gw
let stok = 3
let status = stok == 0 ? "habis" : stok < 5 ? "tipis" : "aman"
print(status)
print(stok > 0 ? "ada" : "kosong")
```

```text
tipis
ada
```

- Ternari bisa dirantai seperti di atas; bacanya dari kiri: "stok 0? habis.
  Kalau tidak, stok di bawah 5? tipis. Kalau tidak, aman."
- Dua cabang harus sejenis: `true ? 1 : "satu"` error.
- Cabang yang tidak terpilih tidak dijalankan, sama malasnya kayak `&&`.

Ingat bedanya: mau menjalankan perintah → `if`. Mau memilih nilai →
ternari.

## 6. Pengulangan: `for`, `range`, `while`

`for x in xs` mengelilingi isi array satu-satu. `x` berganti tiap putaran.

```gw
let nilai = [80, 90, 75]
for n in nilai {
  print(n)
}
```

```text
80
90
75
```

`range` bikin urutan angka. Batas akhir **tidak ikut**:

```gw
for i in range(3) { print(i) }
for i in range(2, 5) { print(i) }
print(len(range(2, 5)))
```

```text
0
1
2
2
3
4
3
```

- `range(3)` = 0, 1, 2. `range(2, 5)` = 2, 3, 4. Hafalkan: "mulai dari
  angka pertama, berhenti **sebelum** angka terakhir."
- `range` cuma naik. `range(5, 2)` kosong, tidak jalan sama sekali.
  Angka negatif boleh: `range(-2, 3)` = -2, -1, 0, 1, 2.
- Pola `for i in range(len(xs))` dipakai kalau butuh nomor indeksnya,
  misalnya buat dua array sejajar (`nama[i]` dan `nilai[i]`).
- Variabel loop cuma hidup di dalam loop. Pakai `i` sesudah loop selesai
  = error variabel tidak dikenal.

`while` mengulang selama syaratnya `bool` benar. Di dalam loop harus ada
yang berubah, kalau tidak muter selamanya.

```gw
let n = 3
while n > 0 {
  print(n)
  n -= 1
}
print("selesai")
```

```text
3
2
1
selesai
```

Pilih yang mana: tahu daftarnya/urutan angkanya → `for`. Berhentinya
tergantung keadaan yang berubah-ubah → `while`. Belum ada `break`/`continue`
di v0.1; atur syarat loop-nya dari awal.

## 7. Fungsi: `fn`

Fungsi itu alat yang dibikin sekali, dipakai berkali-kali. Pola paling
pendek: `fn nama(parameter: tipe) = hasil`.

```gw
fn luas(p, l: int) = p * l
fn sapa(nama: str) = "Halo, " + nama
print(luas(4, 5))
print(sapa("Rina"))
```

```text
20
Halo, Rina
```

- Parameter **wajib** ditulis tipenya. Parameter sejenis yang berurutan
  boleh digabung: `p, l: int` artinya dua-duanya `int`. Beda jenis pisah:
  `fn campur(nama: str, umur, tinggi: int)`.
- Tipe hasil biasanya tidak usah ditulis, compiler menyimpulkan sendiri
  (inferensi) dari ekspresi hasilnya. `luas` di atas ketahuan hasilnya
  `int`, `sapa` hasilnya `str`.
- Parameter array ditulis `[int]` dan sebagainya.

```gw
fn total(xs: [int]) = sum(xs)
fn jalan(xs: [int]) = cumsum(xs)
print(total([1, 2, 3]))
print(jalan([5, -8, 4]))
```

```text
6
[5, -3, 1]
```

Kalau logikanya lebih dari satu langkah, pakai bentuk blok `{ }` dan
`return` buat mengembalikan nilai:

```gw
fn kategori(nilai: int) -> str {
  if nilai >= 75 {
    return "lulus"
  }
  return "remedial"
}
print(kategori(80))
print(kategori(60))
```

```text
lulus
remedial
```

- `-> str` menulis tipe hasil secara eksplisit. Di bentuk blok boleh juga
  tidak ditulis dan biar diinferensi, tapi menulisnya bikin maksud jelas.
- Fungsi blok tanpa `return` nilainya kosong (void): cocok buat fungsi yang
  cuma `print`. Hasilnya tidak bisa disimpan/dihitung.

```gw
fn sapa(nama: str) {
  print("Halo, " + nama)
}
sapa("Rina")
```

```text
Halo, Rina
```

### Rekursi: fungsi memanggil dirinya

Rekursi wajib menulis tipe hasil (`-> int`), karena compiler tidak bisa
menebak hasil fungsi yang belum selesai didefinisikan.

```gw
fn faktorial(n: int) -> int = n < 2 ? 1 : n * faktorial(n - 1)
fn fib(n: int) -> int = n < 2 ? n : fib(n - 1) + fib(n - 2)
print(faktorial(5))
print(fib(10))
```

```text
120
55
```

Baca `faktorial` begini: "kalau n di bawah 2, hasilnya 1. Kalau tidak,
n kali faktorial n-1." Syarat berhenti (`n < 2`) itu wajib ada dan harus
tercapai; tanpa itu fungsi memanggil dirinya selamanya. Setiap panggilan
mengecilkan masalahnya (`n - 1`) sampai menyentuh syarat berhenti.

### `fn main()` atau langsung tulis perintah

Dua gaya, pilih satu, tidak boleh campur dalam satu file:

- Langsung tulis perintah di level atas (semua contoh panduan ini).
- Atau bungkus di `fn main() { ... }`, fungsi lain tetap di luar.

```gw
fn main() {
  print("dari main")
}
```

```text
dari main
```

Campur keduanya error: `use either top-level statements or fn main, not both`.

## 8. Reduksi: `sum`, `min`, `max`, `cumsum`, dan filter

Ini bagian paling hemat tokennya Gwejh Code. Pola ingatannya satu:

```text
sum(hasil for x in sumber if syarat)
     │      │        │        └─ opsional: cuma yang lolos syarat
     │      │        └─ array atau range yang dikelilingi
     │      └─ nama sementara buat tiap elemen
     └─ yang dijumlahkan dari tiap elemen (boleh x, -x, x*x, len(s), 1, ...)
```

```gw
let transaksi = [50, -20, 10]
print(sum(transaksi))
print(sum(x for x in transaksi if x > 0))
print(sum(-x for x in transaksi if x < 0))
print(min(transaksi))
print(max(transaksi))
print(cumsum(transaksi))
print(min(8, 2))
print(max(8, 2))
print(sum(x * x for x in range(1, 5)))
```

```text
40
60
20
-20
50
[50, 30, 40]
2
8
30
```

Baca satu-satu:

- `sum(transaksi)` jumlah semua: 50 + (-20) + 10 = 40.
- `sum(x for x in transaksi if x > 0)` cuma yang positif: 50 + 10 = 60.
  Yang tidak lolos filter dilewati, ekspresi hasilnya tidak dihitung.
- `sum(-x for x in transaksi if x < 0)` membalik tanda yang negatif:
  -(-20) = 20. Pola ini dipakai di contoh stok buat menghitung terjual.
- `min`/`max` dari array: terkecil/terbesar. Dua angka juga bisa:
  `min(8, 2)` = 2, `max(8, 2)` = 8.
- `cumsum` jumlah kumulatif, hasilnya array baru: [50, 50-20, 30+10].
- `sum(x * x for x in range(1, 5))` = 1+4+9+16 = 30.

Trik menghitung jumlah yang lolos syarat: jumlahkan angka 1.

```gw
let nilai = [60, 75, 90, 40]
print(sum(1 for n in nilai if n >= 75))
print(sum(n for n in nilai if n >= 75))
```

```text
2
165
```

Reduksi juga jalan di array teks, asal hasil ekspresinya `int`:

```gw
let kata = ["teh", "kopi", "susu"]
print(max(len(s) for s in kata))
print(sum(len(s) for s in kata if len(s) > 3))
```

```text
4
8
```

Kasus kosong: `sum` dari yang tidak ada yang lolos = 0, aman. Tapi `min`/
`max` dari urutan kosong menghentikan program (`min/max of empty sequence`)
karena tidak ada jawaban yang masuk akal. Ragu bisa kosong? Jaga pakai
ternari atau `max(0, ...)` hanya kalau urutannya memang tidak kosong —
`max(0, max(xs))` tetap error kalau `xs` hasil filternya kosong.

Rata-rata tidak ada fungsi khususnya, dan hasilnya bulat karena `int`:
`sum(nilai) / len(nilai)`. Untuk [80, 90, 75] hasilnya 81 (245/3 dibulatkan
ke bawah ke arah nol), bukan 81,67.

## 9. String (teks)

- `+` menyambung dua teks: `"Halo, " + nama`.
- Angka/`bool` tidak bisa langsung ditempel ke teks. Ubah dulu pakai
  `str(...)`: `str(20)` jadi `"20"`, `str(true)` jadi `"true"`.
  `str` juga menerima teks (dikembalikan apa adanya), tapi tidak array.
- `len(teks)` menghitung karakter Unicode, bukan byte: emoji dan huruf
  beraksen dihitung satu-satu.
- Teks bisa dibandingkan sama/tidak sama pakai `==`/`!=`, tapi tidak bisa
  diurutkan pakai `<`/`>`.
- Teks tidak bisa diindeks per huruf (`s[0]` error) dan tidak bisa
  di-`for` per huruf di v0.1.

```gw
let nama = "Rina"
print("Halo, " + nama + "!")
print("umur=" + str(20))
print(str(true))
print(len("halo"))
print(len("é🌱"))
print(nama == "Rina")
```

```text
Halo, Rina!
umur=20
true
4
2
true
```

Karakter khusus di dalam teks ditulis pakai garis miring terbalik:
`\n` baris baru, `\t` tab, `\"` tanda kutip, `\\` garis miring itu sendiri.

```gw
print("a\tb")
print("dia bilang \"halo\"")
print("back\\slash")
```

```text
a	b
dia bilang "halo"
back\slash
```

Pola yang paling sering dipakai, hafalkan: label + `str(angka)`, misalnya
`print("Total: Rp" + str(total))`.

## 10. Error: cara baca diagnostiknya

Error itu bukan musuh, itu petunjuk alamat. Formatnya selalu:

```text
<file>:<baris>:<kolom> <kode> <pesan>
```

Contoh nyata. Program ini sengaja salah:

```text
print(2 + false)
```

Dicek pakai `./gw check`, jawabannya:

```text
<stdin>:1:9 E213 cannot apply '+' to int and bool
```

Baca dari kiri: di file `<stdin>` (karena diketik lewat pipa, bukan file),
baris 1, kolom 9 — kolom 9 itu posisi tanda `+`. Kode `E213`, pesannya
"tidak bisa menerapkan '+' ke int dan bool". Masuk akal: 2 itu angka,
`false` itu benar/salah, tidak bisa ditambah.

Cara baca 4 langkah tiap kena error:

1. **Ke alamatnya dulu**: buka baris dan kolom yang disebut. Kolom menghitung
   karakter, mulai dari 1.
2. **Baca pesannya pelan-pelan**: biasanya menyebut yang diharapkan
   (`expected`) dan yang ditemukan (`got`).
3. **Cek tipe dua sisi** operator/parameter yang ditunjuk. Sembilan dari
   sepuluh error pemula itu campur tipe atau lupa `str(...)`.
4. **Perbaiki satu, cek lagi**. Compiler melaporkan satu error pertama;
   sesudah beres mungkin muncul error berikutnya, itu normal.

Dua keluarga kode: `E...` ketahuan saat `check` sebelum program jalan,
`R...` baru kejadian saat program jalan (runtime).

| Kode | Arti | Contoh pemicu |
|---|---|---|
| `E205` | variabel tidak dikenal | `print(hilang)`, lupa `let`, pakai variabel loop di luar loop |
| `E206` | fungsi tidak dikenal | salah ketik nama fungsi |
| `E207` | jumlah argumen salah | `print(1, 2)` |
| `E208` | fungsi rekursif belum ada `-> tipe` | `fn f(n: int) = ... f(n-1)` |
| `E211` | tipe tidak sesuai harapan | `if 1`, `[1, false]`, cabang ternari beda jenis |
| `E213` | operator tidak cocok buat tipenya | `2 + false`, `"a" < "b"` |
| `E214` | array kosong tidak ketahuan tipenya | `let kosong = []` |
| `E203` | array bersarang belum didukung | `[[1], [2]]` |
| `E204` | nama sudah dipakai | `let x` dua kali, pakai nama bawaan |
| `E215` | diharapkan array, dapatnya lain | `for c in "abc"`, `s[0]` |
| `E_PARSE` | bentuk tulisannya salah | lupa `:` di parameter, `let x: int` |
| `E_LEX` | karakter tidak dikenal | emoji di luar string |
| `R001` | overflow int 64-bit | hasil hitungan kelewat besar |
| `R002` | bagi/modulo nol | `1 / 0`, `5 % 0` |
| `R003` | indeks di luar batas | `a[2]` padahal isinya 2, `a[-1]` |
| `R005` | `min`/`max` dari urutan kosong | filter tidak meloloskan apa-apa |

Error runtime juga menyebut alamat operatornya, contoh `print(1 / 0)`:

```text
<stdin>:1:9 R002 division by zero
```

Kolom 9 lagi-lagi posisi `/`-nya. Jadi kebiasaan baiknya: sebelum `run`,
biasakan `check` dulu; error `E` beres tanpa menjalankan apa-apa.

## 11. Perintah `gw`

Semua dijalankan dari folder proyek ini (yang ada file `gw`-nya).

| Perintah | Gunanya |
|---|---|
| `./gw --version` | cek versi, sekarang `Gwejh Code 0.1.0` |
| `./gw eval 'ekspresi'` | jalankan potongan pendek, tampilkan nilai terakhir |
| `./gw check file.gw` | cek tipe/sintaks saja, tidak menjalankan |
| `./gw run file.gw` | compile lalu jalankan |
| `./gw build file.gw -o nama` | bikin executable mandiri bernama `nama` |
| `./gw guide` / `./gw guide --mini` | ringkasan sintaks buat AI (182 / 88 token) |

```sh
./gw --version
./gw eval 'sum(x * x for x in range(1, 5))'   # 30
./gw check examples/stock.gw
./gw run examples/stock.gw
./gw build examples/stock.gw -o stok
./stok
```

Hal-hal yang perlu diingat:

- `eval` mencetak nilai ekspresi terakhir kalau ada. `print` di dalam
  `eval` juga jalan seperti biasa.
- `check` yang benar itu **diam** dan kode keluarnya 0. Diam artinya lulus,
  bukan macet. Salah: satu diagnostik ke stderr, kode keluar bukan 0.
- `check --json` memberi diagnostik terstruktur (`file`, `line`, `column`,
  `code`, `message`); yang benar menjawab `{"ok":true}`. Ini buat alat/AI.
- `check --lib` menerima kumpulan `fn` saja tanpa titik masuk, buat ngecek
  fungsi bantuan yang belum dipakai program utama.
- Nama file `-` artinya baca dari stdin: `printf 'print(2 + 3)\n' | ./gw check -`.
- `build` tanpa `-o` memakai nama dasar file sumber di folder saat ini.
  Hasilnya satu executable statis; salin file itu saja ke Linux x86-64 lain
  dan langsung jalan, tidak butuh `gw`. `--release` memakai `cc -O2`
  eksternal, bukan syarat build biasa.
- `run`/`eval` membuat executable sementara di `$TMPDIR` atau `/tmp`.
  Ini **bukan sandbox** — jalankan hanya kode yang dipercaya.

Alur kerja harian yang enak: tulis → `./gw check file.gw` → `./gw run
file.gw` → kalau sudah puas `./gw build file.gw -o nama`.

## 12. Contoh nyata buat dibaca dan diubah-ubah

Di folder `examples/` ada enam program utuh. Baca, jalankan, lalu ubah
angkanya dan tebak outputnya sebelum menjalankan lagi.

| File | Isinya | Yang dilatih |
|---|---|---|
| [cashier.gw](examples/cashier.gw) | total belanja + gratis ongkir | `fn`, `if`/`else`, `str` |
| [recap.gw](examples/recap.gw) | terjual vs penjualan bersih | `fn main`, blok + `return`, `for` |
| [stock.gw](examples/stock.gw) | sisa stok dan pesan lagi | reduksi filter, ternari, `cumsum`-an |
| [student-grades.gw](examples/student-grades.gw) | nilai kelas, kategori A–D, lulus | array sejajar, ternari berantai, hitung lolos filter |
| [voucher.gw](examples/voucher.gw) | penjualan voucher WiFi per hari | `fn` pendapatan, `sum`/`max`, peringatan stok |
| [schedule.gw](examples/schedule.gw) | jadwal belajar seminggu | `cumsum`, cari indeks terlama pakai loop |

Contoh outputnya:

```sh
./gw run examples/student-grades.gw
./gw run examples/voucher.gw
./gw run examples/schedule.gw
```

```text
Lia: 92 (A)
Adi: 75 (B)
Rina: 88 (B)
Bima: 58 (D)
Rata-rata: 78
Tertinggi: 92
Terendah: 58
Lulus (>=75): 3 dari 4
Terjual: 50 kode
Pendapatan: Rp250000
Sisa kode: 5
Hari terlaris: 15 kode
Cetak kode lagi!
Total: 255 menit
Rata-rata: 51 menit/hari
[45, 75, 135, 165, 255]
Terlama: Jumat (90 menit)
Hari >= 60 menit: 2
```

## 13. Batas v0.1 (biar tidak kaget)

- Satu file saja: belum ada modul/impor, belum ada input dari pemakai,
  belum ada baca-tulis file. Semua data ditulis di dalam program.
- Belum ada float. Rata-rata dan bagi-bagian hasilnya selalu bulat.
- Array: sejenis, tidak kosong literalnya, tidak bersarang, isinya tidak
  bisa diubah. Teks: tidak bisa diindeks/di-loop per huruf.
- Belum ada `break`/`continue`; atur syarat loop dari awal.
- `range` cuma naik dan batas akhir tidak ikut.
- `int` 64-bit: overflow, bagi nol, indeks keluar batas, dan `min`/`max`
  kosong menghentikan program dengan alamat errornya.
- Target Linux x86-64. Menyambung string berulang-ulang di loop panjang
  bisa membuat memori terus bertambah (arena dibersihkan saat program
  selesai) — buat program kecil ini tidak masalah.
- `print` satu nilai per panggilan.

Kalau butuh yang belum ada, itu bukan salahmu — memang batas prototipe 0.1.
Catat kebutuhannya, jangan diakali pakai sintaks karangan.

## 14. Lembar ringkasan 1 halaman

Program di bawah ini merangkum hampir semuanya dan beneran jalan. Hafalkan
polanya baris per baris, bukan huruf per huruf.

```gw
// fn: parameter wajib tipe, hasil diinferensi; rekursi wajib -> tipe
fn total(harga, jumlah, diskon: int) = harga * jumlah - diskon
fn status(stok: int) = stok == 0 ? "habis" : stok < 5 ? "tipis" : "aman"
fn faktorial(n: int) -> int = n < 2 ? 1 : n * faktorial(n - 1)

let transaksi = [50, -20, 10]              // [int], indeks dari 0
let masuk = sum(x for x in transaksi if x > 0)
print(masuk)                               // 60
print(cumsum(transaksi))                   // [50, 30, 40]
print(min(transaksi))                      // -20
print(max(0, max(transaksi)))              // 50
print(status(3))                           // tipis
print(total(12000, 3, 5000))               // 31000
print(faktorial(5))                        // 120
print("len=" + str(len("halo")))           // len=4

let n = 0
for x in transaksi { if x > 0 { n += x } }
while n > 0 { n -= 10 }
print(n)                                   // 0
print(sum(x * x for x in range(1, 5)))     // 30
```

```text
60
[50, 30, 40]
-20
50
tipis
31000
120
len=4
0
30
```

Pengingat super ringkas:

```text
let bikin, = ubah, += tambah-simpan     if pilih jalan, ?: pilih nilai
for kelilingi, while selama benar       fn alat, return hasil blok
sum saring-jumlah, cumsum jalan terus   str(angka) sebelum ditempel teks
range(a, b) berhenti sebelum b          indeks mulai 0, terakhir len-1
check dulu baru run                     error = file:baris:kolom kode pesan
```

Perintah: `eval` potongan pendek · `check` cek saja · `run` jalankan ·
`build -o nama` bikin executable · `guide [--mini]` ringkasan buat AI.

## 15. Latihan kecil (jawaban di bawahnya)

Kerjakan dulu tanpa ngintip. Simpan tiap jawaban ke file atau pakai
`./gw eval` kalau pendek.

1. Harga 15000, beli 4. Cetak totalnya pakai variabel.
2. Jumlahkan bilangan genap dari 1 sampai 10 pakai reduksi filter.
3. Bikin `fn diskon(harga, persen: int)` yang mengembalikan harga sesudah
   diskon persen. Tes: diskon 25% dari 200000.
4. Dari `["teh", "kopi", "air", "susu"]`, hitung berapa kata yang
   panjangnya lebih dari 3 huruf.
5. Bikin fungsi rekursif `pangkat(a, n)` dan cetak 2 pangkat 10.
6. Perbaiki yang error ini: `print("umur: " + 20)`.
7. Dari suhu `[30, 32, 29, 35]`, cetak selisih tertinggi dan terendah.
8. Hitung 5 faktorial pakai `while` (tanpa fungsi rekursif).

<details>
<summary>Jawaban — buka sesudah nyoba</summary>

1.
```gw
let harga = 15000
let jumlah = 4
print(harga * jumlah)
```
Output: `60000`

2.
```gw
print(sum(x for x in range(1, 11) if x % 2 == 0))
```
Output: `30` (2+4+6+8+10). Ingat `range(1, 11)` berhenti sebelum 11.

3.
```gw
fn diskon(harga, persen: int) = harga - harga * persen / 100
print(diskon(200000, 25))
```
Output: `150000`

4.
```gw
let kata = ["teh", "kopi", "air", "susu"]
print(sum(1 for s in kata if len(s) > 3))
```
Output: `2` (kopi dan susu).

5.
```gw
fn pangkat(a, n: int) -> int = n == 0 ? 1 : a * pangkat(a, n - 1)
print(pangkat(2, 10))
```
Output: `1024`. Syarat berhentinya `n == 0`.

6. Angka harus diubah jadi teks dulu pakai `str(...)`:
```gw
print("umur: " + str(20))
```
Output: `umur: 20`

7.
```gw
let suhu = [30, 32, 29, 35]
print(max(suhu) - min(suhu))
```
Output: `6`

8.
```gw
let n = 5
let hasil = 1
while n > 1 {
  hasil *= n
  n -= 1
}
print(hasil)
```
Output: `120`

</details>

Selesai. Kalau semua latihan bisa ditulis ulang tanpa ngintip dan error
sudah tidak bikin panik, kamu sudah pegang Gwejh Code 0.1. Langkah
berikutnya: ubah-ubah enam contoh di `examples/` jadi versi kebutuhanmu
sendiri.

## 16. Gwejh Code 0.2 — fondasi program besar

Versi 0.2 menambah fondasi menuju library besar seperti whatsmeow:

- **Modul**: `import "lib.gw"` di baris atas. File yang diimpor hanya boleh
  berisi fungsi (dan import lain), bukan pernyataan lepas atau `main`.
  Setiap file dimuat sekali, siklus import aman.
- **Bytes**: tipe `bytes` untuk data biner. `bytes("teks")`, `unhex("00ff")`,
  `hex(b)`, `len(b)`, `b[0]` (nilai byte), `b1 + b2`, `append(b, 0xab)`,
  `slice(b, awal, akhir)`, `print(b)` mencetak hex.
- **Bitwise**: `&`, `|`, `^`, `~`, `<<`, `>>`, literal hex `0xff`,
  dan `&=`, `|=`, `^=`, `<<=`, `>>=`.
- **Array tumbuh**: `append(xs, nilai)` mengembalikan array baru.
- **Input/output**: `args()` argumen program (`gw run file.gw -- a b`),
  `input()` baca satu baris stdin, `env("NAMA")`, `read_file`/`write_file`/
  `append_file`/`read_bytes`/`write_bytes`/`exists`, `exit(kode)`,
  `now()`, `sleep_ms(n)`, `int("123")`.
- **Teks**: `contains`, `starts_with`, `ends_with`, `index_of`, `substr`.
- **TCP**: `tcp_connect(host, port)`, `tcp_listen(port)`, `tcp_accept(fd)`,
  `tcp_send(fd, bytes)`, `tcp_recv(fd, maks)`, `tcp_close(fd)`.
  Handle adalah fd; `-1` berarti gagal.
- **Kripto**: `sha256`, `sha512`, `hmac_sha256`, `hkdf_sha256`,
  `aes_gcm_encrypt`/`aes_gcm_decrypt` (hasil enkripsi = cipher + tag 16 byte),
  `aes_cbc_encrypt`/`aes_cbc_decrypt` (padding PKCS7),
  `x25519_secret`/`x25519_public`/`x25519_shared`, `rand_bytes(n)`.

Contoh:

```gw
let kunci = x25519_secret()
print(hex(x25519_public(kunci)))
print(hex(sha256(bytes("abc"))))
```

Modul whatsmeow yang sudah terporting ada di folder `whatsmeow/`;
status lengkapnya di `whatsmeow/STATUS.md`. Record dan map menyusul
di 0.3 (bab 17), lalu float, dekripsi aman, file atomik, dan event
loop di 0.4 (bab 18), zlib/gzip + arena di 0.5 (bab 19).

## 17. Gwejh Code 0.3 — record dan map

**Record** itu cetakan data bernama, seperti struct di Go. Deklarasikan
sekali di level atas, lalu buat isinya dengan menyebut semua field:

```gw
record Jid { user: str, server: str, device: int }

let j = Jid{user: "62812", server: "s.whatsapp.net", device: 0}
print(j.user)          // 62812
j.device += 1          // field bisa diubah
print(j)               // Jid{user: 62812, server: s.whatsapp.net, device: 1}
print(j == Jid{user: "62812", server: "s.whatsapp.net", device: 1})  // true
```

Field yang kurang, dobel, atau salah nama langsung ditolak saat `check`
dengan pesan yang menyebut field-nya. Record bisa jadi tipe parameter dan
hasil fungsi (`fn label(j: Jid) = j.user`), bisa diimpor dari file lain,
dan boleh rekursif lewat array/map — ini pola node WhatsApp:

```gw
record Node { tag: str, attrs: {str: str}, kids: [Node], data: bytes }
let node = Node{tag: "iq", attrs: {"id": "abc"}, kids: [], data: bytes("")}
node.kids = append(node.kids, Node{tag: "pair", attrs: {}, kids: [], data: bytes("")})
print(node.kids[0].tag)   // pair
```

**Map** itu kamus kunci teks ke nilai sejenis, ditulis `{str:T}`:

```gw
let attrs = {"id": "abc", "type": "result"}
attrs["from"] = "62812@s.whatsapp.net"   // tambah / timpa
print(attrs["id"])                       // abc
print(len(attrs))                        // 3
print(map_has(attrs, "id"))              // true
print(map_get(attrs, "x", "-"))          // -  (bawaan kalau kunci tidak ada)
for k in attrs { print(k) }              // id, type, from (urutan sisipan)
print(map_keys(attrs))                   // [id, type, from]
print(map_del(attrs, "type"))            // true
```

Map kosong tidak bisa ditebak tipenya, jadi beri anotasi:
`let m: {str:int} = {}`. Membaca kunci yang tidak ada menghentikan program
dengan error `R009 map has no key '...'` plus lokasi barisnya — pakai
`map_get`/`map_has` kalau kuncinya belum tentu ada.

Penting: record dan map itu **referensi bersama**. `let alias = j` tidak
menyalin; mengubah `alias.device` mengubah `j.device` juga, dan fungsi yang
menerima record bisa mengubah isinya. Array tetap tidak bisa diubah isinya
(`xs[0] = 1` ditolak) — pakai `append` lalu simpan hasilnya, seperti
`node.kids = append(...)` di atas. `print`, `str`, dan `==` bekerja untuk
record/map/array sekaligus isinya.

## 18. Gwejh Code 0.4 — float, dekripsi aman, file atomik, event loop

Empat tambahan buat kebutuhan client whatsmeow penuh.

**Float** itu bilangan pecahan 64-bit (`float`). Tulis `1.5`, `2e3`,
`1.25e-2`. Operasinya `+ - * / %` dan perbandingan, bisa disimpan di
array/record/map, dan `sum`/`min`/`max`/`cumsum` menerima `[float]`:

```gw
let suhu: float = 36.5
print(suhu + 0.5)              // 37.0
print(7.0 / 2.0)               // 3.5
print(float(3) + float("2.5")) // 5.5
print(int(-2.9))               // -2, dipotong ke arah nol
print(sum([1.5, 2.5]))         // 4.0
print(1.0 / 0.0)               // inf — float tidak abort saat bagi nol
```

`int` dan `float` **tidak dicampur otomatis**: `1.5 + 1` ditolak saat
check, ubah dulu pakai `float(1)`. Literal oktal juga baru: `0o600`
nilainya 384, enak buat izin file.

**Dekripsi aman**: `aes_gcm_decrypt` lama menghentikan program kalau
auth gagal — jelek buat client yang menerima data dari jaringan.
Varian `_try` mengembalikan `[bytes]`: kosong `[]` kalau gagal apa pun
(auth, padding, panjang salah, kunci salah), berisi satu elemen kalau
berhasil (isinya boleh kosong, itu tetap berhasil):

```gw
let hasil = aes_gcm_decrypt_try(kunci, nonce, cipher, aad)
if len(hasil) == 0 {
  print("gagal dekripsi, program tetap hidup")
} else {
  print(str(hasil[0]))
}
```

`aes_cbc_decrypt_try(kunci, iv, cipher)` bentuknya sama.

**File atomik** buat menyimpan sesi: pembaca tidak boleh melihat file
setengah jadi, dan izinnya harus persis (mis. `0o600`):

```gw
print(make_dir("data/sub"))                              // true, induk dibuat juga
print(write_bytes_atomic("data/sub/store.bin", data, 0o600)) // true
print(file_mode("data/sub/store.bin"))                   // 384
print(chmod_file("data/sub/store.bin", 0o640))           // true
print(rename_file("data/sub/store.bin", "data/sub/store2.bin")) // true
print(delete_file("data/sub/store2.bin"))                // true
print(file_mode("data/sub/store2.bin"))                  // -1, sudah tidak ada
```

Di balik layar: tulis ke berkas temp di folder yang sama, `fsync`,
pasang mode, `rename` menimpa target, `fsync` folder. Kalau gagal,
hasilnya `false` dan temp-nya dibersihkan. Ada juga
`write_file_atomic(path, teks, mode)` buat teks.

**Event loop, bukan thread**: arena dan record/map bersama tidak aman
diakses banyak thread, jadi konkurensinya satu thread yang menunggu
banyak fd sekaligus sambil mengurus timer:

```gw
let listener = tcp_listen(0)
let port = tcp_port(listener)                    // port ephemeral yang dipilih OS
let klien = tcp_connect_timeout("127.0.0.1", port, 2000)
let server = tcp_accept(listener)

print(tcp_poll(server, 150))                     // 0 = timeout, tidak ada data
print(tcp_send(klien, bytes("halo")))            // 4
print(fd_poll([server], 1000))                   // [1] = siap dibaca
print(str(tcp_recv_timeout(server, 64, 0)))      // halo
print(tcp_send_nb(klien, bytes("lagi")))         // byte terkirim; 0 = would-block
print(fd_poll_write([klien], 1000))              // [1] = siap ditulis
```

Aturan mainnya:

- `fd_poll(fds, ms)` / `fd_poll_write(fds, ms)` mengembalikan `[int]`
  flag per fd: `1` siap, `0` timeout, `-1` error/putus.
  `tcp_poll(fd, ms)` versi satu fd. Timeout `< 0` tunggu selamanya,
  `0` langsung kembali.
- `tcp_recv_timeout(fd, maks, ms)` mengembalikan bytes kosong saat
  timeout, EOF, atau error — bedakan pakai `tcp_poll` dulu: poll `0`
  berarti timeout, poll `1` lalu recv kosong berarti lawan menutup.
- `tcp_send_nb(fd, data)` mengirim sebanyak yang muat sekarang juga
  (bisa sebagian); sisanya antrekan sendiri dan coba lagi saat
  `fd_poll_write` bilang siap. `-1` berarti error.
- `tcp_connect_timeout(host, port, ms)` tidak menggantung selamanya;
  `tcp_set_nonblocking(fd, true/false)` mengatur flag fd;
  `now_ms()` jam monotonik buat menghitung deadline.
- Pola client: timeout poll = jarak ke timer terdekat (mis. keepalive
  berikutnya), layani semua fd yang siap, ulangi. Satu socket WhatsApp
  plus timer memang pas di model ini; tidak ada thread.

Catatan jujur: runtime masih arena — alokasi di loop yang hidup lama
terus bertambah sampai program selesai. Buat client yang jalan
berhari-hari itu dibereskan di v0.5 (bagian 19) dengan mark/reset
eksplisit, bukan GC.

---

## 19. Gwejh Code 0.5 — zlib/gzip dan arena mark/reset

Dua kebutuhan client whatsmeow: node yang datang terkompresi zlib,
appstate yang dipulihkan dari gzip, dan proses yang hidup lama tanpa
memori membengkak.

**Kompresi** bentuknya sama seperti `decrypt_try`: hasilnya
`[bytes]`, kosong `[]` kalau gagal apa pun, satu elemen kalau
berhasil. Data rusak tidak menghentikan program:

```gw
let packed = zlib_compress(bytes("halo dunia"))[0]
print(hex(packed))                         // 789ccb48ccc9574829cdcb4c040014f103d6
print(str(zlib_decompress(packed, 1000)[0]))   // halo dunia
print(len(zlib_decompress(packed, 5)))     // 0, hasil 10 byte lewat cap 5
let gz = gzip_compress(bytes("halo dunia"), 9)[0]
print(str(gzip_decompress(gz, 1000)[0]))   // halo dunia
print(len(zlib_decompress(bytes("rusak"), 1000)))  // 0, program tetap hidup
```

Aturan mainnya:

- `zlib_compress(data[, level])` / `gzip_compress(data[, level])`,
  level 0..9 (bawaan 6; 0 = tanpa kompresi). Level di luar itu
  hasilnya `[]`.
- `zlib_decompress(data[, max_output])` /
  `gzip_decompress(data[, max_output])`. Angka kedua itu **cap**
  ukuran hasil, bawaan 64 MiB. Buat data dari jaringan selalu sebut
  cap-nya: itulah penjaga zip-bomb, hasil yang lebih besar dari cap
  ditolak sebagai `[]` tanpa mengalokasi sebesar itu.
- Checksum (Adler-32 zlib, CRC-32 gzip), data terpotong, dan sampah
  sesudah stream semuanya `[]`. Gzip multi-member dan header berisi
  nama/komentar diterima; zlib ber-dictionary preset ditolak.
- Formatnya standar: hasil Gwejh bisa dibaca Python `zlib`/`gzip`
  dan sebaliknya (diuji dengan vektor Python). Kompresornya memakai
  Huffman tetap, jadi rasionya kalah dari Python pada data yang
  sangat berulang — cukup buat node, bukan buat arsip.

**Arena mark/reset** buat loop yang hidup lama. Ingat: ini **bukan
GC**. `arena_mark()` menandai posisi arena, `arena_reset(mark)`
membebaskan semua yang dialokasi sesudah tanda itu:

```gw
let total = 0                    // state lama: sebelum mark
let i = 0
while i < 3 {
  let mark = arena_mark()
  let sementara = "pesan-" + str(i) + "-yang-panjang-sekali"
  total += len(sementara)        // yang disimpan cuma int
  print(arena_reset(mark))       // true, sementara dibebaskan
  i += 1
}
print(total)
print(arena_used() >= 0)         // byte arena yang sedang terpakai
```

Peringatan kerasnya: sesudah `arena_reset`, **semua** nilai yang
dibuat sesudah mark — teks, bytes, array, record, map, termasuk yang
disimpan ke record/map lama — sudah dibebaskan dan tidak boleh
dipakai lagi. Pola amannya persis contoh di atas: state berumur
panjang dibuat sebelum loop, tiap iterasi ambil mark, proses satu
pesan, simpan hanya angka atau kirim responsnya, lalu reset. Mark
yang sudah dipakai atau tidak dikenal mengembalikan `false`, bukan
crash. Tanpa reset, arena tetap dibersihkan saat program selesai
seperti dulu.

Di balik layar v0.5 juga mengurangi bocor arena per pesan: buffer
terima TCP sekarang hanya menyimpan byte yang benar-benar diterima
(dulu buffer 64 KiB ditahan utuh per paket), internal map dibebaskan
saat tumbuh/dihapus, dan temporer seperti path file tidak lagi masuk
arena. Yang belum ada: GC penelusur — `append` berulang tetap
menyalin array lama, jadi loop tanpa reset tetap menumbuhkan arena.

**whatsmeow-nya sendiri** sekarang sudah jauh: di `whatsmeow/` ada
token/JID/binary node, Noise + pairing, Signal + store, protobuf +
60 skema hasil generate, TLS 1.3 + websocket, client event-loop,
kirim/terima pesan, grup/user/newsletter/media, appstate, types/
events, argo subset, armadillo/sendfb, HTTP, GraphQL, dan reporting.
Semuanya bisa satu program — sisi features namanya `WmF*`/`wm_f_*`
supaya tidak tabrakan dengan `types_node.gw`, dan `node_bridge.gw`
mengonversi kedua model node-nya. Coba:

```sh
./gw run whatsmeow/integration_test.gw
```

Yang **belum**: login/konek WhatsApp asli (semua tes mock/lokal),
codec argo penuh, SQL sqlstore, root store TLS/ECDSA, HTTP/2, dan
GC penelusur. Inventaris jujurnya di `whatsmeow/STATUS.md`.

---

## 20. Gwejh Code 0.6 — `const` dan kecepatan (2026-12-28)

Konstanta global ditulis sekali di atas, dipakai tanpa tanda kurung:

```gw
const limit = 10
const server: str = "s.whatsapp.net"
const alias = limit
print(limit + alias)
print(server)
```

Aturannya:

- Nilai `const` wajib literal `int`/`float`/`bool`/`str` (boleh negatif),
  atau merujuk `const` lain. Tidak boleh hasil hitungan atau panggilan
  fungsi — jadi compiler bisa menempelkan nilainya langsung di setiap
  pemakaian (inline), tanpa panggilan fungsi dan tanpa penyimpanan.
- `const` tidak bisa diubah: `limit = 20` error `E219`.
- Nama `const` tidak boleh tabrakan dengan fungsi, record, variabel,
  atau builtin.
- File yang di-`import` boleh mendeklarasikan `const`, sama seperti
  fungsi dan record.

Jangan bikin konstanta pakai fungsi (`fn limit() = 10` lalu
`limit()`): itu panggilan fungsi tiap pemakaian dan membingungkan
pembaca. Pakai `const`.

Soal kecepatan, tiga perbaikan besar masuk bareng `const`:

1. `append` array dan gabung string/bytes (`s = s + "..."`,
   `append(bytes, b)`) sekarang tumbuh berlipat (amortized): membangun
   nilai di loop tidak lagi menyalin seluruh nilai tiap langkah.
   Semantik immutable tetap dijaga — alias lama tidak ikut berubah.
2. Fungsi yang tidak terjangkau dari `main` tidak lagi dikirim ke
   compiler C, jadi `import` library besar tidak membuat build lambat
   kalau yang dipakai cuma sedikit.
3. `const` inline seperti di atas.

Pola lama tetap berlaku: program event-loop panjang pakai
`arena_mark()`/`arena_reset()` di akhir tiap iterasi.

## 21. Gwejh Code 0.7 — FFI `extern` dan `len` O(1) (2026-12-29)

`len(teks)` tidak lagi menghitung ulang isi string: jumlah
codepoint-nya disimpan di dalam nilai string saat dibuat, jadi
`len` selalu secepat membaca satu angka, sepanjang apa pun teksnya.

FFI artinya memanggil fungsi C dari library sistem:

```gw
extern "m" fn sqrt(x: float) -> float
extern "SDL2" fn SDL_Init(flags: int) -> int
extern "SDL2" fn SDL_Quit()
print(sqrt(144.0)) // 12.0
```

- `"m"`/`"SDL2"` nama library-nya; tanpa nama berarti libc
  (`extern fn strcmp(a, b: str) -> int`).
- Tipe yang boleh: `int`, `float`, `bool`, `str`, return boleh
  `void`. Pointer/struct/varargs/callback belum bisa.
- Program yang memanggil `extern` butuh `cc` + library-nya di mesin
  build dan hasilnya dinamis, tidak standalone seperti biasanya.
  Contoh lengkap: `examples/ffi-sdl.gw`.

## 22. Gwejh Code 0.8 — fondasi modern (2026-12-29)

Versi ini menjawab kritik "basic function-nya mana": array, OOP,
rest, ternari, pipe, regex — plus fondasi lain yang ketinggalan.
Contoh lengkap yang bisa dijalankan: `examples/foundations.gw`.

### Method pada record (OOP-lite)

```gw
record User {
    name: str,
    age: int = 0,
    fn greet(prefix: str = "halo") -> str = prefix + " " + self.name
}
let u = User{name: "Rina"}   // age memakai default 0
print(u.greet())               // halo Rina
```

- `self` = record-nya sendiri. Tidak ada `class` dan tidak ada
  inheritance: gabungkan record di dalam record (komposisi), itu
  lebih gampang dilacak AI dan manusia.
- Field boleh punya default literal; field tanpa default wajib diisi.

### Rest, spread, pipe, default argumen

```gw
fn total(...nums: int) -> int = sum(nums)
print(total(1, 2, 3))        // 6
print(total(...[4, 5]))      // 9, spread array ke rest
let xs = [0, ...[1, 2], 3]   // spread di array literal
fn sapa(nama: str, salam: str = "halo") = salam + " " + nama
print("  rina " |> trim() |> upper())  // pipe: kiri masuk argumen pertama
```

### Optional `T?`, result `T!`, enum, match

```gw
let maybe: int? = none
print(maybe ?? 42)                    // 42
let user: User? = u
print(user?.name ?? "-")              // ?. aman kalau none
if let name = user?.name { print(name) }

fn parse_age(text: str) -> int! {
    let n = parse_int_try(text)
    if len(n) == 0 { return err("bukan angka") }
    return ok(n[0])
}
if ok age = parse_age("33") { print(age) }
```

`try expr` di dalam fungsi `-> T!` meneruskan error otomatis.
Enum: `enum Status { Pending, Done }`, pakai `Status.Done`,
pilih jalan pakai `match x { case Status.Done { } else { } }`
(tidak ada fallthrough, tidak perlu `break`).

### Tuple, destructuring, function value, comprehension

```gw
let pair = (1, "satu")
let (num, word) = pair
let [a, b] = [10, 20]
let {name, age} = u
fn double(x: int) -> int = x * 2
let cb: fn(int) -> int = double
print(cb(21))
let inc = fn(x: int) -> int = x + 1   // lambda, tanpa capture
print([x * 2 for x in [1, 2, 3] if x > 1])
for i, x in ["a", "b"] { print(i, x) }
```

Lambda tidak menangkap variabel luar (state lewat record konteks) —
itu yang membuatnya aman di arena dan gampang dilacak. `break` dan
`continue` sekarang ada. `"halo ${name}"` interpolasi string,
`format("{} + {}", 1, 2)` format posisional, `print(a, b)` banyak
nilai sekaligus, `x in xs`, slice `xs[1:]`, `"halo"[0]`.

### Regex aman (anti ReDoS)

```gw
print(regex_find("^\\.([a-z]+) (.+)$", ".menu halo"))  // [.menu halo, menu, halo]
print(regex_match("^[0-9]+$", "12345"))               // true
print(regex_replace("[0-9]+", "a1b22", "#"))          // a#b#
print(regex_valid("(a+)+$"))                          // [] = valid
```

Mesinnya Thompson NFA + Pike VM: tidak ada backtracking, pola jahat
seperti `(a+)+$` tidak bisa membuat bot macet. Flag opsional argumen
terakhir: `"i"` (abaikan huruf besar/kecil), `"m"` (`^`/`$` per
baris), `"s"` (`.` cocok newline). Backreference dan lookaround
sengaja ditolak dengan error jelas. Pola invalid tidak menjatuhkan
program: hasilnya `false`/`[]`/teks utuh, cek dulu pakai
`regex_valid` yang mengembalikan `[]` atau `[pesan error]`.

### Stdlib baru

- Teks: `split join trim trim_start trim_end lower upper replace
  repeat pad_start pad_end split_ws count_substr`
- Array: `sort reverse unique shuffle array_contains array_index
  concat first_opt last_opt get_or choice`, map: `map_clear map_merge`
- JSON: `json_parse` -> `[Json]`, `json_get_str(doc, "k", "-")`,
  `json_stringify(nilai)`, `json_valid`, `json_keys`, `json_len`
- Tanggal: `wall_ms()`, `format_wib(ms)`, `date_parts(ms)`,
  `parse_date("2026-12-29 23:00:00")` -> `int?` (WIB)
- Math/random: `floor ceil round sqrt pow log exp sin cos tan abs
  sign clamp gcd pi() e() rand_int(lo, hi) rand_float()`
- Encoding: `base64_encode/decode url_encode/decode crc32 sha1 md5`
- File/path/env: `list_dir is_dir is_file file_size copy_file
  path_join path_basename path_dirname path_extname cwd home_dir
  temp_dir env_get env_has env_set`
- Subprocess aman tanpa shell: `run_cmd(["echo", "halo"], 5000, 4096)`
  -> `(kode, stdout, stderr)`, ada timeout dan batas output.
  `run_cmd_input(argv, stdin, timeout_ms, max_output)` versi stdin.
- Tes: `assert(syarat, "pesan")`, `assert_eq(a, b)`, jalankan
  `gw test file.gw`.
- Modul bawaan: `import "std:queue"` (Queue push/pop), `std:set`
  (StrSet), `std:http` (`http_get(url, timeout_ms) -> str!`, HTTP
  polos tanpa TLS — HTTPS pakai stack TLS whatGw).

Yang sengaja **tidak** dimasukkan, dengan alasan: inheritance/class
(komposisi record cukup), closure capture (state lewat record),
generics/interface/trait (tipe konkret lebih gampang dihafal),
async/await dan thread (event loop satu thread + `fd_poll` yang
sudah ada; arena tidak thread-safe), exception (pakai `T!`/`try`),
reflection/macro/operator overload (membingungkan AI dan pemula),
package manager (import file + `std:` cukup untuk satu executable).

## 23. Versi 0.9.0 — ringan dan cepat kompilasi

- Build/run berulang memakai cache aman di `~/.cache/gwejh-code`
  (kunci dari isi sumber + impor + versi compiler). Matikan dengan
  `GW_NO_CACHE=1`, pindah lokasi dengan `GW_CACHE_DIR`.
- Runtime yang tidak dipakai tidak masuk binary: section runtime
  dipangkas mengikuti simbol yang benar-benar dirujuk program.
- `gw fmt FILE` memformat di tempat, `gw fmt FILE --check` memeriksa.
- `gw lsp` menjalankan language server stdio: diagnostics, hover,
  completion, formatting.
- Checker dan emitter tidak lagi kuadratik pada program besar.

## 24. Versi 0.10.0 — paket dan stdlib

- `gw pkg init|add NAME PATH|list`: paket lokal di `.gw-packages/`,
  diimpor dengan `import "pkg:NAME/file.gw"`. Belum ada registry publik.
- `std:db`: database key-value JSON persisten, tulis atomik 0600.
- `std:https`: `https_get` lewat curl sistem tanpa shell, verifikasi
  sertifikat selalu aktif.
- `std:task`: antrean tugas kooperatif tanpa thread.
- Referensi lengkap: `STDLIB.md`. Contoh proyek: `examples/cashier-project/`.

## 25. Versi 0.12.0 — registry, LSP lanjutan, tutorial

- `gw pkg add NAME SOURCE [VERSION]`: SOURCE folder lokal atau URL
  Git (`git+https://...#tag`). Dependensi transitif dari `gwejh.json`
  paket ikut terpasang, konflik versi ditolak, `gwejh.lock` mencatat
  versi, sumber, dan hash SHA-256 isi paket. `gw pkg install`
  memasang ulang dari manifest, `gw pkg verify` memeriksa hash
  terpasang terhadap lockfile. Install hanya menyalin file `.gw`;
  kode paket tidak pernah dijalankan saat install. Belum ada registry
  publik terpusat — sumber selalu eksplisit di manifest.
- `gw lsp` sekarang juga: definition, references, rename, document
  symbols, semantic tokens.
- Tutorial bertahap: `TUTORIAL.id.md` (Indonesia) dan
  `TUTORIAL.md` (English). Contoh proyek kedua:
  `examples/notes-project/`.
- Keputusan generics/async didokumentasikan di `DESIGN.md`: belum
  ditambahkan karena merusak kesederhanaan; `std:task` kooperatif
  adalah jawabannya untuk konkurensi.

## 26. Versi 0.12.0

- `gw emit-c FILE [-o PATH]` mengeluarkan C hasil generate untuk cross-compile termasuk ARM64.
- `gw fuzz FILE [N]` mutasi parse deterministik tanpa menjalankan program.
- Skema indeks paket statis di `docs/registry.json`.

## 27. Versi 1.3.0 — registry publik, ARM64 satu perintah, editor

- `gw pkg search [QUERY]` mencari paket di indeks statis
  https://gwejhlabs.github.io/gwejh-code/registry.json dan
  `gw pkg add NAMA` memasangnya dari indeks itu. Indeks membawa hash
  SHA-256 isi paket; kalau unduhan tidak cocok, pemasangan ditolak dan
  dibatalkan. `GW_REGISTRY` mengganti indeks dengan URL atau file lokal.
  Paket pertama: `gwejh-math` (`import "pkg:gwejh-math/math.gw"`).
  Sumber git boleh menunjuk subfolder: `git+URL#rev:subfolder`.
- `gw build FILE --target aarch64` membuat binary Linux AArch64 statis
  satu perintah bila toolchain tersedia: zig (`GW_ZIG`, PATH, atau
  cache), `GW_AARCH64_CC`, atau gcc aarch64 musl/gnu. Tidak ada unduhan
  diam-diam. Sudah terverifikasi jalan di qemu-aarch64. Extern/FFI
  belum didukung target ini.
- Extension VS Code dasar di `editors/vscode/`: pewarnaan sintaks,
  snippet, perintah check/format/run. Server bahasanya `gw lsp`;
  klien bahasa terbundel belum disertakan.

## 28. Versi 1.3.0 — regex, append, dan concat jauh lebih cepat

- Regex: prefilter byte wajib pada offset tetap, tabel epsilon-closure,
  bitmap ASCII untuk character class, dan alokasi capture satu blok.
  Tetap Pike VM tanpa backtracking, jadi pola jahat tetap aman.
- `append` array dan `join` string dioptimasi; `sum` array langsung
  tanpa panggilan per elemen.
- Extension VS Code kini membawa klien LSP terbundel: diagnostik,
  hover, completion, definition, references, rename, dan simbol
  dokumen dari `gw lsp` tanpa dependensi eksternal.
- FFI target aarch64: library bernama ditautkan untuk aarch64;
  `libm` bekerja dengan toolchain musl statis, library lain harus
  tersedia untuk aarch64 di sysroot toolchain.
- Penomoran versi: mulai 1.3.0, naik angka terakhir; sesudah 1.3.9
  menjadi 1.4.0, sesudah 1.9.9 menjadi 2.0.0.

## 29. Versi 1.3.1 — lexer ditulis dalam Gwejh Code

- `selfhost/lexer.gw`: lexer bahasa ini, ditulis dalam bahasa ini
  sendiri. Keluarannya satu token per baris (`keyword:fn`,
  `int:12_500`, ...), dibandingkan dengan fixture oleh
  `selfhost/check.sh`.
- `append` dan concat string punya jalur cepat inline.

## 30. Versi 1.3.2 — parser dan checker subset, `gw ast`

- `gw ast berkas.gw` mencetak pohon sintaks satu berkas sebagai teks
  berindentasi. Import dicatat, tidak diikuti; checker tidak jalan.
- `selfhost/parser.gw` menghasilkan teks yang sama persis, ditulis
  dalam Gwejh Code di atas token `selfhost/lexlib.gw` (lexer yang
  sama dengan `lexer.gw`). `sh selfhost/check.sh` membandingkan
  keduanya byte-per-byte pada 24 berkas: fixture, semua
  `examples/*.gw`, guide, gameGw, dan berkas selfhost sendiri.
  Lima masukan rusak ditolak dua-duanya.
- `selfhost/checker.gw` memeriksa nama dan tipe dasar di atas pohon
  itu: variabel/fungsi tak dikenal, operator dengan tipe salah,
  anotasi `let`, kondisi `if`, jumlah dan tipe argumen, elemen
  array. Pesan galatnya meniru compiler, misalnya
  `error: unknown variable 'y'`. Di `check.sh` ia setuju dengan
  `gw check` pada 7 program kecil dan 8 kasus galat.
- Batas checker disebut apa adanya: import tidak diikuti (ditolak
  sebagai unsupported), builtin di luar tabelnya bertipe unknown,
  `examples/foundations.gw` dan `examples/ffi-sdl.gw` di luar subset.
  Compiler Rust tetap bootstrap dan penentu akhir.
- Angka boleh memakai garis bawah pemisah digit: `12_500`,
  `0xFF_FF`, `1_000.5`. Fixture selfhost sudah memakainya sejak
  1.3.1; compiler-nya sendiri baru menerima sekarang.

## 31. Versi 1.3.3 — closure capture

Lambda sekarang menangkap variabel di sekitarnya **by-reference**:
variabel yang ditangkap disimpan di sel heap, jadi perubahan terlihat
dari dua arah dan bertahan antar panggilan.

```gw
fn make_counter(start: int) -> fn() -> int {
    let n = start
    return fn() -> int {
        n += 1
        return n
    }
}
let a = make_counter(10)
print(a(), a())   // 11 12
```

Tiap iterasi `for` menangkap selnya sendiri, jadi closure yang dibuat
di dalam loop mengingat nilai iterasinya masing-masing. Contoh penuh:
`examples/closure.gw`. Batasnya: lambda tidak bisa menangkap dirinya
sendiri lewat variabel tempat ia disimpan (`let f = fn(...) = f(...)`
ditolak); untuk rekursi pakai fungsi bernama.

## 32. Versi 1.3.4 — generics

Fungsi dan record bisa berparameter tipe. Compiler membuat salinan
konkret per instansiasi (monomorfisasi), jadi tidak ada biaya runtime.

```gw
fn identity[T](x: T) -> T = x
record Box[T] {
    value: T,
    fn get() -> T = self.value
}
let b: Box[int] = Box[int]{value: 5}
print(identity("halo"), b.get())
```

Argumen tipe disimpulkan dari argumen panggilan, atau ditulis
eksplisit: `identity[int](7)`. Method boleh punya parameter tipe
sendiri, mis. `fn map[U](f: fn(T) -> U) -> Box[U]`. Batasnya: fungsi
generik wajib tipe return eksplisit dan tidak bisa dilewatkan sebagai
value. Contoh penuh: `examples/generics.gw`.

## 33. Versi 1.3.5 — inheritance, interface, trait

```gw
interface Speaker { fn speak() -> str }
trait Greeter {
    fn name() -> str
    fn greet() -> str = "halo, " + self.name()
}
record Animal implements Speaker, Greeter {
    label: str,
    fn name() -> str = self.label
    fn speak() -> str = "..."
}
record Dog extends Animal {
    breed: str,
    fn speak() -> str = "guk"
}
```

`Dog` mewarisi field `label` dan method Animal, meng-override
`speak()`. Dispatch dinamis: nilai bertipe `Animal` atau `Speaker`
yang isinya Dog tetap memanggil `speak()` milik Dog. Trait memberi
method default (`greet()`) yang diwarisi record pengimplementasi.
Contoh penuh: `examples/inheritance.gw`.

## 34. Versi 1.3.6 — exception

```gw
fn risky(n: int) -> int {
    if n < 0 { throw "negatif" }
    return n * 2
}
try {
    print(risky(-1))
} catch (e) {
    print("tertangkap:", e)
} finally {
    print("finally selalu jalan")
}
```

`throw` melempar nilai apa pun. `catch (e)` mengikat pesannya
sebagai `str`; `catch (e: int)` hanya menangkap exception bertipe
`int` dan meneruskan tipe lain ke luar. Untuk kegagalan biasa yang
dekat, result `T!` tetap pilihan utama; exception untuk menembus
banyak lapisan panggilan. Contoh: `examples/exceptions.gw`.

## 35. Versi 1.3.7 — async/await dan thread

```gw
async fn work(n: int) -> int {
    sleep_ms(50)
    return n * n
}
let a = work(6)
let b = work(7)
print(await a + await b)   // 85, dua-duanya jalan bersamaan
```

Memanggil `async fn` tidak memblokir: hasilnya `Future[T]`, dan
`await` menunggu nilainya. Exception di dalam thread muncul lagi di
`await`. `spawn(fn() -> T)` menjalankan closure di thread, dan
`channel[int]()` mengirim nilai antar thread (`send`, `recv`,
`close`). Contoh penuh: `examples/async.gw`.

## 36. Versi 1.3.8 — GC hybrid

Alokasi tetap lewat arena (cepat), tapi sekarang ada kolektor
penelusur: `gc_collect()` mencari objek yang masih terjangkau dari
stack, register, dan map, lalu membebaskan blok arena yang isinya
sampah semua. Koleksi jalan otomatis sesudah 32 MiB alokasi;
`gc_set_threshold(0)` mematikannya, `gc_stats()` memberi angka
objek/hidup/sampah/blok. Blok yang masih berisi satu objek hidup
dipertahankan utuh. Contoh: `examples/gc.gw`.

## 37. Versi 1.3.9 — std:https native

`import "std:https"` memberi `https_get(url, timeout_ms, max_bytes)`
dan `https_post(url, body, content_type, timeout_ms, max_bytes)`,
keduanya `str!`. Kliennya OpenSSL yang ditautkan langsung ke
program (bukan subproses curl), verifikasi sertifikat dan hostname
selalu menyala. Contoh: `examples/https.gw`.

## 38. Versi 1.4.0 — FFI penuh

`extern` sekarang menerima `ptr`/`ptr[T]`, record sebagai struct C
by value, varargs (`...args: ptr`), dan callback `fn(...) -> T`.
Builtin pointer: `ptr_alloc`, `ptr_free`, `ptr_read_int`,
`ptr_write_int`, `ptr_read_byte`, `ptr_write_byte`, `ptr_read_ptr`,
`ptr_write_ptr`, `ptr_read_float`, `ptr_write_float`, `str_ptr`,
`ptr_str`, `ptr_null`, `ptr_is_null`. Contoh: `examples/ffi.gw`
(mengurutkan dengan `qsort` libc, struct dari `ldiv`).

## 39. Versi 1.4.1 — efek needs/provide dan move

```gw
fn load(path: str) needs fs -> str { return read_file(path) }
fn double(n: int) needs pure -> int { return n * 2 }
provide fs { print(load("guide.gw")) }
let xs = [1, 2, 3]
print(sum(move xs))   // xs tidak bisa dipakai lagi sesudah ini
```

Efek yang dikenal: `fs net clock env process random io`, plus
`pure` untuk fungsi tanpa efek. `gw signatures berkas.gw` mencetak
signature JSON termasuk efeknya. Contoh: `examples/effects.gw`.

## 40. Versi 1.4.2 — WebAssembly

`gw wasm berkas.gw` mengeluarkan WAT untuk subset numerik: fungsi
int/float/bool, lokal, if/while/for-range, rekursi, dan print
angka lewat import `env.print_i64`. Rakit dengan `wat2wasm`.
Contoh: `examples/wasm.gw` (176 byte sesudah dirakit).

## 41. Versi 1.4.3 — stdlib besar

Modul baru: `std:csv`, `std:config`, `std:log`, `std:xml`,
`std:ws`, `std:sql`, `std:ui`, `std:ai`, `std:image`,
`std:audio`. Contoh gabungan: `examples/stdlib.gw`. Detail dan
batas jujurnya di STDLIB.md.

## 42. Versi 1.4.9 — checker ownership dan borrow

```gw
let data = [1, 2, 3]
print(sum(borrow data))  // borrow membaca, data tetap hidup
print(sum(move data))    // data moved sesudah ini
data = [4, 5]            // assignment biasa menghidupkan lagi
print(sum(data))
```

Assignment majemuk (`data += [6]`) tetap error sesudah move karena
membaca nilai lama. Sesudah `if`/`match`/`try`/ternary, variabel
dianggap moved hanya bila semua cabang fall-through memindahkannya,
atau ia sudah moved sebelumnya dan tidak semua cabang
menghidupkannya lagi. Move variabel luar di dalam loop ditolak
(`E231`) kecuali badan loop mengisinya ulang sebelum iterasi
berikutnya, `continue`, atau `break`. `borrow xs` tidak boleh
se-statement dengan move atau assignment `xs` (`E232`). Tidak ada
lifetime: borrow berlaku satu statement. Contoh:
`examples/ownership.gw`.

## 43. Versi 1.5.0 — WebAssembly float, record, dan map

Subset `gw wasm` sekarang mencakup float sungguhan (aritmetika,
perbandingan, minus unary, `%`, konversi `float(int)` /
`int(float)`, dan `print` lewat import host `env.print_f64`),
record sebagai pointer ke linear memory (literal dengan default,
baca/tulis field int/float/bool/str/`[int]`/record/`{str: int}`,
parameter dan return record, method), dan map `{str: int}`
(literal, index, `len`, assignment entri yang bisa tumbuh dan
terlihat lewat alias, `map_has` / `map_get` / `map_del` /
`map_clear` / `map_values` / `map_merge`, `kunci in m`, dan
`for k in m` atas snapshot kunci). Contoh:
`examples/wasm2.gw`, dirakit dengan `wat2wasm` dan dijalankan di
host Node. Bool tercetak 1/0 lewat import host, pembagian nol dan
kunci map yang tidak ada membuat modul trap, dan equality
struktural record/map serta format `str(float)` tetap di luar
subset (error menyebut konstruksinya).

## 44. Versi 1.5.1 — checker self-hosting mengikuti import

Dulu `selfhost/checker.gw` menolak semua `import`. Sekarang import
relatif `.gw` diikuti transitif: path relatif terhadap berkas
pengimpor, deklarasi (fungsi, const, record, enum, extern) dari
semua berkas digabung sebelum dicek, dan berkas yang tercapai dua
kali dimuat sekali. Berkas hilang dilaporkan `cannot import '...'`
seperti compiler, galat tipe di berkas impor ketahuan, dan berkas
impor tidak boleh berisi statement top-level atau `main`. Siklus
ditolak dengan siklusnya disebut; ini lebih ketat dari compiler
Rust yang memuat tiap berkas sekali dan menerima siklus. Import
`std:` dan `pkg:` tetap belum didukung checker subset dan ditolak
menyebut namanya. Coba:

```sh
./gw run selfhost/checker.gw -- examples/notes-project/main.gw
sh selfhost/check.sh
```

## 45. Versi 1.5.2 — routing, SQL aman, UI terminal, modul baru

`std:http` sekarang bisa routing: `http_router_new()`,
`add("GET", "/halo/:nama", handler)`, lalu
`serve(port, max_requests)` di dalam `spawn`. Handler menerima
`(params, query, body, headers)` dan mengembalikan
`http_reply(200, ...)` atau `http_json_reply(...)`; path tak
dikenal menjawab 404, method salah 405, dan ada batas ukuran
target, header, serta body. `std:sql` mengikat nilai dengan aman:
`db.exec_params("INSERT INTO barang (nama) VALUES (?)", [nama])`
tidak pernah mengubah data menjadi teks SQL, dan
`db.tx(fn(tx: SqlDb) -> bool { ... })` rollback bila handler
mengembalikan false. `std:ui` menampilkan `ui_table`, menu
(`ui_select_render`, `ui_choose`), dan `ui_confirm` di terminal —
tetap belum ada toolkit GUI. Tiga modul baru: `std:uuid`,
`std:base32`, dan `std:jsonpath`
(`jsonpath_str(doc, "$.toko.nama", "?")`). Coba
`./gw run examples/stdlib3.gw` dan `./gw run examples/sqlite.gw`.

## 46. Versi 1.5.3 — runtime lebih cepat, bahasa sama

Tidak ada yang perlu dipelajari ulang: semua program yang jalan di
1.5.2 jalan sama persis. Yang berubah kecepatan di tempat program
kecil menghabiskan waktunya. `+` dan `-` bilangan bulat memeriksa
overflow secara inline, bukan memanggil runtime; panggilan fungsi
tidak lagi membayar pencarian thread-local di thread utama;
`str(int)` melewati `snprintf`; dan panggilan `regex_*` berulang
dengan pola yang sama memakai ulang pola yang sudah dikompilasi.
`benchmark/perf.py` yang baru membandingkan dengan Go, Python,
Node, dan Rust; fib rekursif masih titik lemahnya (sekitar 4x lebih
lambat dari Go pada build `--release`), sedangkan append, concat
string, dan regex di depan Go di mesin lab.

## 47. Versi 1.5.4 — enum/optional di Wasm, checker import, retry

`gw wasm` kini menerima enum dan optional: `Status.Done`,
`match`, `let x: int? = none`, `x ?? 42`, `p?.nama`, dan
`if let`. Contoh `examples/wasm3.gw` mencetak sama persis native
dan Wasm. Checker self-hosting mengikuti import `pkg:` dari
`.gw-packages` dan menerima modul `std:` yang dikenal, jadi
program berimport tidak lagi ditolak mentah. Modul baru
`std:retry`: `retry(3, 100, 1000, fn() -> int! { ... })`
mengulang operasi yang gagal dengan jeda eksponensial terbatas
`backoff_delay`. Program satu thread juga lebih ringan: penghitung
kedalaman panggilan di-inline, fib(32) `--release` terukur 28 ms
lawan Go 27 ms dan Rust 18 ms di mesin lab (median 9 jalan). Halaman status website diperbaiki:
batasan lama yang sudah dibuang tidak ditulis lagi.

## 48. Versi 1.5.5 — int(enum) dan nama optional enum

`int(Status.Failed)` kini indeks variannya (0, 1, 2, ...), bukan
0/1. Optional enum mencetak namanya: `some(Status.Failed)`.
Native dan Wasm sama persis.

## 49. Versi 1.5.6 — result di WebAssembly

`gw wasm` kini menerima result `T!` dan `(T, E)!`: `ok(x)` dan
`err(x)` di return, argumen, assignment, field record, dan
ternary; `if ok n = hasil { ... }` mengikat nilai ok-nya;
`try hasil` meneruskan error ke pemanggil; `is_none`,
`unwrap_or`, kesetaraan, dan cetak `ok(x)`/`err(x)` sama seperti
native. Contoh `examples/wasm4.gw` mencetak identik native dan
Wasm.

## 50. Versi 1.5.7 — argumen std di checker self-hosting

Checker `selfhost/checker.gw` kini memeriksa argumen fungsi
`std:` seperti fungsi pengguna: `math_mean(1)` ditolak dengan
pesan yang sama seperti `gw check`, jumlah argumen salah juga,
dan method record std seperti `q.push(1)` ikut dicek. Tabelnya
127 entri signature dari deklarasi std di compiler.

## 51. Versi 1.5.8 — std:validate, std:money, std:geo

Tiga modul baru: `std:validate` (`valid_email`, `valid_url`,
`valid_ipv4`, `valid_slug`, `valid_hex_color`, `valid_username`,
`phone_id_normalize` ke `+62...`), `std:money` (`format_idr`,
`parse_idr`, `money_format`, `money_split`, `money_percent`),
dan `std:geo` (`geo_distance_km`, `geo_bearing_deg`,
`geo_midpoint`). Contoh `examples/stdlib5.gw`.

## 52. Versi 1.5.9 — optimasi terukur, benchmark PHP dan Blood

Fungsi pengguna di-hint inline, aritmetika integer memakai flag
overflow dan cek kali/bagi/modulo inline, map menyimpan hash
kunci. Benchmark kini mengukur Go, Python, Node, Rust, PHP 8.3,
dan Blood 0.0.26: `--release` menang lawan Go/Python/Node di
semua beban (fib 28 ms lawan Go 32), Rust dan Blood masih lebih
cepat di kebanyakan baris, PCRE PHP menang regex. Tabel penuh
di README; ulangi dengan `python3 benchmark/perf.py --runs 7`.

## 53. Versi 1.6.0 — array [str] di Wasm, std:semver, std:units

Target Wasm kini mendukung array `[str]`: literal, index, `len`,
for-in (dengan index), parameter, dan return.
`examples/wasm5.gw` tercetak identik byte-per-byte di native dan
Wasm. Dua modul baru: `std:semver` (`semver_parse`,
`semver_valid`, `semver_format`, `semver_compare`) dan
`std:units` (`format_bytes`, `parse_bytes`,
`format_duration_ms`, `parse_duration_ms`); contoh
`examples/stdlib6.gw`. Checker self-hosting mengenal kedua
modul itu dan menolak assignment ke `const`, sama seperti
compiler.

## 54. Versi 1.6.1 — checker async dan capture

Checker self-hosting kini paham `async fn`/`Future<T>`, `await`,
`spawn`, `channel[T]`, try/catch/throw, dan variabel tangkapan
lambda dari `let` tingkat atas. `examples/async.gw` dan
stdlib2–6 masuk subset checker. `--release` memakai `-O3`.

## 55. Versi 1.6.2 — array [float] dan [bool] di Wasm

Wasm kini mendukung `[float]` dan `[bool]` selain `[int]` dan
`[str]`, termasuk `sum` atas `[float]`. Contoh
`examples/wasm6.gw`. Panic native pada literal array
optional/result diperbaiki.

## 56. Versi 1.6.3 — std:cache, std:ratelimit, std:diff

`std:cache` (LRU + TTL), `std:ratelimit` (token bucket per
kunci), dan `std:diff` (diff baris LCS). Waktu jadi parameter
milidetik. Contoh `examples/stdlib7.gw`.

## 57. Versi 1.6.4 — runtime cepat, array Wasm, checker luas

Inline header untuk jalur panas string/map/regex (concat 5,0 ms,
map 96,1 ms, regex 158,6 ms median 7 kali saat berbeban, di
depan Go/Python/Node; baris Rust/Blood/PHP tercatat masih menang
sebagian). Bug GC atas map hidup dan class regex negasi beres.
Wasm dapat `[Record]`, `[Enum]`, dan `append`
(`examples/wasm7.gw`). Checker self-hosting mencakup closure,
catch bertipe/finally, FFI, generik, dan cek subtype — 51 berkas
parser, 70 kasus checker. Contoh `examples/stdlib8.gw`.

## 58. Versi 1.6.5 — regex/runtime cepat, Wasm bersarang, heap/bloom/trie

Jalur cepat regex sekuens deterministik: find-all 56,9 ms lawan
PHP PCRE 71,4 ms (median 15 kali, run yang sama). Budget
kedalaman panggilan di register, append/concat di tempat,
`s + str(n)` menyatu, registry GC separuh: fib 21,2, append
16,8, concat 5,4, map 65,7 ms (`--release`). Array Wasm
bersarang dan menampung optional/result
(`examples/wasm8.gw`). Modul baru `std:heap`, `std:bloom`,
`std:trie` (`examples/stdlib9.gw`); checker mencakup 53 berkas
parser, 75 kasus.

## 59. Versi 1.6.6 — substr codepoint, print float/map Wasm, hash/color

`substr`/`index_of` memakai indeks code point seperti `len(str)`. Wasm mencetak float dan map `{str: int}` persis native (`examples/wasm9.gw`). Modul baru `std:hash` dan `std:color` (`examples/stdlib10.gw`). Kunci cache build memasukkan isi modul `std:` yang diimpor, dan emitter self-hosting menangani `str?`.

## 60. Versi 1.6.9 — pacing GC, marking per blok, fuzzy/glob, map float Wasm

Kolektor mengatur ritmenya mengikuti heap hidup, bukan memindai ulang tiap 32 MiB, dan marking mengelompokkan objek per blok arena: beban map 1.000.000 kunci turun dari sekitar 2.090 ms ke sekitar 880 ms. Tabel map tumbuh pada beban 75%. Modul baru `std:fuzzy` dan `std:glob` (`examples/stdlib11.gw`); map Wasm menerima nilai float (`examples/wasm10.gw`).

## Yang baru di 1.6.9

Emitter C self-hosted di `selfhost/emit.gw` kini menangani
record, map, enum, closure, exception, generics, async,
import std:, FFI, bytes, dan inheritance. Jalankan
`sh selfhost/check-emit.sh` untuk melihat 60 kasus positif
cocok persis dengan `gw run` dan 44 kasus negatif ditolak
jelas. Fixed point belum tercapai: bootstrap tahap 2 adalah 2/5.

## 62. Versi 1.7.2 — compiler gwc terpadu, E209, discard _, Wasm {str: T}, dotenv/roman, future aman-GC

`selfhost/gwc.gw` memeriksa, meng-emit, mengompilasi dengan `cc`, dan menjalankan
program `.gw`; sesudah bootstrap Rust pertama ia membangun dirinya sampai titik
tetap (`sh selfhost/check-gwc.sh`, 1.813.879 byte identik). Ia compiler subset,
bukan pengganti penuh `gw`. Checker menolak fungsi non-void yang bisa jatuh
tembus (E209); `_` discard sejati yang bisa dipakai ulang; map Wasm menerima
`{str: T}`; `std:dotenv` dan `std:roman` masuk stdlib; future/channel aman-GC
dengan `await` idempotent (masih blocking, tanpa select/timeout).

## 61. Versi 1.7.1 — titik tetap driver, run_cmd, deque/bitset, map bool/str Wasm

Emitter C `.gw` mengompilasi dirinya sendiri dua kali dengan
output C identik byte-per-byte (`sh selfhost/bootstrap.sh`), dan
program hasil emit membawa runtime GC mark-sweep konservatif.
Emitter mencakup map bersarang, map berisi record, array berisi
map, array bersarang berisi kontainer skalar, record opsional,
async bool/void, dan callback FFI plus record polos by-value ke
libc/libm. `selfhost/driver.gw run` merantai emit, `cc`, lalu
menjalankan hasilnya. Modul baru `std:stack`, `std:graph`,
`std:unionfind` (`examples/stdlib12.gw`). Sumber emitter dan
checker dipecah jadi modul pendek di `selfhost/emit/` dan
`selfhost/checker/`.

## 63. Versi 1.7.3 — paritas checker, emitter lebih luas, fmt/pkg/lsp dan Wasm di gwc

Checker `.gw` sepakat dengan `gw check` pada seluruh korpus terukur
(128/128 di lane-nya; `check.sh` kini 229 kasus checker, 120 berkas
parser), emitter C lulus 28/44 contoh terukur (korpus emit 84/42)
dengan import `pkg:`, optional/result kontainer, dan penanda FFI
`gw-link`, dan `gwc` dapat `fmt`, `pkg` folder lokal, `lsp` dasar
(initialize/diagnostics/formatting), dan `emit-wasm` untuk subset
`wasm.gw` (int/float/bool/str/array; record, enum, map, optional,
result, closure, dan import ditolak menyebut namanya). Masih subset:
import `std:` yang belum didukung, builtin arena GC, dan tuple
generik tetap penolakan emitter, paket git/registry dan fitur LSP
lanjutan belum diimplementasikan, dan binary `gwc` pertama tetap
dari bootstrap Rust.

## 64. Versi 1.7.4 — inline std, GC/generics, Wasm luas, LSP penuh di gwc

Emitter C meng-inline sisa modul sumber `std:` murni (set, csv,
hash, fuzzy, stack, deque, dotenv, retry, validate, semver,
cache, heap, sql, dan saudaranya) dan dapat builtin GC/arena,
pola generik lebih luas, payload dan channel float/bool, serta
assign capture di spawn; lulus 42/43 contoh terukur (korpus emit
97/31), hanya parameter variadic di `foundations.gw` yang masih
ditolak dan `regex_match` terbatas subset literal kompatibel
POSIX-ERE. Subset Wasm mencakup record, enum, map, optional,
result, tuple, `match`, dan closure (14 kasus cocok `gw wasm`,
2 superset cocok `gw run`, 7 ditolak: record generik/turunan,
import, mutasi capture, lambda tanpa anotasi, pengindeksan
string), dan `gwc lsp` sudah penuh — hover, completion,
definition, references, rename, document symbols, semantic
tokens, diagnostik presisi (117/120 persis; 3 berbeda soal
tabrakan import `std:`). Masih subset: paket git/registry
ditolak, backend native dan runtime belum punya padanan `.gw`,
dan binary `gwc` pertama tetap dari bootstrap Rust (titik tetap:
emitter 1.903.755 byte, `gwc` 3.026.761 byte).

## 65. Versi 1.7.5 — semua contoh terukur ter-emit, Wasm luas, pkg git/registry, gwc native

Compiler self-hosted (`selfhost/gwc.gw`) tumbuh di empat sisi.
Emitter C kini menangani parameter variadic dan spread,
destrukturisasi record, `format()`, nilai JSON, `std:http`
yang di-inline di atas builtin `tcp_*`, record objek FFI by
value, dan literal string NUL, jadi semua contoh terukur
ter-emit, terkompilasi, dan cocok `gw run` (korpus emit: 108
kasus positif, 30 ditolak jelas). `regex_match` menerima pola
dinamis lewat mesin runtime; sisa keluarga regex bekerja atas
pola literal. Emitter Wasm mencakup generics,
inheritance/interface/trait, import, capture by reference,
slicing, spread, dan comprehension. `gwc pkg` memasang dari
folder lokal, git, dan registry, diagnostik `gwc lsp` cocok
server Rust pada semua 120 kasus terukur, dan `gwc build`
dapat `--release`, `--static`, dan cache SHA-256, jadi `gwc`
yang lebih lama membangun ulang `gwc` tanpa Rust di jalurnya.
Tetap subset, bukan self-hosting 100%: binary `gwc` pertama
butuh bootstrap Rust, tidak ada payload TinyCC/musl tertanam,
dan satu tahap bangun-diri memakan sekitar 13 menit di VPS
lab. Titik tetap terpadunya 3.733.277 byte.

## 66. Versi 1.7.6 — self-hosting lebih cepat, regex dinamis, NUL runtime, Json.obj, generik FFI, Wasm lebih luas

Compiler self-hosted jadi lebih cepat dan lebih luas.
Pembangunan string daftar-chunk, indeks slot hash untuk
lookup map, dan `gw_join` memcpy memangkas emit `gwc.gw`
dari 155 dtk ke 41 dtk dan check-nya dari 111 dtk ke 18 dtk
di VPS lab (sesi yang sama). Seluruh keluarga regex menerima
pola dinamis di atas inti NFA/Pike native tertanam, string
NUL runtime dan `const` berprefix panjang ujung ke ujung,
`Json.obj` beralias ke map `{str: Json}` bersama, dan
record generik konkret menyeberangi FFI by value bila field
hasil substitusinya skalar. Backend Wasm menambah parameter
rest, async/spawn/await/channel eager, whitelist extern
libc, `std:queue`, dan helper `std:http` murni (14 kasus
cocok `gw wasm`, 15 kasus superset cocok `gw run`, 5 ditolak
jelas). Korpus emit: 112 kasus positif, 31 ditolak jelas;
titik tetap terpadu 4.026.853 byte. Tetap subset: binary
`gwc` pertama butuh bootstrap Rust dan tidak ada payload
TinyCC/musl tertanam.

## 67. Versi 1.7.7 — Wasm throw/bytes/import host, emit type_name, cache kata GC, scheduler non-blocking

Backend Wasm self-hosted dapat throw/catch/finally (throw
async ditangkap future dan dilempar ulang `await`), nilai
`bytes`, `type_name`, extern umum sebagai import host
`env.<nama>`, dan `std:http` lewat import host (14 kasus
cocok `gw wasm`, 19 kasus superset cocok `gw run`, 5 ditolak
jelas). Emitter C dapat `type_name`, jadi tidak ada lagi
penolakan emit program-valid (korpus emit: 113 kasus
positif, 30 ditolak jelas). Program native dapat permukaan
scheduler non-blocking — `future.ready()` /
`future.wait(timeout_ms)`, `channel.try_recv()` /
`channel.recv_timeout(timeout_ms)` / `channel.len()`, dan
`yield_now()` — dan checker self-hosted memberi tipenya
seperti checker Rust. Titik tetap terpadu 4.111.959 byte.
Tetap subset: binary `gwc` pertama butuh bootstrap Rust dan
tidak ada payload TinyCC/musl tertanam.

## 68. Versi 1.7.8 — method scheduler emitter, select_recv, host tcp/clock/fs Wasm

Emitter C dapat method scheduler (`future.ready()` /
`future.wait(timeout_ms)`, `channel.try_recv()` /
`channel.recv_timeout(timeout_ms)` / `channel.len()`,
`yield_now()`), jadi `examples/scheduler.gw` ter-emit dan
cocok native. `select_recv(ch1, ch2, ..., timeout_ms) ->
(int, T?)` menunggu beberapa channel berelemen sama dalam
satu panggilan dan mengembalikan indeks asal nilainya
(`-1`/`none` saat timeout, throw bila semua channel
tertutup dan kosong), native dan di checker serta emitter
self-hosted. Backend Wasm dapat builtin tcp/clock/fs
sebagai import host `env.<nama>` dengan signature dan
nilai gagal native, `http_serve` di dalam modul di atas
host tcp, dan host wat-run sungguhan (14 kasus cocok
`gw wasm`, 22 kasus superset cocok `gw run`, 5 ditolak
jelas). Korpus emit: 115 kasus positif, 30 ditolak jelas.
Titik tetap terpadu 4.158.257 byte. Tetap subset: binary
`gwc` pertama butuh bootstrap Rust, tidak ada payload
TinyCC/musl tertanam, dan `select_recv` serta method
scheduler channel di Wasm ditolak.
