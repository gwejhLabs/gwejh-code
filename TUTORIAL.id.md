# Tutorial Gwejh Code 0.11 — dari nol sampai proyek

Tutorial bertahap buat yang baru pertama kali memakai Gwejh Code.
Ikuti urut dari bab 1; tiap bab ada kode yang bisa langsung
dijalankan dan hasil yang seharusnya keluar. Buat hafalan cepat ada
`LEARN.id.md`, buat daftar lengkap fungsi bawaan ada `STDLIB.md`,
dan versi bahasa Inggris tutorial ini ada di `TUTORIAL.md`.

Gwejh Code itu bahasa bertipe statis ekstensi `.gw` untuk
**Linux x86-64**. Satu berkas `gw` saja cukup: tidak perlu Rust,
GCC, Python, atau VM untuk perintah dasar.

## 1. Program pertama

Di folder Gwejh Code ada `./gw` siap pakai. Cek dulu, lalu coba
tanpa membuat berkas:

```sh
./gw --version
./gw eval '1 + 2'        # 3
./gw eval 'sum(x * x for x in range(1, 5))'   # 30
```

Buat berkas `halo.gw`:

```gw
print("halo dunia")
print(2 + 3)
```

Jalankan, periksa tanpa menjalankan, dan bangun jadi executable:

```sh
./gw run halo.gw         # halo dunia / 5
./gw check halo.gw       # diam + kode keluar 0 kalau benar
./gw build halo.gw -o halo
./halo
```

Hasil `gw build` satu executable statis: salin berkas itu saja ke
Linux x86-64 lain dan langsung jalan. Perintah lain yang akan
dipakai di tutorial ini: `gw test` (tes), `gw fmt` (format),
`gw guide` (ringkasan sintaks yang bisa dijalankan), dan
`gw run file.gw -- argumen` (argumen program).

Catatan: `gw run` dan `gw eval` mengompilasi lalu menjalankan kode
asli di mesinmu. Ini **bukan sandbox** — jalankan hanya kode yang
dipercaya.

## 2. Variabel dan tipe

`let` membuat variabel, `=` mengubahnya. Tipe ditebak dari nilai
pertama dan tidak bisa berubah di tengah jalan.

```gw
let nama = "Rina"      // str
let umur = 20            // int (64-bit)
let suhu = 36.5          // float (64-bit)
let lulus = true         // bool
umur += 1
print(nama, umur, suhu, lulus)   // Rina 21 36.5 true
print("halo ${nama}, umur ${umur}")   // interpolasi string
```

Aturan yang sering bikin kaget:

- `int` dan `float` tidak dicampur otomatis: `1 + 2.5` ditolak saat
  `check`. Ubah dulu: `float(1) + 2.5` atau `int(2.5)`.
- Pembagian `int` membulat ke arah nol: `7 / 2` hasilnya `3`,
  `-7 / 2` hasilnya `-3`. Sisa bagi pakai `%`.
- `+` juga menyambung dua string: `"Rp" + str(5000)`.
- `const` untuk nilai tetap global: `const batas = 10`. Isinya
  literal `int`/`float`/`bool`/`str` (atau const lain), disisipkan
  compiler langsung, dan tidak bisa diubah.
- Titik koma opsional. Komentar pakai `//`.

Operator lengkap: `+ - * / %`, perbandingan `== != < <= > >=`,
logika `&& || !`, dan bitwise `& | ^ ~ << >>` untuk `int`
(literal heksa `0xff`, oktal `0o600` juga bisa).

## 3. Pilihan: `if`, ternari, `match`

```gw
fn kategori(nilai: int) = nilai >= 90 ? "A" : nilai >= 75 ? "B" : "C"

let stok = 3
if stok == 0 {
    print("habis")
} else if stok < 5 {
    print("tipis")
} else {
    print("aman")
}
print(kategori(80))      // B
```

Ternari `syarat ? nilai_benar : nilai_salah` itu `if` versi
ekspresi. Cabang yang tidak dipilih tidak dijalankan, sama seperti
`&&` dan `||` yang berhenti lebih awal.

