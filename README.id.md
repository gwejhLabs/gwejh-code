<p><img src="docs/logo.svg" alt="Gwejh Code" width="420"></p>

# Gwejh Code

**Bahasa bertipe statis yang ringkas dan menghasilkan satu executable statis — mudah dipelajari manusia, mudah ditulis dan diperbaiki AI.**

[![Versi](https://img.shields.io/badge/version-2.1.6-blue)](https://github.com/gwejhLabs/gwejh-code)
[![Lisensi](https://img.shields.io/badge/license-Apache--2.0-green)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Android%20%7C%20Linux%20%7C%20macOS-lightgrey)](#instalasi)

[English](README.md) · Bahasa Indonesia

Gwejh Code adalah bahasa kecil untuk program command-line. Berkas
sumbernya berakhiran `.gw` dan compiler-nya bernama `gw`. Di Linux
x86-64 hasil build-nya satu executable statis yang bisa disalin ke
mesin Linux x86-64 lain lalu langsung dijalankan; Android arm64,
Linux arm64, dan macOS arm64 membangun dan menjalankan program
lewat compiler C sistem (lihat tabel platform di bagian
Instalasi). Build Windows dan 32-bit belum diterbitkan. Sintaksnya sengaja sempit: satu cara jelas
untuk tiap tugas, tipe diperiksa sebelum program jalan, dan pesan galat
satu baris dengan berkas, baris, dan kolom yang tepat.

```gw
record User {
    name: str,
    age: int = 0,
    fn greet() -> str = "halo " + self.name
}

fn total(...nums: int) -> int = sum(nums)

let user = User{name: "Rina", age: 20}
print(user.greet())
print(total(1, 2, 3))
print([x * 2 for x in [1, 2, 3] if x > 1])
```

```text
halo Rina
6
[4, 6]
```

## Instalasi

Unduh binary `gw` jadi untuk platformmu dari
[GitHub Release v2.1.6](https://github.com/gwejhLabs/gwejh-code/releases/tag/v2.1.6)
(rilis terbaru: <https://github.com/gwejhLabs/gwejh-code/releases>),
periksa terhadap berkas `.sha256` pasangannya atau `SHA256SUMS`
gabungan, lalu cek dengan `./gw --version`. Perintahnya `gw` di
semua platform. Binary dibangun dan di-smoke-test di CI
(`tools/smoke.py`) sebelum dikemas. Dukungannya belum setara di
semua platform — tabel ini keadaan sebenarnya:

| Platform | Binary `gw` | `check`/`fmt`/`lsp`/`wasm`/`emit-c` | `run`/`build`/`test`/`eval` | Program hasil build |
|---|---|---|---|---|
| Linux x86-64 | musl statis | ya | ya, TinyCC tertanam (`--release` butuh `cc`) | satu executable statis |
| Linux arm64 | musl statis | ya | ya, lewat `cc` sistem | executable dinamis biasa |
| macOS arm64 | dinamis | ya | ya, lewat `cc` sistem (Xcode Command Line Tools, `xcode-select --install`) | executable dinamis biasa |
| Android arm64 | musl statis, satu berkas polos (`gw` self-host) | ya | ya, lewat `cc` sistem (clang Termux) | executable dinamis biasa |

Program HTTPS dan `std:sql` tidak menautkan OpenSSL maupun SQLite:
`libssl`/`libsqlite3` di-dlopen pada panggilan pertama, jadi
program tetap ter-build dan jalan tanpa keduanya dan hanya
panggilan itu yang mengembalikan `err` jelas yang menyebut
library yang hilang. Pasang OpenSSL (`brew install openssl@3`
di macOS) / SQLite, atau arahkan `GW_LIBSSL` / `GW_LIBSQLITE3`
ke salinan yang dibundel. Build Linux
arm64 dan macOS lebih baru dari platform acuan Linux x86-64.
Release v2.1.6 menerbitkan Android arm64, Linux x86-64, Linux
arm64, dan macOS arm64; arsip platform hanya diterbitkan bila
job runner CI-nya lolos, jadi keberadaannya adalah buktinya.
Build Windows dan 32-bit belum diterbitkan: leg CI-nya belum
hijau, jadi belum diklaim di sini.

```sh
# Linux / macOS: ekstrak arsip untuk platformmu, lalu
tar -xzf <arsip>.tar.gz
./gw --version

# Android arm64 (Termux): satu berkas polos
mv gwejh-code-2.1.6-android-arm64 gw && chmod +x gw
./gw --version
```

Ada dua cara membangun
compiler dari sumber. `gw` self-host (nama internal
`gwc`) tidak butuh Rust sama sekali: repo ini membawa seed
C yang ter-check-in (`selfhost/seed/`, C hasil emit `gwc` untuk
sumbernya sendiri, lengkap dengan jumlah SHA-256), dan `cc`
sistem cukup untuk membangunnya (`gzip` opsional; `python3`
atau `perl` men-decompress seed tanpanya), lalu ia membangun
ulang dirinya dan harus meng-emit ulang seed itu identik byte
demi byte. Dengan payload TinyCC/musl yang sudah ada --
dibangun sekali dengan `cc`, atau diekstrak dari `gwc` rilis
-- `seed-build.sh --no-cc` mem-bootstrap tanpa `cc` sistem
sama sekali: TinyCC payload meng-compile seed dan `gwc`
membangun ulang dirinya lewat payload itu (`make
seed-no-cc-check` membuktikannya di `PATH` tanpa
`cc`/`gzip`/`tar`). Jalur
itu terbukti di Linux x86-64; job seed Linux arm64 dan macOS di
CI menjalankan bukti yang sama dan mengunggah `gwc` polosnya
sebagai artefak CI hanya sesudah buktinya lolos, tetapi belum
terverifikasi di runner (lihat `selfhost/seed/README.md`).
`gw` self-host bukan pengganti langsung `gw` Rust
(checker/emitter subset; nama perintah `emit`/`emit-wasm`), dan
halaman rilis menerbitkannya, bernama `gw` di dalam arsip,
sebagai arsip `linux-x86_64-selfhost` dan
`linux-arm64-selfhost` plus berkas Android arm64 polos di
samping arsip `gw` Rust -- masing-masing tergantung job
runner-nya lolos, dan yang arm64 membawa `gw` self-host
polos yang `build`/`run`-nya memakai `cc` sistem. Satu
berkas `gw` self-host Linux x86-64 itu membawa payload TinyCC/musl
tertanam di dalamnya
(build seed menanamnya secara default di Linux x86-64 --
`make seed`; `--payload` memaksa penanaman dan
`--no-payload` memaksa gwc polos, yang juga hasil build
default di luar Linux x86-64, dengan alasannya disebut.
Arsip payload ditempel sesudah ELF; gwc memverifikasi
SHA-256-nya, meng-inflate-nya dengan
inflate murni Gwejh Code, dan mengekstraknya secara atomik ke
cache), jadi `build`/`run`-nya tidak butuh `cc` sistem dan
tidak butuh apa pun di samping `gwc`, menghasilkan executable
musl statis. `gwc` polos tanpa arsip tertanam jatuh kembali ke
direktori pendamping `gwc-payload/` di sampingnya (TinyCC +
musl dari `vendor/`), lalu ke `cc` sistem. Lihat
`selfhost/seed/README.md` untuk asal-usul dan dependensi yang
tersisa.

```sh
git clone https://github.com/gwejhLabs/gwejh-code.git
cd gwejh-code
make seed       # gw self-host dari seed C (payload tertanam default di Linux x86-64)
mv gwc gw       # perintahnya gw; gwc hanya nama build internal
./gw check examples/stock.gw
./gw run examples/stock.gw
```

Untuk membangun `gw` Rust-nya sendiri butuh Rust/Cargo 1.77 atau
lebih baru. Linux juga butuh GCC, binutils, dan GNU Make (sumber
TinyCC dan musl sudah disertakan di `vendor/`); macOS membangun
frontend-nya hanya dengan Cargo. Compiler-nya tidak punya
dependensi crate eksternal.

```sh
git clone https://github.com/gwejhLabs/gwejh-code.git
cd gwejh-code
make test       # 162 tes
make build      # target/release/gw
```

Untuk binary `./gw` yang statis dan portabel, tambahkan target musl dulu:

```sh
rustup target add x86_64-unknown-linux-musl
make portable   # membangun lalu memasang ./gw
./gw --version  # Gwejh Code 2.1.6
```

## Langsung coba

```sh
./gw eval 'sum(x * x for x in range(1, 5))'   # 30
./gw check examples/stock.gw                   # diam, kode keluar 0
./gw run examples/stock.gw
./gw build examples/stock.gw -o stok           # satu executable statis
./stok
```

Program ditulis sebagai pernyataan langsung **atau** `fn main()`.
Titik koma opsional. `gw check` tidak menjalankan kode; kalau salah, ia
mencetak satu diagnostik seperti
`main.gw:2:11 E205 unknown variable 'belum_ada'`, atau JSON terstruktur
dengan `gw check --json`. Perlu diingat: `gw run` dan `gw eval`
menjalankan kode yang diberikan — keduanya bukan sandbox kecuali
diminta: `gw run --allow=fs,net,env,process file.gw` (atau
`gw run` self-host dengan flag yang sama, atau
`--allow=none`) hanya
memberi kapabilitas runtime yang disebut dan menolak sisanya
secara fail-closed (`R012`) sebelum operasi dimulai.
`--allow-fs=DIR` (bisa diulang) memberi fs hanya di bawah
root tersebut — path kanonis, symlink ter-resolve, harus di
dalamnya — dan `--allow-net=HOST:PORT` (bisa diulang; host
persis, `*.suffix`, atau `*`, port atau `*`) memberi net
hanya ke endpoint tersebut, dicek sebelum DNS; listen butuh
entri lokal/wildcard, dan operasi socket butuh fd yang
dibuat program lewat operasi tcp yang diizinkan, bukan fd
warisan tebakan. Ini gerbang kapabilitas pada builtin
bahasa, bukan isolasi OS: kapabilitas `process` yang
diberikan (subproses, extern FFI, memori mentah `ptr_*`)
berarti kepercayaan penuh, cek path dan open tidak atomik
terhadap tukar symlink oleh proses lain, dan hostname yang
diizinkan tidak dicek ulang sesudah DNS. `--sandbox-os`
menambah satu lapisan OS di Linux: Landlock mengurung akses
berkas ke root yang diizinkan (plus pengecualian sistem
runtime read-only) dan TCP bind/connect ke port yang
diizinkan di level kernel, diwarisi subproses, dan menolak
jalan bila Landlock tidak bisa menegakkannya; UDP/DNS itu
sendiri dan pemakaian resource tetap tak diatur.

## Fitur

- **Tipe:** `int` (64-bit bertanda, overflow diperiksa), `float` (f64),
  `bool`, `str` (UTF-8), `bytes`, array homogen `[T]`, map berkunci
  string `{str: T}`, record dengan method dan nilai bawaan field, enum
  dengan `match` (wajib exhaustive: semua varian enum,
  `true`/`false`, `some(...)`/`none`, atau `ok(...)`/`err(...)`,
  atau lengan `else` berbodi, yang selalu dibutuhkan subjek lain),
  tuple, optional `T?` dengan `none` / `??` / `?.`, dan
  result `T!` dengan `ok` / `err` / `try`. `int` dan `float` tidak
  pernah dicampur diam-diam.
- **Fungsi:** badan ekspresi (`fn f(x: int) = x + 1`), parameter
  berkelompok, nilai bawaan, rest parameter, spread, pipe
  (`x |> trim()`), function value, dan lambda dengan closure capture by-reference
  (`examples/closure.gw`).
- **Ownership:** `move xs` memindahkan nilai non-copy dan pemakaian
  sesudahnya error kompilasi (`E231`); `borrow xs` membaca tanpa
  memindahkan dan konflik dengan move atau assignment `xs` dalam
  statement yang sama (`E232`). Assignment biasa menghidupkan lagi
  variabel yang moved. Cabang digabung menurut jalur fall-through,
  dan badan loop wajib mengisi ulang variabel luar yang di-move
  sebelum iterasi berikutnya (`examples/ownership.gw`).
- **Olah data:** comprehension dan reduksi
  (`sum(x for x in xs if x > 0)`), slice, interpolasi string
  (`"halo ${name}"`), serta `print` / `str` / `==` struktural untuk
  array, map, dan record.
- **Pustaka standar:** helper teks dan array, regex tanpa backtracking
  (Thompson NFA + Pike VM, pola berbahaya tidak bisa membuat program
  macet), JSON berbatas, tanggal, base64/URL/CRC32, SHA-1/256/512,
  HMAC, HKDF, AES-GCM/CBC, X25519, zlib/gzip dengan batas keluaran,
  berkas dengan penulisan atomik, TCP dengan `fd_poll` untuk event loop
  satu thread, dan `run_cmd` untuk subprocess tanpa shell, lengkap
  dengan batas waktu dan keluaran. Modul: `std:queue`, `std:set`,
  `std:http`, `std:https`, `std:db`, `std:task`, `std:csv`,
  `std:config`, `std:log`, `std:xml`, `std:ws`, `std:sql`, `std:ui`,
  `std:ai`, `std:image`, `std:audio`, `std:math`, `std:path`,
  `std:text`, `std:time`, `std:uuid`, `std:base32`, `std:jsonpath`,
  `std:retry`, `std:validate`, `std:money`, `std:geo`, `std:semver`,
  `std:units`, `std:cache`, `std:ratelimit`, `std:diff`, `std:heap`,
  `std:bloom`, `std:trie`, `std:hash`, `std:color`, `std:fuzzy`,
  `std:glob`, `std:stack`, `std:graph`, `std:unionfind`.
- **FFI:** `extern "m" fn sqrt(x: float) -> float` memanggil fungsi
  library C dengan int/float/bool/str/ptr, record polos by-value,
  callback `fn`, dan varargs. Program yang memanggil extern
  ditautkan ke library sistem dan menjadi binary dinamis biasa.
  Emitter self-hosting mencakup permukaan yang sama untuk libc dan
  libm (C hasil emit menautkan `-lm`); lihat `examples/ffi.gw`.
  `gw bindgen [--lib NAME] [-I DIR] [-D NAME[=VALUE]] [-U NAME]
  [--include-system] [--no-includes] FILE.h` membuat wrapper
  `extern` dari subset header C ber-ABI LP64: preprocessor
  terbatas mengikuti `#include` (kutip: direktori berkas
  peng-include lalu `-I`; sudut: `-I`, plus direktori sistem
  dengan `--include-system`, yang extern-nya tidak memakai
  `--lib`), mengevaluasi kondisional, dan mengekspansi makro
  object/function-like (variadic, stringify `#`, paste `##`)
  dengan makro predefined LP64 Linux yang bisa diubah
  `-D`/`-U`. Prototipe (termasuk varargs dan callback),
  typedef, enum dan konstanta `#define` menjadi deklarasi;
  struct yang semua field-nya menempati slot 8 byte eksak
  menjadi record by-value, dan struct/union berukuran lain
  (field sempit, bitfield, packed atau `#pragma pack`, member
  anonim) mendapat komentar layout LP64, const
  size/align/offset, dan accessor `ptr`. Yang di luar subset
  -- variabel, definisi `static`/`inline`, `float`/`long
  double`/complex C by-value, struct tak eksak atau union
  by-value, return function-pointer -- menjadi komentar
  `// skipped:` yang menyebut alasannya, dan return yang
  lebih lebar dari `int` C diberi `// note:`. Header glibc
  daun membuka lebih sedikit deklarasi karena kondisional
  dievaluasi sungguhan; tambah `--include-system` dan makro
  fitur seperti `-D_GNU_SOURCE` bila perlu. Hasilnya `.gw`
  biasa yang dibuktikan `gw check --lib`, dan `gw bindgen`
self-host
  menghasilkan output identik byte-per-byte
  (`selfhost/sweep-headers.sh` menyapu header sistem host
  dua arah).
- **Paket:** manifest `gwejh.json`, lockfile dengan hash SHA-256, dan
  `gw pkg search` / `gw pkg add` dari indeks publik statis. Pemasangan
  hanya menyalin berkas `.gw`; kode paket tidak pernah dijalankan saat
  dipasang.
- **Self-hosting:** `selfhost/` berisi lexer, parser, checker, dan
  emitter C subset yang ditulis dalam Gwejh Code sendiri, dipecah
  jadi modul pendek di `selfhost/emit/` dan `selfhost/checker/`.
  `gw ast berkas.gw` mencetak pohon sintaks sebagai teks
  berindentasi; `selfhost/parser.gw` mencetak teks yang sama
  byte-per-byte pada 99 berkas, `selfhost/checker.gw` sepakat
  dengan `gw check` pada 186 kasus paritas, dan emitter mencapai
  titik tetap: mengompilasi dirinya dua kali dan dua output C-nya
  identik byte-per-byte (`sh selfhost/bootstrap.sh`). Compiler
  Rust tetap bootstrap tahap 1 yang menghasilkan binary emitter
  pertama.

## Peralatan

| Perintah | Kegunaan |
|---|---|
| `gw check FILE [--json] [--lib]` | Periksa tipe tanpa menjalankan |
| `gw run FILE [-- ARGS...]` | Kompilasi lalu jalankan |
| `gw build FILE [-o PATH] [--release] [--target aarch64]` | Binary mandiri |
| `gw test FILE` | Jalankan assertion, gagal = kode keluar bukan 0 |
| `gw eval '1 + 2'` | Jalankan potongan kode, cetak nilai terakhir |
| `gw fmt FILE [--check]` | Format di tempat |
| `gw ast FILE` | Cetak pohon sintaks sebagai teks berindentasi |
| `gw lsp` | Language server lewat stdio (extension VS Code ada di `editors/vscode/`) |
| `gw pkg init\|search\|add\|install\|verify\|list` | Paket |
| `gw emit-c FILE` | Keluarkan C hasil generate |
| `gw fuzz FILE [N]` | Mutasi parse deterministik, tanpa eksekusi |
| `gw guide [--mini]` | Ringkasan sintaks yang bisa dijalankan, cocok jadi konteks AI |

## Dokumentasi

- [Panduan belajar](LEARN.id.md) — lengkap, langkah demi langkah
- [Tutorial](TUTORIAL.id.md) — dari dasar, berbahasa Indonesia
- [Pustaka standar](STDLIB.md) — semua builtin, per fungsi
- [Keputusan desain](DESIGN.id.md) — kenapa bahasanya tetap sempit
- [Contoh](examples/) — program kecil yang bisa dijalankan dan diubah:
  `cashier.gw`, `stock.gw`, `voucher.gw`, `schedule.gw`, `student-grades.gw`,
  `recap.gw`, `foundations.gw` (tur fitur), `ownership.gw`,
  `ffi-sdl.gw`, plus dua proyek
  banyak berkas
- English: [README.md](README.md), [tutorial](TUTORIAL.md),
  [language guide](LEARN.md)
- Website: <https://gwejhlabs.github.io/gwejh-code/>

## Performa

Enam beban yang sama di beberapa bahasa, checksum keluaran
terverifikasi sama, median 15 kali jalan proses utuh termasuk
startup di VPS lab bersama yang sedang berbeban (pengukuran
2.0.8, 2027-01-02, build `--release`; lebih kecil lebih baik,
milidetik):

| Beban | gw | Go | Python | Node | Rust | PHP |
|---|---:|---:|---:|---:|---:|---:|
| fib(32) rekursif | 12,0 | 24,1 | 733,3 | 293,1 | 14,2 | 235,0 |
| append 500k integer + sum | 8,6 | 32,2 | 141,3 | 336,3 | 9,8 | 47,3 |
| gabung 100k x 10 karakter | 3,7 | 10,1 | 49,2 | 256,0 | 3,3 | 22,8 |
| regex find-all 63 KB x 30 | 47,9 | 315,6 | 233,0 | 355,3 | — | 59,7 |
| map: 100k insert + lookup | 49,6 | 106,7 | 217,2 | 449,7 | 117,5 | 70,3 |
| startup (print 1) | 0,8 | 2,2 | 44,9 | 243,6 | 2,9 | 25,3 |

Pada pengukuran itu `gw --release` tercepat di fib, append,
regex, map, dan startup, sebagian dengan selisih tipis (append
8,6 lawan Rust 9,8); Rust lebih cepat di penggabungan string
(3,3 lawan 3,7), jadi tidak ada klaim tercepat di semua beban.
Targetnya margin 2 kali lipat dari bahasa pembanding pada beban
yang sama; itu tujuan yang sedang dikejar, bukan klaim hasil
hari ini. Angka absolut bergeser di mesin bersama; ulangi di
mesinmu: `python3 benchmark/perf.py --runs 15 --timeout 20`.

## Status dan batasan

Versi 2.1.6 adalah rilis awal untuk program CLI kecil. Binary
`gw` jadi terbit untuk Android arm64, Linux x86-64 (platform
acuan), Linux arm64, dan macOS arm64; build Windows dan 32-bit
belum diterbitkan, seperti dijelaskan di bagian Instalasi.
Batasan di bawah ini berlaku sekarang dan disengaja; semuanya ditulis
apa adanya supaya kamu bisa menilai cocok tidaknya bahasa ini.

  Record bermethod dan komposisi menutup kasus umumnya.
- Kegagalan biasanya nilai (result `T!`, `ok` / `err` / `try`);
  exception ada untuk menembus banyak lapisan panggilan.
- Konkurensi adalah scheduler kooperatif M:N (tahap 2):
  `spawn`/`async` mengantrekan task coroutine ke pool thread
  pekerja (CPU online dibatasi 2..8, atau `GW_WORKERS=1..64`),
  bukan satu thread per future. Di dalam task, `await`,
  `recv`/`recv_timeout`/`select_recv` channel, `future.wait`,
  `sleep_ms`, dan `yield_now` menangguhkan task dan
  membebaskan pekerjanya, jadi menunggu banyak future/channel
  tidak perlu polling `select_recv` manual dan spawn/await
  bersarang tetap jalan bahkan dengan `GW_WORKERS=1`. Thread
  utama bukan task: `await`/`recv`-nya memblokir selagi pool
  menjalankan produsen. Permukaan non-blocking-nya
  `future.ready()` / `future.wait(timeout_ms)`,
  `channel.try_recv()` / `channel.recv_timeout(timeout_ms)` /
  `channel.len()`, `yield_now()`, dan
  `select_recv(ch1, ch2, ..., timeout_ms) -> (int, T?)` yang
  menunggu beberapa channel berelemen sama dalam satu
  panggilan dan mengembalikan indeks asal nilainya
  (`-1`/`none` saat timeout, throw bila semua channel
  tertutup dan kosong; lihat `examples/scheduler.gw`).
  Preemption titik-aman meng-yield task yang jatah waktunya
  (`GW_TASK_SLICE_MS`, bawaan 5, `0` menonaktifkan) habis
  selagi task lain mengantre, dicek di back-edge loop dan
  masuk fungsi; ini kooperatif, bukan preemption sinyal
  asinkron, jadi panggilan native/`extern` yang lama tetap
  memegang pekerjanya sampai kembali. Builtin memblokir di
  dalam task (`tcp_accept`/`tcp_recv`/`tcp_send`/
  `tcp_connect`/`tcp_poll`/`tcp_recv_timeout`/
  `tcp_connect_timeout`/`tcp_reactor_wait`, `fd_poll`, baca/
  tulis/salin/daftar file, `input`, `read_key`, `run_cmd`,
  `https_request`) jalan di thread pembantu selagi task
  tertangguh, jadi tidak memegang pekerja. Bila thread utama
  memblokir di `await`/`recv`/`select_recv` tanpa batas dan
  tidak ada task siap/berjalan, timer, atau panggilan
  memblokir yang bisa membangunkan apa pun, program gagal
  `R013` deadlock alih-alih menggantung (nonaktif setelah
  ada thread `extern`/asing, karena kode C masih bisa
  mengirim). Kedalaman panggilan per task dibatasi 8192.
  Windows dan arsitektur lain tanpa context switch tetap
  satu thread per future dengan `await`/`recv` memblokir
  tanpa perilaku scheduler tahap 2. Nilai mutable
  bersama perlu channel atau sinkronisasi lain.
- Memori hybrid: alokasi arena plus kolektor penelusur yang
  membebaskan blok arena utuh yang tidak berisi objek hidup. Blok
  dengan satu objek hidup dipertahankan utuh, jadi fragmentasi
  dibatasi ukuran blok, bukan ukuran objek. `arena_mark` /
  `arena_reset` tetap jalan untuk iterasi loop.
- `std:http` hanya HTTP polos. `std:https` klien OpenSSL native
  yang men-dlopen `libssl` pada panggilan pertama (`GW_LIBSSL`
  menyebut salinan bundel); tidak ada yang ditautkan, dan
  library yang hilang menjadi `err` jelas, sama seperti
  `std:sql` dan `libsqlite3` (`GW_LIBSQLITE3`).
- Callback FFI menangkap lewat pool 32 slot trampoline per
  parameter extern, jadi panggilan bersarang atau bersamaan ke
  extern yang sama masing-masing menjaga closure-nya sendiri.
  Callback yang masuk dan selesai selama panggilan dianggap
  sinkron dan slotnya dibebaskan; yang belum pernah masuk
  (`atexit`, start routine thread yang belum jalan) atau masih
  berjalan saat panggilan kembali dipin sebagai root GC, jadi
  koleksi sebelum callback pertamanya tidak bisa membebaskannya
  dan `arena_reset` menolak selama ia terpin. Slot terpin
  dipakai ulang round-robin hanya bila tidak ada slot bebas,
  jadi paling banyak 32 callback tertahan per parameter yang
  tetap berbeda; callback yang masuk dan selesai selama
  panggilan pendaftaran dan juga ditahan untuk panggilan
  berikutnya tampak sinkron, jadi slotnya bisa dipakai ulang.
  Salinan `str` yang diberikan ke extern yang juga mengambil
  callback dipin di ring terbatas, bukan dibebaskan saat
  kembali, karena sisi asing bisa menahannya. Alokasi tetap
  tanpa kunci sampai panggilan extern pertama, lalu memakai
  jalur tersinkronisasi. Callback bisa berjalan di thread asing
  buatan library, sebelum spawn apa pun: `gc_collect` /
  `arena_reset` menolak sejak itu, karena stack thread itu
  tidak pernah dipindai sebagai root.
- Checker self-hosting adalah subset: import relatif `.gw` diikuti
  transitif, import `pkg:` dicari lewat `.gw-packages` ke atas
  seperti compiler, modul `std:` yang dikenal mendaftarkan
  signature penuh sehingga argumen std dicek seperti fungsi
  pengguna, assignment ke const ditolak, dan builtin di luar
  tabelnya bertipe unknown.
  Compiler Rust yang menentukan.
- Target Wasm adalah subset: int, float, bool, str, `[int]`, `[str]`,
  record beserta method-nya, map `{str: int}`, enum, optional
  `T?`, dan result `T!` / `(T, E)!` (`ok`/`err`, `if ok`, `try`,
  `is_none`, `unwrap_or`). Bool tercetak 1/0 lewat import host,
  dan pembagian nol atau kunci map yang tidak ada membuat modul
  trap. Sisanya error menyebut konstruksinya; lihat
  `examples/wasm.gw` sampai `examples/wasm12.gw`.
  `gw emit-wasm` self-host juga mencakup
  throw/catch/finally, nilai `bytes`, `type_name`, extern
  umum sebagai import host `env.<nama>`, `std:http` lewat
  import host (`http_serve` jalan di dalam modul di atas
  host tcp), dan builtin tcp/clock/fs sebagai import host
  `env.<nama>`, method scheduler channel dan
  `select_recv`, `future.ready()`/`wait(ms)`, dan
  builtin `ptr` di atas linear memory, konversi
  `int(str)` dengan baris abort native `R008`/`R001`,
  dan mencetak `ptr` atau closure dalam bentuk native
  tingkat atas dan slot kontainer; fungsi
  rest/async/extern sebagai nilai dan `run_cmd`
  ditolak jelas di sana.
- Pemeriksaan ownership hanya definite-move, tanpa lifetime:
  `borrow xs` berlaku satu statement dan nilai pinjamannya nilai
  biasa. Variabel yang di-move di satu cabang saja dianggap hidup
  sesudah cabang; loop lebih ketat dan menolak move itu kecuali
  variabel diisi ulang di badan loop.

## Rilis terakhir

- **2.1.6** — kecepatan compile dan runtime:
  ringkasan race menjadi worklist (hanya pemanggil
  ringkasan yang berubah yang jalan ulang), memo
  chain hanya dikonsultasi di dalam fold aktif,
  pemindaian tabel berjalan di tempat, snapshot
  scope diadopsi alih-alih disalin, dan chain
  panjang berjalan iteratif dengan edge
  terdeduplikasi — chain method/pipe/coalesce/
  concat 20.000 tautan kini lulus check dan emit
  alih-alih gagal R006. Collector menyimpan blok
  di array registry dengan mark generasi (tanpa
  pass pembersihan, sort di tempat, sweep
  memadatkan yang hidup), dan header_rest
  meng-cache substring-nya. Pengukuran lane: emit
  gwc.gw 52,4 detik ke 38,7 detik melintasi dua
  tahap pertama, waktu fase GC turun lagi di tahap
  3, keluaran identik byte-per-byte dan titik
  tetap terjaga. Startup tidak lagi menyelesaikan
  puncak stack GC sampai collection pertama, dan
  lantai auto-collect turun ke 1 MiB sehingga hasil
  besar berumur pendek memakai ulang blok cache
  (RSS puncak loop regex 7,4 ke 5,1 MiB pada
  pengukuran lane). Seed disegarkan sekali di
  rilis ini.

- **2.1.5** — bukti diferensial CLI dan std
  satu-sumber: tools/cli-diff.py menjalankan kasus
  argv/stdin/env terbatas melawan kedua compiler,
  yang menemukan dan memperbaiki korupsi trigraph
  C99 pada literal string di emitter self-host
  (tanda tanya di-escape di setiap titik emisi
  literal C, kasus 99-trigraph-str), dan marker
  sandbox warisan tidak lagi men-sandbox compiler
  itu sendiri — build compiler-entry
  membersihkannya sebelum main sementara program
  user tetap fail-closed dan tidak ada sumber yang
  bisa opt-out. Modul std punya satu salinan
  authored; wrapper hasil generate, satu tabel
  modul Rust, dan delegasi Wasm dijaga probe
  diferensial signature/origin untuk semua 46
  modul. Seed disegarkan sekali di rilis ini.

- **2.1.4** — margin runtime jauh di depan: kunci
  map yang langsung dipakai operasi map dibangun
  di buffer stack (lookup tidak mengalokasi apa
  pun, insert menyalin ke blob kunci milik map),
  pertumbuhan builder langsung lompat ke buffer
  kerjanya, dan local yang terbukti tanpa alias
  append/concat tanpa cek tip tiap iterasi; fungsi
  trap noreturn+cold sehingga aritmetika tercek
  menjaga jalur cepatnya, blok arena besar yang
  mati di-cache dan dipakai ulang alih-alih
  refault halaman, dan regex_find_all memakai
  ulang scratch span per-thread. RSS map 100k
  8,9 ke 3,6 MiB pada pengukuran lane. Workflow
  release kini menerbitkan hanya platform yang
  hijau di CI dengan nama perintah `gw` dan nama
  aset gwejh-code-<versi>-<platform>, termasuk
  berkas tunggal Android arm64. Seed disegarkan
  sekali di rilis ini.

- **2.1.3** — keluarga regex Wasm, capture reader
  E233, dan build self-host lebih cepat: backend
  Wasm meng-inline regex_find, regex_find_all,
  regex_split, regex_replace, dan regex_valid di
  atas prelude Pike VM dengan slot capture,
  prioritas greedy/lazy, advance empty-match native,
  grup capture split, template replacement, dan
  pesan regex_valid identik byte-per-byte dengan
  native; deklarasi user membayangi hanya nama
  regex-nya sendiri (kasus 86-regex-shadow), dan
  builder append tanpa alias tumbuh di tempat
  alih-alih menyalin per append, sehingga loop
  builder 200.000 elemen jalan di host Wasm cocok
  dengan `gw run`. Batas persis step-limit masih
  bisa beda pada pola ekstrem. Kedua checker kini
  menjaga capture reader spawn transitif dan handler
  field tersimpan tetap hidup, sehingga tulisan
  enclosing sesudah spawn adalah E233 yang menyebut
  closure spawn, dan await menggabungkan reader.
  Pruner payload `gw` self-host kini linear-time:
  build hello 4,47 detik ke 1,18 detik median
  dengan keluaran identik byte-per-byte, sisanya
  kebanyakan re-hash manifest payload yang
  disengaja. Perintahnya `gw` di mana-mana; compiler
  self-host (nama internal gwc) dikirim bernama
  `gw` di arsip selfhost dan Android. Seed
  disegarkan sekali di rilis ini.

- **2.1.2** — sandbox tahap 2 dan scheduler M:N
  tahap 2: `--allow-fs=DIR` memberi fs hanya di
  bawah root kanonis (pelarian symlink dan symlink
  menggantung ditolak), `--allow-net=HOST:PORT`
  memberi net hanya ke endpoint itu yang dicek
  sebelum DNS, operasi socket butuh fd yang dibuat
  operasi tcp yang diizinkan (handle palsu ditolak,
  menutupnya no-op), dan `--sandbox-os` menambah
  kurungan Landlock Linux atas root fs dan port TCP
  di tingkat kernel, diwarisi subprocess dan
  fail-closed bila Landlock tidak bisa
  menegakkannya; gerbang builtin saja tetap bukan
  isolasi OS, dan cek path serta open tidak atomik
  melawan pertukaran symlink tanpa lapisan
  Landlock. Scheduler mendapat preemption safe-point
  (`GW_TASK_SLICE_MS`, bawaan 5, kooperatif saja),
  offload panggilan blocking sehingga builtin
  tcp/file/input/run_cmd/https di dalam task jalan
  di thread pembantu alih-alih menahan worker, dan
  deteksi deadlock R013 alih-alih menggantung bila
  tak ada yang bisa membangunkan thread utama
  (mati begitu ada thread extern/asing). Sandbox
  dan scheduler berpadu: cek endpoint dan fd jalan
  sebelum offload, dan runtime native menjaga
  ejaan lapisan platform. Seed disegarkan sekali
  di rilis ini.
