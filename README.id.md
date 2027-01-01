<p><img src="docs/logo.svg" alt="Gwejh Code" width="420"></p>

# Gwejh Code

**Bahasa bertipe statis yang ringkas dan menghasilkan satu executable statis — mudah dipelajari manusia, mudah ditulis dan diperbaiki AI.**

[![Versi](https://img.shields.io/badge/version-1.9.9-blue)](https://github.com/gwejhLabs/gwejh-code)
[![Lisensi](https://img.shields.io/badge/license-Apache--2.0-green)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-lightgrey)](#instalasi)

[English](README.md) · Bahasa Indonesia

Gwejh Code adalah bahasa kecil untuk program command-line. Berkas
sumbernya berakhiran `.gw` dan compiler-nya bernama `gw`. Di Linux
x86-64 hasil build-nya satu executable statis yang bisa disalin ke
mesin Linux x86-64 lain lalu langsung dijalankan; macOS arm64
membangun dan menjalankan program lewat `cc` sistem, dan Windows saat
ini baru mendukung perintah frontend (lihat tabel platform di bagian
Instalasi). Sintaksnya sengaja sempit: satu cara jelas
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

Binary `gw` jadi untuk tiap platform di bawah diterbitkan di
[halaman Releases](https://github.com/gwejhLabs/gwejh-code/releases)
dari tag versi, dibangun dan di-smoke-test di CI (`tools/smoke.py`).
Dukungannya belum setara di semua platform — tabel ini keadaan
sebenarnya:

| Platform | Binary `gw` | `check`/`fmt`/`lsp`/`wasm`/`emit-c` | `run`/`build`/`test`/`eval` | Program hasil build |
|---|---|---|---|---|
| Linux x86-64 | musl statis | ya | ya, TinyCC tertanam (`--release` butuh `cc`) | satu executable statis |
| macOS arm64 | dinamis | ya | ya, lewat `cc` sistem (Xcode Command Line Tools, `xcode-select --install`) | executable dinamis biasa |
| Windows x86-64 | dinamis | ya | belum — galat `E_BUILD` yang jelas | — |

Di macOS, program HTTPS juga butuh OpenSSL (`brew install openssl@3`);
di Linux program itu menautkan `libssl.so.3` sistem. Build macOS dan
Windows masih baru: CI membangun dan men-smoke-test-nya di tiap
perubahan, tetapi Linux x86-64 tetap platform acuannya.

Ada dua cara membangun compiler dari sumber. `gwc` yang
self-hosted tidak butuh Rust sama sekali: repo ini membawa seed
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
itu terbukti di Linux; `gwc` bukan pengganti langsung `gw`
(checker/emitter subset; nama perintah `emit`/`emit-wasm`), dan
halaman rilis menerbitkannya sebagai arsip
`linux-x86_64-gwc-seed` di samping arsip `gw`. Satu berkas `gwc`
itu membawa payload TinyCC/musl tertanam di dalamnya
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
make seed       # ./gwc dari seed C (payload tertanam default di Linux x86-64)
./gwc check examples/stock.gw
./gwc run examples/stock.gw
```

Untuk membangun `gw` Rust-nya sendiri butuh Rust/Cargo 1.77 atau
lebih baru. Linux juga butuh GCC, binutils, dan GNU Make (sumber
TinyCC dan musl sudah disertakan di `vendor/`); macOS dan Windows
membangun frontend-nya hanya dengan Cargo. Compiler-nya tidak punya
dependensi crate eksternal.

```sh
git clone https://github.com/gwejhLabs/gwejh-code.git
cd gwejh-code
make test       # 158 tes
make build      # target/release/gw
```

Untuk binary `./gw` yang statis dan portabel, tambahkan target musl dulu:

```sh
rustup target add x86_64-unknown-linux-musl
make portable   # membangun lalu memasang ./gw
./gw --version  # Gwejh Code 1.9.9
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
menjalankan kode yang diberikan — keduanya bukan sandbox.

## Fitur

- **Tipe:** `int` (64-bit bertanda, overflow diperiksa), `float` (f64),
  `bool`, `str` (UTF-8), `bytes`, array homogen `[T]`, map berkunci
  string `{str: T}`, record dengan method dan nilai bawaan field, enum
  dengan `match`, tuple, optional `T?` dengan `none` / `??` / `?.`, dan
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

## Status dan batasan

Versi 1.9.9 adalah rilis awal untuk program CLI kecil, dengan Linux
x86-64 sebagai platform acuan dan dukungan macOS/Windows seperti
dijelaskan di bagian Instalasi.
Batasan di bawah ini berlaku sekarang dan disengaja; semuanya ditulis
apa adanya supaya kamu bisa menilai cocok tidaknya bahasa ini.

  Record bermethod dan komposisi menutup kasus umumnya.
- Kegagalan biasanya nilai (result `T!`, `ok` / `err` / `try`);
  exception ada untuk menembus banyak lapisan panggilan.
- `await` memblokir thread sekarang sampai future selesai; bukan
  suspensi kooperatif. Permukaan scheduler non-blocking-nya
  `future.ready()` / `future.wait(timeout_ms)`,
  `channel.try_recv()` / `channel.recv_timeout(timeout_ms)` /
  `channel.len()`, `yield_now()`, dan
  `select_recv(ch1, ch2, ..., timeout_ms) -> (int, T?)` yang
  menunggu beberapa channel berelemen sama dalam satu
  panggilan dan mengembalikan indeks asal nilainya
  (`-1`/`none` saat timeout, throw bila semua channel
  tertutup dan kosong): poll banyak future/channel
  dan blokir hanya sampai deadline berikutnya (lihat
  `examples/scheduler.gw`). Task yang tidak pernah
  await, sleep, atau yield memegang thread pekerjanya. Nilai
  mutable bersama perlu channel atau sinkronisasi lain.
- Memori hybrid: alokasi arena plus kolektor penelusur yang
  membebaskan blok arena utuh yang tidak berisi objek hidup. Blok
  dengan satu objek hidup dipertahankan utuh, jadi fragmentasi
  dibatasi ukuran blok, bukan ukuran objek. `arena_mark` /
  `arena_reset` tetap jalan untuk iterasi loop.
- `std:http` hanya HTTP polos. `std:https` klien OpenSSL native;
  program yang memakainya menautkan `libssl.so.3`, program lain
  tetap statis.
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
  `gwc emit-wasm` self-hosted juga mencakup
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

- **1.9.9** — pola match pengikat dan spawn closure
  tersimpan di emitter: `case some(v)` / `case ok(v)` /
  `case err(e)` mengikat payload-nya (`_` membuang;
  kasus bersaudara boleh mengikat nama sama dengan tipe
  berbeda; bentuk subjek yang salah adalah E211 dan
  nama yang sudah dipakai adalah E204, identik dari
  kedua checker) di checker Rust, emitter C, dan
  backend Wasm serta di checker, emitter, dan backend
  Wasm .gw. Backend Wasm Rust juga kini match atas
  subjek optional, result, dan array dengan kesetaraan
  struktural, seperti backend Wasm .gw sebelumnya.
  Emitter C self-hosted kini men-spawn nilai closure
  tersimpan -- variabel, elemen kontainer, atau field
  record -- lewat satu helper ter-cache per tipe
  closure, dengan capture dibaca lewat sel bersamanya
  saat dipanggil dan throw worker muncul lagi di await;
  closure tersimpan mana yang boleh di-spawn tetap
  keputusan E233 checker. Korpus persis pada 316 kasus
  tolak, 51 ok, dan 8 strict; korpus emit 155 positif
  dan 42 negatif, kasus positif Wasm 15 menjadi 16.
  Seed diperbarui sekali di rilis ini.

- **1.9.8** — residu checker ditutup dan kolektor GC
  hasil emit lebih cepat: closure spawn tersimpan menjaga
  identitasnya lewat pilihan ternary dan append (capture
  read-only diterima, cabang yang menulis adalah E233
  persis), aritas `select_recv` adalah E207 dan shadow
  lokal `select_recv` menang (shadow bukan fungsi adalah
  E206 persis), `some(value)` adalah konstruktor optional
  di ekspresi dan pola match (bisa di-shadow `some` milik
  user atau lokal), dan ternary optional beranotasi
  menjaga konteks optional-nya, jadi cabang `none`
  diterima untuk nilai optional, lambda ber-return
  optional, dan penugasan fungsi optional; emit native,
  emitter .gw, dan kedua backend Wasm menangani
  `some(value)` dan ternary optional. Korpus persis pada
  313 kasus tolak, 50 ok, dan 8 strict; korpus emit 153
  positif dan 42 negatif, kasus positif Wasm 14 menjadi
  15. Kolektor hasil emit menyimpan buffer scratch-nya
  antar-koleksi, radix-sort alamat blok, dan menyapu
  dalam urutan alamat: pada pengukuran lane (VPS lab di
  bawah beban, nice) cek seed TinyCC atas `gwc.gw` turun
  dari 150,7/155,3 dtk menjadi 64,0 dtk dan cek cc -O1
  dari 62,2 dtk menjadi 48,1 dtk, keluaran emit identik
  byte-per-byte di titik tetap. Seed diperbarui sekali
  di rilis ini.

- **1.9.7** — celah tipe-unknown checker ditutup: fungsi
  rekursif tanpa anotasi return adalah E208 sebelum
  badan mana pun dicek (rekursi mutual, method record,
  lambda terangkat, dan modul impor dalam pengelompokan
  dan urutan laporan call_order Rust), dan lambda tanpa
  anotasi return-nya diinferensi di titik rujukannya,
  jadi field atau method pada hasil panggilan keduanya
  dicek terhadap tipe konkret (void termasuk, E212 di
  nilainya). Korpus persis pada 313 kasus tolak, 47 ok,
  dan 8 strict; hitungan diagnostik LSP check-tools kini
  diambil dari korpusnya sendiri, bukan angka hard-coded.
  Seed diperbarui sekali di rilis ini.

- **1.9.6** — paritas checker untuk urutan argumen builtin
  dan panggilan, method Channel/Future opsional, diagnostik
  instansiasi generik, tipe kembali rekursif, basis void,
  penugasan indeks, dan literal kosong (korpus persis pada
  303 kasus tolak, 45 ok, dan 8 strict); callback extern
  Wasm lewat tabel function-pointer dan bridge host (kasus
  superset 57 menjadi 59, atexit/qsort/bsearch di atas
  tabel dengan handler berbeda urutan terakhir-terdaftar
  dulu, parameter dan hasil record diratakan ke field
  daun); dan batas
  tinggi ekspresi parser dihapus, jadi rantai datar panjang
  di-parse, dicek, dan di-emit linear di Rust dan .gw
  sementara nesting sejati tetap ditolak di kedalaman 48.
  Seed diperbarui sekali di rilis ini.

- **1.9.5** — pool callback FFI reentrant (32 slot per
  parameter callback extern), root GC thread asing, dan
  alokasi terkunci hanya sejak panggilan extern pertama;
  build seed polos kini menyematkan payload TinyCC/musl
  secara bawaan di Linux x86-64, jadi `make seed`
  menghasilkan `gwc` satu berkas tanpa payload pendamping
  dan tanpa cc sistem saat dipakai (`--no-payload` /
  `make seed-plain` untuk menolak). Seed diperbarui sekali
  di rilis ini.

- **1.9.4** — string NUL Wasm, record extern (termasuk
  generik dan turunan), dan nilai `Json` bersarang dan
  polos; ledger kejujuran dokumentasi untuk pengukuran
  1.9.3. Kasus superset Wasm 52 menjadi 57
  (`selfhost/PARITY.md`). Seed diperbarui sekali di rilis
  ini.

- **1.9.3** — race thread runtime, paritas perbandingan dan
  concat array emitter, inferensi generik Wasm termemoisasi
  dan inlining json/std, diagnostik checker, CI seed.
  Diukur pada pohon gabungan (`selfhost/PARITY.md`):
  `cargo test` 158 tes, parser 165 berkas identik
  byte-per-byte dengan `gw ast`, checker 421 kasus paritas,
  korpus emit 151 kasus positif cocok `gw run`
  byte-per-byte dan 42 ditolak jelas, contoh 49/49, Wasm 14
  kasus cocok `gw wasm` byte-per-byte ditambah 52 kasus
  superset cocok `gw run`, driver 29 kasus, titik tetap
  emitter 2.851.864 byte, seed C 5.997.168 byte (930.443
  ter-gzip). Seed diperbarui sekali di rilis ini.
- **1.9.2** — state exception per-thread dengan throw worker
  di await, `float(str)` Wasm dan sisa std, emitter
  std:db/task/ai, paritas kedalaman generik 48. Seed
  diperbarui.
- **1.9.1** — record generik sebagai pointer heap, pemangkasan
  payload dan strip `--release`, bootstrap seed tanpa cc
  sistem, paritas contoh 49/49, batas ekspansi E216. Seed
  diperbarui.
- **1.9.0** — residual parser, lubang builtin unknown checker,
  permukaan driver strict-effects, residual data-race E233.
  Seed diperbarui sekali.

- **1.8.3** — paritas emitter dan Wasm. Emitter
  self-hosted kini meng-emit closure spawn, fungsi
  bernama, dan fungsi async yang mengembalikan tipe apa
  pun yang didukung, channel bertipe elemen apa pun yang
  didukung (nilai non-skalar dibawa terbungkus, dibuka
  di titik await/recv), dan map yang tipe nilainya
  fungsi opsional, menutup tiga penolakan emitter yang
  disebut di 1.8.2. Backend Wasm self-hosted menerima
  fungsi async dan fungsi berparameter default sebagai
  nilai (panggilan lewat nilai menjalankan badannya
  langsung, seperti native), menjawab `env_get` lewat
  host import `env.env_get`, dan menerima builtin host
  di dalam lambda, dengan fungsi pengguna bernama sama
  tetap membayangi builtin-nya. Diukur pada pohon
  gabungan, sembilan suite paralel di clone terpisah:
  `make test` 140 tes, `check.sh` (151 berkas parser
  identik byte-per-byte dengan `gw ast`, 5 berkas rusak
  ditolak sama, 315 kasus checker, korpus emit 122 kasus
  positif cocok `gw run` byte-per-byte dan 33 ditolak
  jelas, titik tetap emitter 2.528.047 byte),
  `check-wasm.sh` (14 kasus cocok `gw wasm`
  byte-per-byte, 33 kasus superset cocok `gw run`, 1
  kasus host-throw tertangkap di modul, 3 ditolak
  jelas), `check-tools.sh` (diagnostik LSP 191/191),
  `check-driver.sh` (26 kasus), `check-gwc.sh` (titik
  tetap terpadu 4.603.839 byte), `check-payload.sh`
  (satu berkas gwc tertanam saja, 4.502.847 byte,
  membangun dan jalan dengan shim cc yang gagal),
  `make seed-check` (seed C 4.603.839 byte, 731.042
  ter-gzip), dan `measure-parity.sh` (emitter pass=44
  reject=0 wrong=0 skip=5, checker agree=49
  disagree=0). Seed diperbarui sekali di rilis ini.
- **1.8.2** — payload tertanam. Satu berkas `gwc` hasil
  seed kini membawa payload TinyCC/musl tertanam di
  dalamnya (`seed-build.sh --payload` menempelkan arsip
  payload sesudah ELF dengan footer magic/panjang/
  SHA-256; gwc memverifikasi SHA-256 arsip, meng-
  inflate-nya dengan inflate murni Gwejh Code, memeriksa
  CRC-32/ISIZE, dan mengekstraknya secara atomik ke
  cache bernama SHA-256), jadi `gwc build`/`run` tidak
  butuh `cc` sistem dan tidak butuh apa pun di samping
  `gwc`, selalu menghasilkan executable musl statis.
  Arsip tertanam yang rusak jatuh kembali ke pendamping
  `gwc-payload/`, lalu `cc` sistem, dengan catatan; gwc
  polos tetap memakai fallback pendamping/cc, dan
  permukaan driver lane-a (build sukses diam, nama
  keluaran bawaan, diagnostik, penjaga keluaran) tidak
  berubah. Diukur pada pohon gabungan, sembilan suite
  paralel di clone terpisah: `make test` 140 tes,
  `check.sh` (151 berkas parser identik byte-per-byte
  dengan `gw ast`, 5 berkas rusak ditolak sama, 315
  kasus checker, korpus emit 119 kasus positif cocok
  `gw run` byte-per-byte dan 33 ditolak jelas, titik
  tetap emitter 2.489.936 byte), `check-wasm.sh` (14
  kasus cocok `gw wasm` byte-per-byte, 28 kasus superset
  cocok `gw run`, 1 kasus host-throw tertangkap di
  modul, 3 ditolak jelas), `check-tools.sh` (diagnostik
  LSP 191/191), `check-driver.sh` (26 kasus),
  `check-gwc.sh` titik tetap terpadu 4.564.243 byte,
  `check-payload.sh` (satu berkas gwc tertanam sendirian,
  4.494.497 byte, menjalankan dan membangun fixture di
  12503 dengan shim cc yang gagal, musl statis
  terverifikasi, fallback terverifikasi, embed ulang
  identik byte-per-byte), `make seed-check` (seed C
  4.564.243 byte, 725.378 ter-gzip, titik tetap,
  self-build, fixture 12503, tanpa Rust), dan parity
  (44 contoh terukur lulus, 0 ditolak, 0 salah, 5
  dilewati, checker sepakat 49/49). Tetap subset, belum
  100% self-hosting: payload tertanam adalah arsip
  tempelan yang diekstrak ke cache, bukan compiler yang
  tertaut ke gwc; build payload tanpa optimasi, garbage
  collection section, atau stripping; jalur seed/payload
  terbukti hanya di Linux x86-64; penolakan sisanya
  dicatat di `selfhost/PARITY.md`.
- **1.8.1** — paritas driver build/run, nilai fungsi rest
  dan `run_cmd` di Wasm, pemeriksaan generik per instansiasi.
  Penolakan `gwc build`/`run` (dan `test`/`eval`) kini
  diagnostik `file:line:column` yang sama dengan `gw` di
  stderr dengan exit 1, termasuk main hilang (E200); build
  tanpa `-o` menulis nama sumber tanpa ekstensi, build sukses
  diam seperti `gw`, penyalahgunaan CLI build/run adalah
  E_CLI tanpa teks usage, dan penjaga output meniru `gw`.
  Backend Wasm menerima fungsi rest dan lambda sebagai nilai
  dan mengemit `run_cmd`/`run_cmd_input` sebagai host import
  `env.run_cmd` dengan semantik timeout/cap/exit native.
  Checker self-hosted memeriksa template generik per
  instansiasi konkret seperti Rust, dan emitter mengemit
  nilai fungsi opsional alih-alih menolaknya. Terukur di tree
  hasil merge: `make test` 140 tes, `check.sh` lulus (151
  berkas parser identik byte-per-byte dengan `gw ast`, 5
  berkas rusak ditolak sama, 315 kasus checker, korpus emit
  119 kasus positif cocok `gw run` byte-per-byte dan 33
  ditolak jelas, titik tetap emitter 2.489.936 byte),
  `check-wasm.sh` (14 kasus cocok `gw wasm` byte-per-byte, 28
  kasus superset cocok `gw run`, 1 kasus host-throw tertangkap
  di modul, 3 ditolak jelas: nilai fungsi async, `env_get`,
  mencetak `ptr`), `check-tools.sh` (diagnostik LSP 191/191),
  `check-driver.sh` (26 kasus), `check-gwc.sh` titik tetap
  terpadu 4.472.953 byte, `check-payload.sh`, `make
  seed-check` (seed C 4.472.953 byte, 713.592 ter-gzip, titik
  tetap, self-build, fixture 12503, tanpa Rust), dan paritas
  (44 contoh terukur lulus, 0 ditolak, 0 salah, 5 dilewati,
  checker sepakat 49/49). Masih subset, bukan self-hosting
  100%: payload masih direktori pendamping, belum tertanam di
  `gwc`; pasangan serve+client dalam satu program Wasm butuh
  thread kedua; sisa penolakan dicatat di `selfhost/PARITY.md`.
- **1.8.0** — paritas driver, payload pendamping, Wasm
  future/ptr, paritas checker/emitter. `gwc --version`
  dan `-V` cocok dengan `gw` byte-per-byte, `gwc check`
  biasa diam saat sukses dengan diagnostik
  `file:line:column` di stderr, `run`/`build` membaca
  stdin, dan `build --target aarch64` meniru `gw`.
  Direktori pendamping `gwc-payload/` di samping `gwc`
  (atau `$GW_GWC_PAYLOAD`) membuat build/run memakai
  TinyCC dan musl-nya tanpa cc sistem, selalu binary
  musl statis; `$CC`/`$GW_MUSL_CC` eksplisit menang,
  `$GW_NO_PAYLOAD=1` menonaktifkannya, dan library
  extern non-libc jatuh ke cc sistem dengan catatan.
  Backend Wasm mendapat `future.ready()`/`wait(ms)` dan
  builtin `ptr` di atas linear memory (mencetak `ptr`
  tetap ditolak). Terukur: `make test` 140 tes,
  `check.sh` lulus (151 berkas parser identik
  byte-per-byte, 301 kasus checker, korpus emit 117
  positif dan 33 ditolak jelas, titik tetap emitter
  2.484.999 byte), `check-wasm.sh` (14 cocok `gw wasm`,
  26 superset cocok `gw run`, 1 host-throw tertangkap,
  3 ditolak jelas), `check-tools.sh` (diagnostik LSP
  181/181), `check-driver.sh` (23 kasus),
  `check-gwc.sh` titik tetap terpadu 4.425.311 byte,
  `check-payload.sh` lulus tanpa cc sistem, `make
  seed-check` lulus (seed C 4.425.311 byte, 704.290
  ter-gzip), dan paritas 44 lulus / 0 salah / checker
  sepakat 49/49. Masih subset, bukan self-hosting
  100%: payload berupa direktori pendamping, bukan
  tertanam di `gwc`.
- **1.7.9** — paritas driver, paritas checker, scheduler
  channel Wasm, bootstrap seed tanpa Rust. `gwc` sekarang
  meniru permukaan driver `gw`: `eval` (nilai terakhir
  dicetak), `test`, `fuzz`, `signatures`,
  `guide`/`guide --mini`, `--licenses`, `check --json`
  (diagnostik JSON Rust) dan `--lib`, masukan stdin, dan
  alias `emit-c`/`wasm`; `check` biasa mempertahankan
  bentuk ok/error `gwc` dan mendapat aturan missing-main
  kecuali `--lib`. Checker self-hosted mencapai paritas
  pada `append`, `ok`/`err`, slicing, `map_get`,
  `unwrap_or`, `assert_eq`, `format`, `min`/`max`, dan
  error unknown-method (280 kasus sepakat dengan
  `gw check`; diagnostik LSP 164/164 persis, termasuk
  posisi error indeks tuple). Backend Wasm mendapat
  permukaan scheduler channel
  (`channel.try_recv()`/`recv_timeout(ms)`/`len()` dan
  `select_recv(...)`) di satu thread eager dan throw
  `read_file`/`read_bytes` host yang tertangkap. Binary
  `gwc` pertama tidak lagi butuh bootstrap Rust: seed C
  ter-check-in (`selfhost/seed/gwc-seed.c.gz`, 4.346.136
  byte C, 692.749 ter-gzip, SHA-256 terverifikasi)
  dibangun hanya dengan cc + gzip di bawah shim
  `gw`/`cargo`/`rustc`/`rustup` yang gagal, meng-emit
  dirinya identik byte-per-byte, dan membangun `gwc.gw`
  (`make seed` / `make seed-check`); CI mendapat job seed
  tanpa Rust dan workflow rilis menerbitkan arsip
  `gwc-seed` Linux x86-64 yang dibangun tanpa Rust.
  Terukur pada pohon hasil merge: `make test` 140 tes,
  `check.sh` lulus (151 berkas parser identik
  byte-per-byte dengan `gw ast`, 5 berkas rusak ditolak
  sama, 280 kasus checker, korpus emit 115 kasus positif
  cocok `gw run` byte-per-byte dan 30 ditolak jelas, titik
  tetap emitter 2.481.714 byte), `check-wasm.sh` (14 kasus
  cocok `gw wasm` byte-per-byte, 24 kasus superset cocok
  `gw run`, 1 kasus host-throw tertangkap di modul, 3
  ditolak jelas: nilai fungsi rest, `ptr_alloc`,
  `run_cmd`), `check-tools.sh` (diagnostik LSP 164/164),
  `check-driver.sh` (19 kasus), `make seed-check` (jumlah
  seed, titik tetap, bangun diri, fixture, tanpa Rust),
  paritas (44 contoh terukur lulus, 0 ditolak, 0 salah, 5
  dilewati, checker sepakat 49/49), dan `check-gwc.sh`
  mencapai titik tetap terpadu 4.346.136 byte dengan
  stage1.c ikut cocok. Tetap subset, bukan self-hosting
  100%: build/run `gwc` butuh cc sistem (tanpa payload
  TinyCC/musl tertanam), penolakan Wasm di atas tetap ada
  plus `future.ready()`/`wait(ms)` di sana, pasangan
  serve+client dalam satu program Wasm butuh thread kedua,
  `spawn` closure bertipe unknown masih bertipe unknown di
  checker self-hosted, dan jalur seed baru terbukti di
  Linux.
- **1.7.8** — method scheduler emitter, `select_recv`,
  host tcp/clock/fs Wasm. Emitter C dapat method scheduler
  (`future.ready()` / `future.wait(timeout_ms)`,
  `channel.try_recv()` / `channel.recv_timeout(timeout_ms)`
  / `channel.len()`, `yield_now()`), jadi
  `examples/scheduler.gw` sekarang ter-emit dan cocok
  native, dan `select_recv(ch1, ch2, ..., timeout_ms) ->
  (int, T?)` multi-channel masuk native (checker/emit/
  runtime Rust, cond select global, tanpa polling) plus
  checker dan emitter self-hosted. Backend Wasm dapat
  builtin tcp/clock/fs sebagai import host `env.<nama>`
  dengan signature dan nilai gagal native, `http_serve`
  di dalam modul di atas host tcp, dan host wat-run
  sungguhan (fs/clock sinkron, tcp lewat daemon socket
  Python). Terukur pada pohon hasil merge: `make test`
  140 tes, `check.sh` lulus (145 berkas parser identik
  byte-per-byte dengan `gw ast`, 236 kasus checker, korpus
  emit 115 kasus positif cocok `gw run` byte-per-byte dan
  30 ditolak jelas, titik tetap emitter 2.481.714 byte),
  `check-wasm.sh` (14 kasus cocok `gw wasm` byte-per-byte,
  22 kasus superset cocok `gw run`, 5 ditolak jelas:
  fungsi rest/async/extern sebagai nilai, `ptr_alloc`,
  `run_cmd`, `select_recv`, `try_recv` channel),
  `check-tools.sh` (diagnostik LSP 126/126),
  `check-driver.sh` (9 kasus), `check-native.sh`
  (bootstrap tanpa Rust, release, cache, marker runtime,
  static), dan paritas (44 contoh terukur lulus, 0
  ditolak, 5 dilewati, checker sepakat 49/49) lulus, dan
  `check-gwc.sh` mencapai titik tetap terpadu 4.158.257
  byte dengan stage1.c ikut cocok. Tetap subset, bukan
  self-hosting 100%: binary `gwc` pertama tetap butuh
  bootstrap Rust, tidak ada payload TinyCC/musl tertanam,
  `select_recv` dan method scheduler channel di Wasm
  ditolak, pasangan serve+client dalam satu program Wasm
  butuh thread kedua, dan `read_file` host throw tak
  tertangkap alih-alih sebagai exception gw.
- **1.7.7** — Wasm throw/bytes/import host, emit `type_name`,
  cache kata GC, scheduler non-blocking. Backend Wasm
  self-hosted dapat throw/catch/finally (throw async ditangkap
  future dan dilempar ulang `await`), nilai `bytes`,
  `type_name`, extern umum sebagai import host `env.<nama>`,
  dan `http_get`/`http_post` `std:http` lewat import host
  (14 kasus cocok `gw wasm` byte-per-byte, 19 kasus superset
  cocok `gw run`, 5 ditolak jelas: `http_serve`, `now_ms`,
  `read_file`, fungsi rest/async/extern sebagai nilai, builtin
  tcp). Emitter C dapat `type_name`, jadi tidak ada lagi
  penolakan emit program-valid. Scan konservatif GC native
  dapat cache kata kandidat, dan permukaan scheduler jadi
  non-blocking: `future.ready()` / `future.wait(timeout_ms)`,
  `channel.try_recv()` / `channel.recv_timeout(timeout_ms)` /
  `channel.len()`, dan `yield_now()` (lihat
  `examples/scheduler.gw`); checker self-hosted memberi tipe
  method ini dan `yield_now` seperti checker Rust, dengan
  pesan aritas, tipe argumen, dan method-tak-dikenal yang
  sama. Terukur pada pohon hasil merge: `make test` 139 tes,
  `check.sh` lulus (145 berkas parser identik byte-per-byte
  dengan `gw ast`, 234 kasus checker, korpus emit 113 kasus
  positif cocok `gw run` byte-per-byte dan 30 ditolak jelas,
  titik tetap emitter 2.445.393 byte), `check-wasm.sh`,
  `check-tools.sh` (diagnostik LSP 124/124),
  `check-driver.sh` (9 kasus), `check-native.sh` (bootstrap
  tanpa Rust, release, cache, marker runtime, static), dan
  paritas (43 contoh terukur lulus, 1 ditolak — contoh
  scheduler, method channel-nya di luar subset emit — 5
  dilewati, checker sepakat 49/49) lulus, dan `check-gwc.sh`
  mencapai titik tetap terpadu 4.111.959 byte dengan stage1.c
  ikut cocok. Tetap subset, bukan self-hosting 100%: binary
  `gwc` pertama tetap butuh bootstrap Rust, tidak ada payload
  TinyCC/musl tertanam, dan penolakan Wasm di atas tetap
  berlaku.
- **1.7.6** — batch self-hosting: kecepatan, regex dinamis,
  string NUL runtime, `Json.obj`, generik FFI, Wasm lebih
  luas. Emitter, lexer, dan parser membangun output dalam
  daftar chunk yang digabung sekali, bukan konkatenasi string
  kuadratik, lookup map menelusuri indeks slot hash (urutan
  sisip tetap untuk keys/values/print/eq), dan `gw_join`
  menyalin dengan `memcpy`; terukur di VPS lab dalam satu
  sesi, emit `gwc.gw` turun dari 155 dtk ke 41 dtk dan
  check-nya dari 111 dtk ke 18 dtk. Keluarga regex penuh
  (`regex_match`/`find`/`find_all`/`split`/`replace`/`valid`)
  kini menerima pola, teks, dan flag dinamis di atas inti
  NFA/Pike native tertanam (leftmost-first, quantifier lazy,
  capture, flag inline; lookahead dan backreference tidak
  valid, sama seperti native). Nilai `str` NUL yang dibangun
  saat runtime, `const`, dan `format()` berprefix panjang
  ujung ke ujung, `Json.obj` dan `{str: Json}` berbagi satu
  map beralias (cetak record bare tetap), dan record generik
  konkret menyeberangi FFI by value bila semua field hasil
  substitusi skalar FFI; return generik FFI, field generik
  non-skalar, dan nilai interface ditolak jelas.
  `gwc emit-wasm` dapat parameter rest dengan spread, async/
  spawn/await/channel eager, `sleep_ms`, whitelist extern
  libc, `std:queue`, dan helper/router `std:http` murni
  (14 kasus cocok `gw wasm` byte-per-byte, 15 kasus superset
  cocok `gw run`, 5 ditolak jelas: http jaringan, extern tak
  dikenal, nilai bytes, fungsi rest/async/extern sebagai
  nilai, builtin tcp). Terukur pada pohon hasil merge:
  `make test` 138 tes, `check.sh` lulus (144 berkas parser
  identik byte-per-byte dengan `gw ast`, 229 kasus checker,
  korpus emit 112 kasus positif cocok `gw run` byte-per-byte
  dan 31 ditolak jelas, titik tetap emitter 2.442.724 byte),
  `check-wasm.sh`, `check-tools.sh` (diagnostik LSP 120/120),
  dan paritas (43 contoh terukur lulus, 5 dilewati, checker
  sepakat 48/48) lulus, dan `check-gwc.sh` mencapai titik
  tetap terpadu 4.026.853 byte dengan stage1.c ikut cocok.
  Tetap subset, bukan self-hosting 100%: binary `gwc` pertama
  tetap butuh bootstrap Rust, tidak ada payload TinyCC/musl
  tertanam, penolakan Wasm di atas tetap berlaku, dan
  `type_name` satu-satunya penolakan emit program-valid yang
  tersisa.
- **1.7.5** — batch self-hosting: emitter kini lulus semua
  contoh terukur, subset Wasm dan tools melebar, dan `gwc`
  dapat jalur native cc dengan cache. Emitter C dapat
  parameter variadic dan spread, destrukturisasi record,
  `format()`, `unique`/`array_contains`/`first_opt`/
  `last_opt`/`get_or`, str-in-str, nilai JSON dan keluarga
  `json_get_*`, helper base64/url/crc32/sha1/md5 dan tanggal
  WIB, `assert`/`assert_eq`, `std:http` di-inline di atas
  builtin `tcp_*` baru, record objek FFI by value, literal
  `str` NUL berprefix panjang, dan `copy_file`/`make_dir`/
  `chmod_file`/`home_dir`. `regex_match` menerima pola, teks,
  dan flag dinamis lewat mesin runtime yang menerjemahkan
  sintaks native ke POSIX ERE (kelas gaya `\d`, grup
  non-capturing/bernama, quantifier lazy, scoping flag inline
  `(?ims)`, `\b`/`\B`, `\A`/`\z`, dot codepoint); sisa
  keluarga regex (`regex_find`/`find_all`/`split`/`replace`/
  `valid`) bekerja atas pola literal yang ditransformasi saat
  emit, dengan quantifier lazy, flag inline, dan pola dinamis
  di sana ditolak jelas. `gwc emit-wasm` kini memonomorfisasi
  record/fungsi/method generik, mendispatch method
  inheritance/interface/trait, memuat import lokal/`pkg:`/
  `std:`, menangkap variabel yang di-assign by reference,
  menginferensi return lambda, dan mencakup indexing/slicing
  string, slice/spread/comprehension array, dan konkatenasi
  (14 kasus cocok `gw wasm` byte-per-byte, 10 kasus superset
  cocok `gw run`, 5 ditolak jelas). `gwc pkg` mencakup sumber
  lokal, git, dan registry yang dibandingkan kembar melawan
  `gw`, dan diagnostik `gwc lsp` cocok server Rust pada semua
  120 kasus terukur. `gwc build` dapat `--release` (`-O3`, GC
  section, strip), `--static` lewat `$GW_MUSL_CC`/musl-gcc
  yang terdeteksi/`$CC`/`cc` (musl hanya bila musl cc memang
  ada, selain itu glibc statis; tanpa payload TinyCC/musl
  tertanam), cache build/run SHA-256 (`GW_CACHE_DIR`/
  `GW_NO_CACHE=1`), dan penanda `gw-runtime` SHA-256
  terverifikasi pada C hasil emit; `gwc` yang lebih lama
  membangun ulang `gwc` dari sumber tanpa Rust di jalurnya
  (`check-native.sh`). Terukur pada pohon hasil merge:
  `check.sh` lulus (145 berkas parser identik byte-per-byte
  dengan `gw ast`, 229 kasus checker, korpus emit 108 kasus
  positif cocok `gw run` byte-per-byte dan 30 ditolak jelas,
  titik tetap emitter 2.241.705 byte), `check-wasm.sh` dan
  `check-tools.sh` lulus, dan `check-gwc.sh` mencapai titik
  tetap terpadu 3.733.277 byte. Tetap subset, bukan
  self-hosting 100%: `str` NUL yang dibangun saat runtime di
  luar subset emitter, `regex_match` mengembalikan `false`
  untuk kelas negasi dengan anggota non-ASCII atau rentang
  kelas yang mengembang lewat 512 codepoint, subset Wasm
  menolak async, extern, parameter rest, spawn/channel, dan
  import `std:queue`, `--static` tanpa `--target aarch64` dan
  linking statis FFI bergantung arsip statis, compiler hasil
  emit lambat (sekitar 13 menit untuk satu tahap bangun-diri
  di VPS lab, jadi batas bawaan per tahap skrip pemeriksa kini
  1800 detik), dan menghasilkan binary `gwc` pertama tetap
  butuh bootstrap Rust.
- **1.7.4** — batch self-hosting: sisa modul sumber `std:`
  murni di-inline ke emitter C, builtin GC/arena dan generics
  lebih luas, subset Wasm yang luas, dan LSP penuh di `gwc`.
  Emitter kini meng-inline set, csv, hash, fuzzy, stack,
  deque, dotenv, retry, validate, semver, cache, heap, dan sql
  plus modul saudaranya (config, log, ui, image, audio, glob,
  graph, unionfind, bitset, roman, money, geo, units,
  ratelimit, diff, bloom, trie) dari `emit/std-sources.gw`,
  dengan `std:sql` me-resolve libsqlite3 lewat `dlopen`, dan
  dapat operator bitwise int, builtin matematika float,
  `input`, `read_bytes`/`write_bytes`, `sha256`/`hex`/`unhex`,
  builtin GC/arena di atas heap mark-sweep hasil emit, pola
  generik tuple/fn-type/method-type/default/optional-record,
  payload throw/catch float/bool, channel bool/float, `match`
  float, closure spawn yang meng-assign capture, dan map
  berisi record opsional. Emitter lulus 42 dari 43 contoh
  terukur (1 ditolak jelas, 5 dilewati, 0 salah; korpus emit
  97 kasus positif cocok `gw run` byte-per-byte, 31 ditolak
  jelas) dan checker sepakat 48/48 pada contoh (`check.sh`:
  136 berkas parser identik byte-per-byte dengan `gw ast`,
  229 kasus checker). `gwc emit-wasm` kini mencakup record,
  enum, map `{str: V}`, optional, result, tuple, `match`, dan
  closure (14 kasus cocok keluaran `gw wasm` byte-per-byte di
  host yang sama, 2 kasus superset cocok `gw run`, 7 kasus
  ditolak jelas), dan `gwc lsp` menjawab initialize,
  diagnostics dengan range/code/message Rust, formatting,
  hover, completion, definition, references, rename, document
  symbols, dan semantic tokens (117 dari 120 diagnostik kasus
  terukur cocok persis dengan server Rust). Masih subset,
  bukan self-hosting 100%: satu-satunya sisa penolakan contoh
  terukur adalah parameter variadic di `foundations.gw`;
  `regex_match` di emitter hanya subset literal yang kompatibel
  POSIX-ERE dengan flag literal `i`/`m`; subset Wasm menolak
  record generik dan turunan, import, mutasi capture, lambda
  tanpa anotasi return, dan pengindeksan string dengan menyebut
  namanya; 3 dari 120 diagnostik LSP berbeda karena `gwc`
  mengikuti import `std:` saat memeriksa dokumen sedangkan
  server Rust memeriksa dokumen tunggal saja; `pkg` menolak
  sumber git/registry; backend native dan runtime belum punya
  padanan `.gw`; dan binary `gwc` pertama tetap butuh bootstrap
  Rust. Terukur: `check.sh` (termasuk `check-emit.sh` dan titik
  tetap emitter 1.903.755 byte, probe tahap-3 4/4),
  `check-wasm.sh`, `check-tools.sh`, `check-gwc.sh` (titik tetap
  3.026.761 byte), dan `measure-parity.sh` lulus seperti
  dicatat di `selfhost/PARITY.md`.
- **1.7.3** — batch self-hosting: paritas checker, emitter C
  lebih luas, dan `fmt` / `pkg` lokal / `lsp` dasar /
  `emit-wasm` di dalam `gwc` terpadu. Checker `.gw` kini sepakat
  dengan `gw check` pada seluruh korpus terukur (128/128 pada
  contoh, kedua panduan, kasus emit, dan kasus import siklik di
  lane-nya; `selfhost/check.sh` kini menjalankan 229 kasus
  checker dan 120 berkas parser identik byte-per-byte dengan
  `gw ast`), dengan tabel signature builtin lengkap 241 nama.
  Emitter lulus 28 dari 44 contoh terukur (16 ditolak jelas, 4
  dilewati, 0 salah; korpus emit 84 kasus positif cocok
  `gw run` byte-per-byte, 42 ditolak jelas) dan dapat import
  `pkg:`, map berisi array, optional/result kontainer, nilai
  optional enum/array/bytes/record, effects, nama fungsi kata
  kunci C, pustaka FFI di luar libc/libm lewat penanda
  `gw-link`, dan penolakan jelas untuk byte NUL di literal
  `str`. `gwc fmt` meniru `gw fmt`, `gwc pkg` memasang paket
  folder lokal secara transitif dengan manifest/lockfile yang
  sama dan SHA-256 Gwejh murni, `gwc lsp` menjawab initialize,
  diagnostics, dan formatting lewat stdio, dan
  `gwc emit-wasm` meng-emit WAT untuk subset `wasm.gw` (11
  kasus korpus cocok keluaran `gw wasm` di host yang sama,
  kasus template cocok `gw run` sebagai superset terukur, 8
  kasus ditolak jelas). Masih subset, bukan self-hosting 100%:
  emitter menolak import `std:` yang belum didukung (hanya
  math/path/text/color/xml/queue yang di-inline), builtin
  arena GC, dan tipe tuple generik di antara sisa penolakan
  contoh; subset Wasm menolak record, enum, map, optional,
  result, closure, import, `match`, tuple, dan pengindeksan
  string; `pkg` menolak sumber git/registry; LSP belum punya
  hover, completion, definition, references, rename, document
  symbols, atau semantic tokens, dan diagnostik tipe membawa
  pesan checker di baris 0; backend native, runtime, dan
  pustaka standar belum punya padanan `.gw`; dan binary `gwc`
  pertama tetap butuh bootstrap Rust. Terukur:
  138 tes lulus (`cargo test`); `check.sh`,
  `check-gwc.sh` (titik tetap 2.399.205 byte),
  `check-tools.sh`, `check-wasm.sh`, dan `measure-parity.sh`
  lulus seperti dicatat di `selfhost/PARITY.md`.
- **1.7.2** — compiler self-hosted terpadu (`gwc`), paritas lebih
  luas, concurrency aman-GC, host portabel. `selfhost/gwc.gw`
  adalah satu program `.gw` yang memeriksa, meng-emit, mengompilasi
  dengan `cc`, dan menjalankan program `.gw` lain; sesudah
  bootstrap Rust pertama ia membangun dirinya tanpa Rust di jalur
  dan mencapai titik tetap (`sh selfhost/check-gwc.sh`: stage2.c ==
  stage3.c identik byte-per-byte, 1.813.879 byte). Ia compiler
  subset, bukan pengganti penuh `gw`: program di luar subset
  checker/emitter ditolak jelas, dan bootstrap pertama tetap dari
  compiler Rust. Emitter `.gw` dapat comprehension dan reduction,
  move/borrow, `cumsum`/`range`/`clock`, dan return terinferensi
  (korpus emit 77 kasus positif cocok `gw run` byte-per-byte, 45
  ditolak jelas; AST parser identik byte-per-byte pada 105 berkas;
  checker sepakat dengan `gw check` pada 199 kasus paritas,
  termasuk aturan E209 baru: fungsi non-void yang bisa jatuh
  tembus tanpa return ditolak, cabang `match` dihitung jalur
  return). `_` sekarang discard sejati yang bisa dipakai ulang:
  bisa di-assign dan di-bind berulang, membacanya error, tanpa
  E204. Map Wasm menerima `{str: T}` untuk semua tipe nilai yang
  didukung (`examples/wasm12.gw`). Modul standar baru
  `std:dotenv` dan `std:roman` (`examples/stdlib14.gw`). Future
  dan channel aman-GC: nilai channel antre dan hasil future adalah
  root GC, `await` idempotent dan aman dari beberapa thread, dan
  future selesai tidak menghalangi `gc_collect` sampai di-await;
  scheduler masih blocking — `await` memblokir thread saat ini,
  belum ada suspensi kooperatif, select, atau timeout. Runtime
  tidak lagi memperingatkan `-Wstringop-overflow` pada build
  `--release` (sweep lima program: 0 peringatan stringop).
  Portabilitas macOS dan Windows masuk bersama workflow rilis
  berbasis tag (`.github/workflows/release.yml`) yang membangun
  dan smoke-test arsip linux-x86_64-musl, macos-arm64, dan
  windows-x86_64-msvc; macOS/Windows belum terverifikasi di runner
  CI nyata, dan Windows hanya frontend (`run`/`build` melaporkan
  E_BUILD). Terukur: 138 tes lulus (`cargo test`);
  `selfhost/check.sh` lulus ujung-ke-ujung (titik tetap emitter
  1.467.128 byte, bootstrap tahap 3: 4/4);
  `tools/smoke.py --mode native` lulus. Benchmark (median 15 kali
  jalan proses utuh, VPS lab berbeban, `--release`): fib 13,4 ms
  (Go 34,9, Python 750,7, Node 354,3, Rust 13,4 — seri), append
  8,9 ms (Go 36,1, Python 134,9, Node 337,7, Rust 10,1), concat
  4,8 ms (Go 20,9, Python 54,5, Node 281,3, Rust 6,0), regex
  53,4 ms (Go 358,2, Python 209,2, Node 334,5; Rust tidak punya
  regex std), map 56,4 ms (Go 125,1, Python 219,0, Node 411,1,
  Rust 147,9). PHP dan Blood tidak terpasang di mesin lab dan
  dilewati, bukan diperkirakan. Di depan Go/Python/Node di semua
  beban terukur pada jalan ini; itu saja klaimnya.

- **1.7.1** — driver ikut titik tetap. Emitter `.gw` sekarang
  mendukung `run_cmd` / `run_cmd_input`, jadi keempat komponen
  self-hosting (lexer, parser, checker, driver) bisa di-emit dan
  jalan sebagai binary native (bootstrap tahap 3: 4/4; korpus emit
  73 kasus positif cocok `gw run`, 45 ditolak jelas). Runtime
  native `run_cmd` tidak lagi crash SIGPIPE atau deadlock pada
  input besar. Map Wasm bertambah nilai `{str: bool}` dan
  `{str: str}`. Modul standar baru `std:deque` dan `std:bitset`.
  Compiler dibangun dengan `#![deny(warnings)]` dan CI menjalankan
  build plus tes di setiap push.

- **1.7.0** — titik tetap self-hosting dan emitter lebih luas.
  Emitter C `.gw` mengompilasi dirinya sendiri: compiler A (dibangun
  `gw` Rust) meng-emit sumber emitter, compiler B dari C itu
  meng-emit lagi, dan dua output C-nya identik byte-per-byte
  (1.394.861 byte; `sh selfhost/bootstrap.sh` tahap 2). Program
  hasil emit membawa runtime GC mark-sweep konservatif, jadi
  program sebesar compiler tidak lagi membocorkan tiap gabungan
  string. Emitter juga mencakup map bersarang
  (`{str: {str: int}}`), map berisi record, array berisi map,
  array bersarang berisi kontainer skalar, record opsional
  (`Record?`), async/spawn yang mengembalikan bool atau void, dan
  callback FFI plus record polos by-value ke libc dan libm.
  `selfhost/driver.gw` dapat perintah `run` (emit, `cc`, jalankan)
  lewat builtin `run_cmd` tanpa shell. Modul standar baru
  `std:stack`, `std:graph`, dan `std:unionfind`
  (`examples/stdlib12.gw`). Sumber emitter dan checker dipecah
  jadi modul pendek di `selfhost/emit/` (31 berkas) dan
  `selfhost/checker/` (8 berkas), kebanyakan di bawah 500 baris,
  supaya tiap berkas murah dibaca dan diedit. Terukur: 128 tes
  lulus (`make test`); AST parser identik byte-per-byte pada
  99 berkas; checker sepakat dengan `gw check` pada 186 kasus
  paritas dan semua 44 contoh; emitter lulus 12 dari 40 contoh
  terukur, menolak 28 dengan jelas, dan 0 yang salah; korpus emit
  72 kasus positif cocok `gw run` byte-per-byte dan 43 kasus
  negatif ditolak jelas. Build `--release` tidak lagi memberi
  peringatan `.note.GNU-stack` hilang atau
  `-Wstringop-overflow`, dan stack tidak executable.
- **1.6.9** — self-hosting fase A: emitter C `.gw` kini mencakup
  array, float, dan builtin inti dengan urutan evaluasi dan galat
  overflow sama native; checker `.gw` menolak tabrakan deklarasi,
  nama reserved, dan shadowing seperti checker Rust (140 kasus
  paritas); `selfhost/driver.gw`, harness korpus emit, skrip
  bootstrap, dan inventaris paritas/fitur terukur masuk. Meng-emit
  compiler-nya sendiri masih berhenti di import dan record.
- **1.6.7** — pacing GC dan marking per blok, load factor map,
  `std:fuzzy`, `std:glob`, map `{str: float}` di Wasm. Kolektor
  tidak lagi memindai ulang heap hidup yang membesar tiap 32 MiB:
  sesudah koleksi, koleksi berikutnya menunggu alokasi sebesar
  heap hidup (`gc_set_threshold` tetap mematok ambang tetap).
  Marking mengelompokkan indeks registry per blok arena dengan
  counting sort, memindai kunci/nilai map per stride, dan memakai
  ulang buffer scratch; satu koleksi atas 1.000.000 kunci map
  turun dari sekitar 950 ms ke sekitar 130 ms, dan beban
  insert-plus-lookup 1.000.000 kunci dari sekitar 2.090 ms ke
  sekitar 880 ms (median, VPS lab di bawah beban). Tabel map
  tumbuh pada beban 75%, bukan 50%. Keluar proses tidak lagi
  membebaskan tiap blok arena dan buffer map; OS yang mengambil
  alih. `return xs[0]` dalam konteks `str?` bisa dikompilasi
  lagi. `std:fuzzy` (jarak Levenshtein, kemiripan, terdekat,
  daftar cocok) dan `std:glob` (`*`, `?`, kelas karakter, escape)
  masuk stdlib dan tabel checker (`examples/stdlib11.gw`); map
  Wasm menerima nilai float (`examples/wasm10.gw`, identik
  byte-per-byte native vs Wasm); `selfhost/check.sh` mencakup 57
  berkas parser dan 83 kasus checker. Median 15 proses penuh di
  VPS lab di bawah beban (`--release`): fib 11,4 ms (Rust 14,1,
  Blood 24,0), append 8,9 ms (Rust 8,3, Blood 7,7), concat
  3,5 ms (Rust 3,6, Blood 2,2), regex 44,3 ms (PHP PCRE 72,1),
  map 76,3 ms (Rust 118,7, PHP 68,5, Blood 48,9). Di depan
  Go/Python/Node di semua beban; Blood masih menang append,
  concat, dan map.

- **1.6.6** — substr codepoint, print float/map di Wasm, cache basi
  diperbaiki. `substr` dan `index_of` kini memakai indeks code
  point, sama dengan `len(str)` dan slicing. Wasm `print`/`str`
  memformat float persis native (`2.0`, `0.3` untuk `0.1 + 0.2`,
  `inf`, `nan`) dan mencetak map `{str: int}` urutan sisip,
  termasuk di dalam array, optional, result, dan record
  (`examples/wasm9.gw`, 64 baris identik byte-per-byte native vs
  Wasm). Kunci cache build kini memasukkan isi modul `std:` yang
  diimpor, jadi perubahan stdlib di versi compiler yang sama
  tidak lagi menyajikan biner basi. Emitter self-hosting belajar
  `str?`, dan `std:hash` plus `std:color` masuk stdlib dan tabel
  checker (`examples/stdlib10.gw`); `selfhost/check.sh` mencakup
  55 berkas parser dan 79 kasus checker. Median 7 proses penuh
  di VPS lab saat berbeban (`--release`): fib 14,5 ms (Rust
  23,5, Blood 20,7), append 14,9 ms (Rust 12,4, Blood 9,1),
  concat 4,2 ms (Rust 4,1, Blood 4,2), regex 50,6 ms (PHP
  PCRE 54,6), map 52,9 ms (Rust 94,9, Blood 41,6). Di depan
  Go/Python/Node di semua beban; Blood masih menang append dan
  map, Rust append.

- **1.6.5** — runtime terukur, Wasm bersarang, tiga modul
  stdlib. Jalur cepat regex sekuens deterministik (tetap tanpa
  backtracking, budget langkah tetap dibebankan per byte)
  memangkas beban find-all ke 56,9 ms lawan PHP PCRE 71,4 ms
  dalam run median-15 yang sama. Kedalaman panggilan pindah ke
  budget register, append/concat memperbarui di tempat,
  `s + str(n)` menyatu jadi satu alokasi, dan registry GC
  menyusut separuh ke 16 byte per entri: fib 21,2 ms, append
  16,8 ms, concat 5,4 ms, map 65,7 ms (`--release`, tabel
  penuh di bawah). Array Wasm kini bersarang dan menampung
  optional/result (`[[int]]`, `[int?]`, `[int!]`, record
  berisi itu; `examples/wasm9.gw`, identik byte-per-byte native
  vs Wasm). `std:heap` (antrean prioritas stabil), `std:bloom`
  (Bloom filter), dan `std:trie` (prefix tree) baru masuk tabel
  checker; `selfhost/check.sh` mencakup 53 berkas parser dan 75
  kasus checker. Lihat `examples/stdlib9.gw`.

- **1.6.4** — runtime lebih cepat, Wasm dan checker lebih luas.
  Jalur panas string, map, dan regex pindah ke inline header:
  hash map word-at-a-time dengan tabel tag terpadat, concat
  buffer kecil, dan Pike VM (tetap tanpa backtracking) yang
  tabel closure dan first-byte-nya dibangun sekali saat compile.
  Median 15 kali di VPS lab saat berbeban: concat 5,0 ms, map
  96,1 ms, regex 158,6 ms (`--release`), di depan
  Go/Python/Node di semua beban; baris Rust/Blood/PHP tercatat
  dari 1.5.9 masih menang regex dan beberapa baris lain — lihat
  tabel benchmark. Dua bug lama beres: scan GC atas map hidup
  melewati threshold arena 32 MiB, dan class regex negasi
  (`[^0-9]+`) yang selalu kosong. Wasm dapat `[Record]`,
  `[Enum]`, dan `append` pada array yang didukung
  (`examples/wasm7.gw`, identik byte-per-byte native vs Wasm).
  Checker self-hosting belajar closure/capture, catch bertipe
  dan finally, builtin FFI dan GC/arena, nama generik, serta cek
  subtype inheritance/interface/trait; `selfhost/check.sh` kini
  mencakup 51 berkas parser dan 70 kasus checker.
  `examples/stdlib8.gw` melatih queue, set, math, text, money.

- **1.6.3** — tiga modul stdlib. `std:cache` adalah cache
  string least-recently-used dengan TTL opsional;
  `std:ratelimit` adalah token bucket per kunci; keduanya
  menerima waktu sebagai parameter milidetik supaya tes
  mengendalikan jamnya. `std:diff` memberi diff baris LCS
  dengan awalan `  `/`- `/`+ `. Tabel checker self-hosting
  naik ke 185 entri dan `examples/stdlib7.gw` masuk
  subsetnya.

- **1.6.2** — array `[float]` dan `[bool]` di Wasm: literal,
  index, `len`, for-in dengan atau tanpa index, parameter,
  return, field record, bungkus optional/result, dan `sum`
  atas `[float]`. `examples/wasm6.gw` tercetak identik
  byte-per-byte di native dan Wasm. Pengerjaan itu membuka
  panic native pada literal array optional/result
  (`let xs: [int]? = [1, 2]`); emitter kini membuka tipe
  pembungkus saat butuh tipe elemen.

- **1.6.1** — checker self-hosting belajar async dan capture.
  Hasil `async fn` bertipe `Future<T>`, `await` membukanya,
  `spawn` mewajibkan closure `fn() -> T` dan mengembalikan
  `Future<T>`, `channel[T]()` bertipe `Channel<T>` dengan
  `send`/`recv`/`close` yang dicek, dan pernyataan
  try/catch/throw ikut dicek. Variabel `let` tingkat atas
  diikat lebih dulu beserta tipenya, jadi badan lambda
  terangkat yang menangkapnya (penghitung, router, channel)
  lulus cek, bukan gagal di nama tangkapan.
  `examples/async.gw` dan `examples/stdlib2.gw` sampai
  `stdlib6.gw` masuk subset checker di `selfhost/check.sh`.
  `--release` kini mengompilasi dengan `-O3`.

- **1.6.0** — batch paralel. Target Wasm dapat array `[str]`
  (literal, index, `len`, for-in, parameter dan return;
  `examples/wasm5.gw` tercetak identik byte-per-byte di native
  dan Wasm). Dua modul stdlib: `std:semver` (parse, validasi,
  format, compare) dan `std:units` (format/parse byte dan
  durasi), dicek di checker self-hosting seperti modul `std:`
  lain. Checker itu juga menolak assignment ke `const`, sama
  seperti compiler. Lihat `examples/stdlib6.gw`.

- **1.5.9** — optimasi terukur. Fungsi pengguna membawa hint
  inline untuk compiler release, tambah/kurang integer memakai
  flag overflow, kali/bagi/modulo meng-inline cek R001/R002
  tanpa memanggil runtime, dan map menyimpan hash kunci supaya
  reindex saat tumbuh tidak menghash ulang. Harness benchmark
  kini juga mengukur PHP dan Blood. Median 15 kali jalan proses
  penuh di mesin lab (Go, Python 3.12, Node, Rust 1.97,
  PHP 8.3, Blood 0.0.26; checksum terverifikasi sama; makin
  kecil makin baik, ms):

| workload | gw | gw --release | Go | Python | Node | Rust | PHP | Blood |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| fib(32) | 122 | 21 | 28 | 944 | 351 | 17 | 311 | 31 |
| append 500k | 34 | 17 | 77 | 158 | 497 | 16 | 74 | 12 |
| concat 1 MB | 31 | 5 | 13 | 62 | 331 | 4 | 30 | 4 |
| regex find-all | 93 | 57 | 372 | 268 | 476 | — | 71 | — |
| map 100k | 167 | 66 | 142 | 263 | 511 | 154 | 83 | 65 |

  Bacaan jujurnya: `--release` mengalahkan Go, Python, dan Node
  di semua beban ini dan PHP di tiga dari lima; Rust dan Blood
  masih menang di kebanyakan baris, dan PCRE PHP menang regex.
  Ulangi dengan `python3 benchmark/perf.py --runs 15`.

- **1.5.8** — tiga modul stdlib. `std:validate` memeriksa
  bentuk email, URL, IPv4, slug, warna hex, dan username, serta
  menormalkan nomor HP Indonesia ke `+62...`; `std:money`
  memformat dan memparse rupiah (`Rp1.234.567`), memformat
  jumlah satuan kecil, membagi total secara adil sampai jumlah
  bagiannya kembali utuh, dan membulatkan persen; `std:geo`
  memberi jarak lingkaran besar, bearing, dan titik tengah di
  Bumi bola. Tabel checker self-hosting naik ke 147 entri, jadi
  argumen baru ikut dicek di sana. Lihat `examples/stdlib5.gw`.

- **1.5.7** — argumen std di checker self-hosting.
  `selfhost/checker.gw` kini membawa tabel signature penuh semua
  modul `std:` (127 entri: fungsi, field record, dan method),
  jadi argumen std yang salah tipe, salah jumlah, atau salah di
  method record ditolak dengan pesan inti yang sama seperti
  `gw check`. `retry` generik tetap dicek parameter konkretnya,
  work dan hasilnya unknown. `selfhost/check.sh` mencakup 27
  kasus checker.

- **1.5.6** — result di WebAssembly. `gw wasm` kini mencakup
  nilai `T!` dan `(T, E)!`: `ok(x)` / `err(x)` di posisi return,
  argumen, assignment, field record, dan ternary, binding
  `if ok`, penerusan error `try`, `is_none`, `unwrap_or`,
  kesetaraan struktural, dan cetak `ok(x)` / `err(x)`.
  `examples/wasm4.gw` mencetak identik byte-per-byte native dan
  Wasm (dirakit wat2wasm, dijalankan di Node).

- **1.5.5** — perbaikan konversi enum. `int(enum)` kini
  mengembalikan indeks varian, dan optional enum mencetak namanya:
  `some(Status.Failed)`, bukan `some(2)`. Native dan Wasm sama;
  keluaran `examples/wasm3.gw` identik byte-per-byte di keduanya.

- **1.5.4** — enum dan optional di Wasm, import checker, retry,
  dan halaman status yang jujur. `gw wasm` kini mencakup enum
  (`match`, cetak `Status.Done`), optional `T?` dengan `??`, `?.`,
  dan `if let`; `examples/wasm3.gw` mencetak identik native dan
  Wasm. Checker self-hosting mengikuti import `pkg:` lewat
  `.gw-packages` dan menerima modul `std:` yang dikenal. Modul
  baru `std:retry` dengan `backoff_delay` eksponensial terbatas.
  Program yang terbukti satu thread meng-inline penghitung
  kedalaman panggilan. Bagian status website tidak lagi menulis
  batasan yang sudah dibuang di 1.3.3-1.4.0.

- **1.5.3** — optimasi runtime terukur, tanpa perubahan bahasa.
  `+` / `-` / unary `-` yang terperiksa kini mengembang inline di C
  hasil generate, bukan memanggil runtime per operator (overflow
  tetap trap `R001` dengan lokasi yang sama). Thread utama menyimpan
  kedalaman panggilan dan state exception di global biasa, bukan
  membayar `pthread_getspecific` di setiap panggilan fungsi; thread
  pekerja tetap memakai jalur pthread-key. `str(int)` mengonversi
  digit langsung tanpa `snprintf`. `regex_find_all` mengalokasikan
  satu blok arena untuk semua larik match di dalamnya, bukan satu
  per match, dan pola terakhir yang dikompilasi di-cache (dengan
  refcount, pola tidak valid tidak pernah di-cache), jadi panggilan
  `regex_*` berulang dengan pola yang sama tidak mengompilasi ulang
  NFA-nya. Program satu thread juga melewati mutex arena. Baru:
  `benchmark/perf.py` mengukur lima beban kerja melawan Go, Python,
  Node, dan Rust dengan checksum yang sama; di mesin lab (median 9
  kali jalan proses) build `--release` mengalahkan Go di append,
  concat, dan regex, kurang lebih seri dengan Go di insert/lookup
  map, dan masih kalah fib rekursif dari Go dan Rust sekitar 4x dan
  6x. Tabel lengkap dan metodenya:
  [benchmark/README.md](benchmark/README.md).

- **1.5.2** — routing stdlib, SQL aman, UI terminal, dan tiga
  modul baru. `std:http` mendapat `http_router_new()` dengan
  `add(method, pattern, handler)` / `dispatch(...)` /
  `serve(port, max_requests)`: pola menangkap segmen `:nama` dan
  `*` di akhir, handler menerima `(params, query, body, headers)`
  dan mengembalikan `HttpReply` (`http_reply` / `http_json_reply`),
  path tak dikenal menjawab 404, method salah 405.
  `http_query_parse`, `http_path_only`, `http_header` (tidak peka
  huruf besar/kecil), dan `http_route_match` mengurai bagian
  request dengan batas keras: target 8 KiB, header 64 KiB (431),
  body 1 MiB (413), timeout soket 5 detik. `std:sql` mendapat
  parameter terikat — `exec_params` / `query_params` dengan
  placeholder `?`, jadi nilai tidak pernah menjadi teks SQL —
  plus `begin` / `commit` / `rollback`, `tx(handler)` (rollback
  bila handler mengembalikan false), dan `last_insert_id()`.
  `std:ui` mendapat `ui_table`, `ui_select_render`, `ui_choose`,
  `ui_confirm`, dan `ui_spinner`, dan `ui_progress` kini
  menjepit masukan di luar rentang; ini UI terminal saja, belum
  ada toolkit GUI. Modul baru: `std:uuid` (v4 dari keacakan
  kriptografis), `std:base32` (RFC 4648, decode ketat), dan
  `std:jsonpath` (subset `$.a[0].b`, tanpa wildcard/filter).
  Regex dan hash sudah builtin inti, jadi tidak diduplikasi.
  Contoh: `examples/stdlib3.gw`, `examples/sqlite.gw`.

- **1.5.1** — import pada checker self-hosting:
  `selfhost/checker.gw` sekarang mengikuti import relatif `.gw`
  secara transitif, bukan menolaknya. Path relatif terhadap berkas
  pengimpor, deklarasi fungsi/const/record/enum/extern dari semua
  berkas digabung sebelum dicek, berkas yang tercapai dua kali
  dimuat sekali, dan berkas hilang dilaporkan
  `cannot import '...'` seperti compiler. Siklus import ditolak
  dengan siklusnya disebut (`import cycle detected: a.gw -> b.gw
  -> a.gw`); compiler Rust memuat tiap berkas sekali dan menerima
  siklus, jadi checker subset lebih ketat di titik itu. Import
  `std:` dan `pkg:` ditolak sebagai unsupported, dan berkas impor
  berisi statement top-level atau `main` ditolak dengan pesan
  compiler sendiri. `sh selfhost/check.sh` mencakup program
  multi-berkas yang setuju dengan `gw check`, siklus, import
  hilang, galat tipe di berkas impor yang ditolak dua-duanya, dan
  penolakan `std:`/`pkg:`.

- **1.5.0** — WebAssembly float, record, dan map: `gw wasm`
  sekarang mengerjakan aritmetika f64 sungguhan, perbandingan,
  minus unary, `%`, dan `print` lewat import host
  `env.print_f64`, plus konversi `float(int)` / `int(float)` dan
  `abs` / `min` / `max` / `sqrt` / `floor` / `ceil` / `trunc`.
  Record bekerja sebagai pointer ke linear memory (satu slot
  8 byte per field): literal dengan default, baca/tulis field,
  parameter dan return record, dan method. Map `{str: int}`
  mendukung literal, index, `len`, assignment entri dan
  pertumbuhan (terlihat lewat alias), `map_has` / `map_get` /
  `map_del` / `map_clear` / `map_values` / `map_merge`,
  `kunci in m`, dan `for k in m` atas snapshot kunci.
  Terverifikasi dengan merakit `examples/wasm.gw` dan
  `examples/wasm2.gw` memakai wat2wasm lalu menjalankan kedua
  modul di host Node; bool tetap tercetak 1/0 di sana. Equality
  struktural record/map, tipe nilai map lain, dan format
  `str(float)` tetap di luar subset dan error menyebut namanya.

- **1.4.9** — checker ownership: assignment biasa menghidupkan lagi
  variabel yang moved (assignment majemuk tetap error karena
  membaca nilai lama), cabang `if` / `if let` / `match` / `try` /
  ternary digabung menurut jalur fall-through, dan move variabel
  luar di dalam loop ditolak kecuali badan loop mengisinya ulang
  sebelum iterasi berikutnya, `continue`, atau `break`. Baru:
  `borrow xs`, bacaan non-memindah yang konflik dengan move atau
  assignment `xs` dalam statement yang sama (`E232`). Lihat
  `examples/ownership.gw`.

- **1.4.3** — perluasan stdlib: `std:csv`, `std:config`, `std:log`,
  `std:xml`, `std:ws` (klien WebSocket), `std:sql` (SQLite),
  `std:ui` (terminal), `std:ai` (chat kompatibel OpenAI),
  `std:image` (PPM), `std:audio` (sintesis WAV), plus `chr`/`ord`.
  GUI hanya terminal, gambar hanya PPM, audio menulis berkas WAV;
  batas itu ditulis di STDLIB.md beserta benchmark fib. Lihat
  `examples/stdlib.gw`.

- **1.4.3** — target WebAssembly: `gw wasm FILE` mengeluarkan WAT
  untuk subset numerik (fungsi int/float/bool, lokal, if/while/
  for-range, rekursi, print numerik lewat import host). Di luar
  subset, error menyebut konstruksinya. Contohnya jadi modul 176
  byte. Lihat `examples/wasm.gw`.

- **1.4.3** — efek dan ownership, agent-first: `fn load() needs
  fs, clock` mendeklarasikan kapabilitas (`fs net clock env
  process random io`, atau `pure`); checker menolak efek tak
  terdeklarasi secara transitif, dan `provide fs { ... }`
  memenuhinya di titik panggilan. `move xs` memindahkan ownership;
  pemakaian sesudahnya error kompilasi. `gw signatures FILE`
  mencetak signature JSON yang bisa dibaca mesin termasuk efek,
  dan `SKILL.md` adalah kontrak agent. Lihat
  `examples/effects.gw`.

- **1.4.0** — FFI penuh: pointer `ptr` / `ptr[T]` dengan
  `ptr_alloc`/`ptr_read_int`/`ptr_write_byte` dan kawan-kawan,
  struct record dikirim dan dikembalikan by value, extern variadic
  (`extern fn printf(fmt: str, ...args: ptr) -> int`), dan callback
  `fn` (contohnya mengurutkan dengan `qsort` libc). Lihat
  `examples/ffi.gw`.

- **1.3.9** — `std:https` native: `https_get` dan `https_post`
  jalan lewat klien OpenSSL yang ditautkan ke program, verifikasi
  sertifikat dan hostname selalu menyala tanpa opsi insecure.
  Respons chunked didekode; non-2xx jadi `err`. Subproses `curl`
  sudah dibuang. Lihat `examples/https.gw`.

- **1.3.8** — GC hybrid: `gc_collect()` menelusur objek yang masih
  terjangkau secara konservatif (stack, register, map) dan
  membebaskan blok arena yang isinya sampah semua; koleksi juga
  jalan otomatis melewati 32 MiB alokasi (`gc_set_threshold`
  mengatur, 0 mematikan). `gc_stats()` melaporkan
  objek/hidup/sampah/blok. Di contoh, sampah rantai 10,5 MB turun
  ke 0,68 MB sesudah satu koleksi sementara rantai yang disimpan
  tetap utuh. Lihat `examples/gc.gw`.

- **1.3.7** — async/await dan thread: `async fn` jalan di thread
  pekerja dan memanggilnya memberi `Future[T]`; `await` menunggu
  nilainya dan melempar ulang exception dari thread. `spawn(closure)`
  menjalankan `fn() -> T` apa pun, dan `channel[T]()` mengirim nilai
  antar thread dengan `send` / `recv` / `close`. Lihat
  `examples/async.gw`.

- **1.3.6** — exception: `throw nilai`, `try { } catch (e) { }`
  mengikat pesan sebagai `str`, `catch (e: int)` hanya menangkap
  tipe itu dan meneruskan sisanya, `finally` jalan di semua jalur
  (normal, catch, break, return). Exception tak tertangkap mencetak
  nilainya dan keluar nonzero. Lihat `examples/exceptions.gw`.

- **1.3.5** — inheritance, interface, trait:
  `record Dog extends Animal` mewarisi field dan method dan boleh
  meng-override; dispatch dinamis lewat vtable, jadi nilai `Animal`
  atau `Speaker` memanggil override konkretnya.
  `interface Speaker { fn speak() -> str }` adalah kontrak
  struktural, `trait` menambah method default, dan `implements`
  memvalidasi kontrak di deklarasi. Lihat
  `examples/inheritance.gw`.

- **1.3.4** — generics: `fn identity[T](x: T) -> T` dan
  `record Box[T] { value: T }`, dimonomorfisasi per instansiasi
  konkret. Argumen tipe disimpulkan dari argumen atau ditulis
  eksplisit (`identity[int](7)`, `Box[int]{value: 5}`). Fungsi
  generik wajib punya tipe return eksplisit dan dipanggil langsung,
  tidak bisa dilewatkan sebagai value. Lihat `examples/generics.gw`.

- **1.3.3** — closure capture: lambda menangkap variabel sekitarnya
  by-reference, jadi counter menyimpan state antar panggilan dan tiap
  iterasi loop menangkap selnya sendiri. Lambda tidak bisa menangkap
  dirinya lewat variabel tempat ia disimpan; rekursi pakai fungsi
  bernama.

- **1.3.2** — parser dan checker subset self-hosting, `gw ast`, garis
  bawah pemisah digit pada literal angka (`12_500`, `0xFF_FF`).
- **1.3.1** — lexer self-hosting ditulis dalam Gwejh Code; jalur cepat
  inline untuk `append` dan concat string.
- **1.3.0** — registry paket publik, build aarch64 satu perintah,
  extension VS Code dengan klien LSP terbundel.

## Berkontribusi

Jalankan `make test` dan `sh selfhost/check.sh` sebelum mengirim
perubahan; dua-duanya harus lulus. Jaga bahasanya tetap kecil: fitur
layak masuk kalau membuat program nyata lebih pendek atau lebih jelas,
bukan karena meniru bahasa lain.

## Lisensi

Apache License 2.0. Lihat [LICENSE](LICENSE). Program yang kamu tulis
dengan Gwejh Code boleh disebarkan dengan lisensi apa pun pilihanmu.