Buat pilihan tetap yang namanya jelas, pakai `enum` + `match`
(tidak ada fallthrough, tidak perlu `break`):

```gw
enum Status { Pending, Done, Failed }

let s = Status.Done
match s {
    case Status.Done { print("selesai") }
    else { print("belum selesai") }
}
print(s)                 // Status.Done
```

Case biasanya tes kesamaan terhadap subjek, dan subjeknya
boleh nilai apa pun yang bisa dibandingkan: `case 41` dan
`case none` terhadap `int?`, `case ok(7)` terhadap `int!`.
Case berbentuk `some(v)`, `ok(v)`, atau `err(e)` malah
mengikat payload-nya ke nama itu untuk badan case (pakai
`_` untuk membuangnya):

```gw
let maybe: int? = 41
match maybe {
    case some(v) { print(v + 1) }   // 42
    case none { print("kosong") }
}
```

`match` wajib exhaustive: harus menutup semua nilai yang bisa
diambil subjeknya, atau diakhiri lengan `else` berbodi. Subjek
enum butuh satu case per varian, `bool` butuh `true` dan
`false`, `T?` butuh `some(v)` dan `none`, dan `T!` butuh
`ok(v)` dan `err(e)`. Subjek lain (`int`, `str`, record, ...)
selalu butuh lengan `else`, karena case kesetaraan tidak bisa
menutup semua nilai. Case variabel atau `const` tidak pernah
dihitung sebagai penutup — itu membandingkan dengan satu nilai
runtime. Checker menyebutkan yang kurang:
`match is not exhaustive: missing Status.Failed; ...` (E211).
Match exhaustive yang semua lengannya `return` dianggap return
di semua jalur, jadi fungsi yang diakhiri match begitu tidak
butuh `return` penutup.

## 4. Pengulangan

```gw
let xs = [3, -1, 5]
let total = 0
for x in xs {
    if x > 0 { total += x }
}
print(total)             // 8

for i in range(3) { print(i) }        // 0, 1, 2 (akhir tidak ikut)
for i, x in ["a", "b"] { print(i, x) } // indeks + nilai

let n = 0
while true {
    n += 1
    if n == 2 { continue }
    if n > 3 { break }
    print("loop", n)     // loop 1, loop 3
}
```

Reduksi ringkas buat array angka:

```gw
let transaksi = [50, -20, 10]
print(sum(transaksi))                    // 40
print(sum(x for x in transaksi if x > 0)) // 60
print(min(transaksi), max(transaksi))    // -20 50
print(cumsum(transaksi))                 // [50, 30, 40]
```

## 5. Fungsi

Parameter wajib bertipe; tipe hasil ditebak kecuali fungsi rekursif.

```gw
fn bayar(harga, jumlah, diskon: int) = harga * jumlah - diskon
fn faktorial(n: int) -> int = n < 2 ? 1 : n * faktorial(n - 1)

fn sapa(nama: str, salam: str = "halo") = salam + " " + nama
fn total(...nums: int) -> int = sum(nums)

print(bayar(12000, 3, 5000))   // 31000
print(faktorial(5))            // 120
print(sapa("Rina"))          // halo Rina
print(total(1, 2, 3))          // 6
print(total(...[4, 5]))        // 9, spread array ke rest
print("  rina " |> trim() |> upper())   // RINA, pipe ke argumen pertama
```

Bentuk blok memakai `return` eksplisit. Program boleh ditulis
langsung di level atas, atau dibungkus `fn main() { ... }` — pilih
satu. Fungsi juga bisa jadi nilai, dan lambda tidak menangkap
variabel luar (state lewat record, bab 7):

```gw
fn ganda(x: int) -> int = x * 2
let cb: fn(int) -> int = ganda
let inc = fn(x: int) -> int = x + 1
print(cb(21), inc(41))   // 42 42
```

## 6. Array dan map

Array homogen `[T]`, indeks mulai 0, isinya tidak bisa diubah di
tempat (`xs[0] = 1` ditolak). `append` mengembalikan array baru.

```gw
let xs = [3, 1, 2]
print(xs[0], len(xs))            // 3 3
print(append(xs, 9))             // [3, 1, 2, 9], xs tetap [3, 1, 2]
print(sort(xs), reverse(xs))     // [1, 2, 3] [2, 1, 3]
print([x * 2 for x in xs if x > 1])  // [6, 4] comprehension
print(2 in xs, xs[1:])           // true [1, 2]
let kosong: [int] = []           // array kosong perlu anotasi tipe
```

Map itu kamus kunci `str` ke nilai sejenis, urutan sisipan dijaga,
dan map adalah referensi bersama (alias melihat perubahan yang
sama):

```gw
let attrs = {"id": "abc"}
attrs["from"] = "628@s.whatsapp.net"
print(map_get(attrs, "x", "-"))  // - (bawaan kalau kunci tidak ada)
print(map_has(attrs, "id"))      // true
for k in attrs { print(k + "=" + attrs[k]) }
print(map_keys(attrs), len(attrs))
```

Membaca kunci yang tidak ada (`attrs["x"]`) menghentikan program
dengan error `R009` berlokasi; pakai `map_get`/`map_has` kalau
kuncinya belum tentu ada. Map kosong perlu anotasi:
`let m: {str: int} = {}`.

Tuple dan destructuring buat nilai berpasangan:

```gw
let pair = (1, "satu")
let (num, word) = pair
let [a, b] = [10, 20]
print(num, word, a + b)  // 1 satu 30
```

## 7. Record dan method

Record itu cetakan data bernama. Field tanpa default wajib diisi,
field berdefault boleh dilewati. Method memakai `self`; tidak ada
`class` dan tidak ada inheritance — gabungkan record di dalam
record (komposisi).

```gw
record User {
    name: str,
    age: int = 0,
    fn greet(prefix: str = "halo") -> str = prefix + " " + self.name
    fn adult() -> bool = self.age >= 18
}

let u = User{name: "Rina", age: 20}
print(u.greet())         // halo Rina
print(u.adult())         // true
u.age += 1
let {name, age} = u
print(name, age)         // Rina 21
```

Record juga referensi bersama seperti map. Record boleh rekursif
lewat array/map, pola buat data bersarang:

```gw
record Node { tag: str, attrs: {str: str}, kids: [Node] }
let node = Node{tag: "iq", attrs: {"id": "abc"}, kids: []}
node.kids = append(node.kids, Node{tag: "pair", attrs: {}, kids: []})
print(node.kids[0].tag)  // pair
```

## 8. Nilai yang mungkin tidak ada / mungkin gagal

Dua pola resmi, tidak ada exception:

- `T?` optional: nilainya `T` atau `none`.
- `T!` result: `ok(nilai)` atau `err("pesan")`.

```gw
let maybe: int? = none
print(maybe ?? 42)               // 42

record User { name: str }
let user: User? = User{name: "Rina"}
print(user?.name ?? "-")         // Rina, ?. aman kalau none
if let name = user?.name { print(name) }

fn parse_age(text: str) -> int! {
    let n = parse_int_try(text)
    if len(n) == 0 { return err("bukan angka: " + text) }
    return ok(n[0])
}
if ok age = parse_age("33") { print(age) } else { print("gagal") }
print(parse_age("x"))            // err(bukan angka: x)
```

Di dalam fungsi `-> T!`, `try expr` meneruskan error otomatis.
Pola ketiga yang sering muncul di stdlib: `[T]` berisi satu elemen
kalau sukses, kosong kalau gagal — contohnya `parse_int_try` di
atas, `json_parse`, `base64_decode`, dekripsi `_try`, dan
kompresi. Selalu cek `len(...) == 0` dulu sebelum mengambil `[0]`.

## 9. Teks, regex, JSON

```gw
print(split("a,b,c", ","))       // [a, b, c]
print(join(["a", "b"], "-"))     // a-b
print(trim("  halo  "), upper("halo"), replace("aaa", "a", "b"))
print(contains("halo", "al"), substr("halo dunia", 5, 10))  // true dunia
print("halo"[0], "halo"[1:3])    // h al
print(len("héllo"))              // 5, len str menghitung code point
```

Regex-nya anti-ReDoS (tidak ada backtracking), pola jahat tidak
bisa membuat program macet. Pola invalid tidak menjatuhkan
program:

```gw
print(regex_find("^\\.([a-z]+) (.+)$", ".menu halo"))  // [.menu halo, menu, halo]
print(regex_match("^[0-9]+$", "12345"))               // true
print(regex_replace("[0-9]+", "a1b22", "#"))          // a#b#
print(regex_valid("(a+)+$"))                          // [] = valid
```

JSON dua tingkat: getter cepat dari teks, atau dokumen `Json`
buat dibangun dan ditelusuri:

```gw
print(json_get_str("{\"nama\":\"Rina\"}", "nama", "-"))  // Rina
let doc = json_parse("[1,2,3]")
if len(doc) > 0 { print(json_stringify(doc[0])) }          // [1,2,3]
print(json_stringify({"a": 1}))                            // {"a":1}
```

Daftar lengkap fungsi teks/array/JSON/tanggal/math/encoding ada
di `STDLIB.md`.

## 10. Berkas, argumen, lingkungan

```gw
print(args())                    // argumen sesudah --
print(env_get("HOME", "-"))      // variabel lingkungan + bawaan
print(write_file("catatan.txt", "halo"))
print(read_file("catatan.txt"))  // halo
print(exists("catatan.txt"))     // true
```

`read_file` berkas yang tidak ada menghentikan program; cek
`exists` dulu buat berkas opsional. Buat data penting pakai tulis
atomik — pembaca tidak pernah melihat isi setengah jadi, dan mode
izinnya persis:

```gw
print(write_file_atomic("data.json", "{}", 0o600))
print(file_mode("data.json"))    // 384
```

`input()` membaca satu baris stdin. Menjalankan program lain
tanpa shell (aman dari injeksi perintah):

```gw
let r = run_cmd(["echo", "halo"], 5000, 4096)
print(r[0], trim(r[1]))          // 0 halo
```

## 11. Modul dan paket

Berkas besar dipecah: berkas yang diimpor hanya berisi fungsi,
record, enum, dan const — tanpa pernyataan lepas dan tanpa `main`.

```gw
// stock.gw
fn stok_ambil(db: str, nama: str) -> int = int(db_get(db, nama, "0"))
```

```gw
// main.gw
import "stock.gw"
import "std:db"
fn main() { print(stok_ambil("/tmp/stok.json", "kopi")) }
```

Modul bawaan `std:` yang tersedia antara lain: `std:queue`
(antrean), `std:set` (himpunan string), `std:http` (klien dan
server dengan routing) / `std:https`, `std:db` (database
key-value JSON persisten), `std:task`, `std:sql` (SQLite dengan
parameter terikat), `std:ui` (tabel/menu terminal), `std:uuid`,
`std:base32`, `std:jsonpath`. Daftar lengkapnya di `STDLIB.md`;
contohnya di `examples/stdlib3.gw` dan `examples/sqlite.gw`.

Paket lokal: `gw pkg init`, lalu `gw pkg add NAME PATH` menyalin
folder `.gw` ke `.gw-packages/NAME`, diimpor dengan
`import "pkg:NAME/file.gw"`. Belum ada registry publik; paket
adalah folder lokal yang kamu kendalikan sendiri.

Cek modul tanpa titik masuk pakai `gw check --lib stock.gw`.

## 12. Error: cara membacanya

`gw check` berhenti di error pertama, satu baris, dengan lokasi:

```text
halo.gw:1:9 E213 cannot apply '+' to int and bool
```

Formatnya `berkas:baris:kolom KODE pesan`. Kode `E...` error saat
check (program belum jalan), `R...` error saat runtime (overflow,
indeks di luar batas, kunci map hilang, bagi nol `int`, rekursi
terlalu dalam). Buat alat/AI ada mode JSON:
`gw check halo.gw --json` memberi `file`, `line`, `column`,
`code`, `message`.

Kebiasaan yang menyelamatkan: jalankan `gw check` dulu sebelum
`gw run`, dan buat input dari luar (jaringan, berkas, pengguna)
pakai varian yang tidak abort — `parse_int_try`, `json_parse`,
`*_decrypt_try`, `zlib_decompress(data, cap)` dengan cap eksplisit,
regex yang invalid pun aman.

## 13. Tes dan format

```gw
// hitung_test.gw
fn total(harga, jumlah: int) = harga * jumlah
assert_eq(total(12000, 3), 36000)
assert(total(0, 5) == 0, "gratis tetap nol")
print("ok")
```

```sh
./gw test hitung_test.gw   # ok hitung_test.gw, gagal = kode keluar bukan 0
./gw fmt hitung_test.gw    # format di tempat
./gw fmt hitung_test.gw --check   # periksa saja, tidak mengubah
```

## 14. Proyek utuh: aplikasi catatan

Contoh proyek kedua ada di `examples/notes-project/` (yang
pertama `examples/cashier-project/`). Isinya tiga berkas `.gw`:

- `notes.gw` — modul: record `Catatan` dengan method `label()`,
  muat/simpan JSON atomik mode `0600`, tambah/cari/selesai/hapus.
- `main.gw` — titik masuk: membaca `args()`, memilih perintah.
- `notes_test.gw` — tes modulnya.

Jalankan:

```sh
./gw run examples/notes-project/main.gw -- tambah beli kopi
./gw run examples/notes-project/main.gw -- tambah belajar Gwejh Code
./gw run examples/notes-project/main.gw -- list
# [ ] 1. beli kopi
# [ ] 2. belajar Gwejh Code
./gw run examples/notes-project/main.gw -- cari kopi
./gw run examples/notes-project/main.gw -- selesai 1
./gw run examples/notes-project/main.gw -- hapus 2
./gw run examples/notes-project/main.gw -- list
# [x] 1. beli kopi
./gw test examples/notes-project/notes_test.gw
./gw build examples/notes-project/main.gw -o catatan
./catatan list
```

Data tersimpan di `catatan.json` folder saat ini; ganti lewat
`CATATAN_DB=/tmp/catatan.json`. Baca `notes.gw` pelan-pelan:
pola `json_parse` → cek `len == 0` → `json_at`/`json_get` →
`json_as_*_or`, dan sebaliknya `json_array`/`json_object` →
`json_set`/`json_push` → `json_stringify` → `write_file_atomic`,
itu pola standar menyimpan data terstruktur di Gwejh Code.

Latihan lanjutan buat proyek ini:

1. Tambah perintah `list selesai` yang hanya menampilkan yang
   sudah selesai (pakai comprehension + filter).
2. Tambah field `dibuat: int` berisi `wall_ms()` dan tampilkan
   dengan `format_wib`.
3. Ganti penyimpanan JSON manual dengan `std:db` dan bandingkan
   mana yang lebih ringkas buat kasus ini.

## 15. Langkah berikutnya

- `LEARN.id.md` — panduan hafalan lengkap termasuk FFI `extern`,
  event loop TCP, kripto, zlib/gzip, dan arena.
- `STDLIB.md` — referensi per fungsi semua builtin dan modul
  `std:`.
- `examples/` — `foundations.gw` (tur fitur 0.8), `cashier.gw`,
  `stock.gw`, `student-grades.gw`, `voucher.gw`, `schedule.gw`,
  `recap.gw`, `ffi-sdl.gw`, `cashier-project/`, `notes-project/`.
- `./gw guide` — ringkasan sintaks yang bisa dijalankan, cocok
  dikirim ke AI yang belum kenal bahasanya (`--mini` versi pendek).
- `selfhost/` — lexer, parser, dan checker subset yang ditulis
  dalam Gwejh Code sendiri; `sh selfhost/check.sh` membandingkannya
  dengan compiler. Checker-nya mengikuti import relatif `.gw`
  (siklus dan berkas hilang error; `std:`/`pkg:` belum didukung di
  sana). `./gw ast berkas.gw` mencetak pohon sintaksnya.

Yang sengaja tidak ada, biar bahasanya gampang dihafal manusia dan
AI: inheritance/class (komposisi record cukup), closure capture
(state lewat record), generics/interface/trait, async/thread
(event loop satu thread + `fd_poll`), exception (pakai `T!`/`try`),
reflection/macro/operator overload.
