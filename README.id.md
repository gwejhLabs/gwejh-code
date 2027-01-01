<p><img src="docs/logo.svg" alt="Gwejh Code" width="420"></p>

# Gwejh Code

**Bahasa bertipe statis yang ringkas dan menghasilkan satu executable statis — mudah dipelajari manusia, mudah ditulis dan diperbaiki AI.**

[![Versi](https://img.shields.io/badge/version-2.0.2-blue)](https://github.com/gwejhLabs/gwejh-code)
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
| Linux arm64 | musl statis | ya | ya, lewat `cc` sistem | executable dinamis biasa |
| macOS arm64 | dinamis | ya | ya, lewat `cc` sistem (Xcode Command Line Tools, `xcode-select --install`) | executable dinamis biasa |
| Windows x86-64 | dinamis | ya | belum — galat `E_BUILD` yang jelas | — |

Program HTTPS dan `std:sql` tidak menautkan OpenSSL maupun SQLite:
`libssl`/`libsqlite3` di-dlopen pada panggilan pertama, jadi
program tetap ter-build dan jalan tanpa keduanya dan hanya
panggilan itu yang mengembalikan `err` jelas yang menyebut
library yang hilang. Pasang OpenSSL (`brew install openssl@3`
di macOS) / SQLite, atau arahkan `GW_LIBSSL` / `GW_LIBSQLITE3`
ke salinan yang dibundel. Build Linux
arm64, macOS, dan Windows masih baru: CI membangun dan
men-smoke-test-nya di tiap perubahan dan mengunggah tiap binary
sebagai artefak CI hanya sesudah smoke-nya lolos, tetapi Linux
x86-64 tetap platform acuannya, dan leg arm64/macOS masih
runner-pending sampai run hijau pertamanya -- arsip rilis untuk
mereka hanya diterbitkan bila job runner-nya lolos, jadi
keberadaannya adalah buktinya.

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
itu terbukti di Linux x86-64; job seed Linux arm64 dan macOS di
CI menjalankan bukti yang sama dan mengunggah `gwc` polosnya
sebagai artefak CI hanya sesudah buktinya lolos, tetapi belum
terverifikasi di runner (lihat `selfhost/seed/README.md`).
`gwc` bukan pengganti langsung `gw`
(checker/emitter subset; nama perintah `emit`/`emit-wasm`), dan
halaman rilis menerbitkannya sebagai arsip
`linux-x86_64-gwc-seed`, `linux-arm64-gwc-seed`, dan
`macos-arm64-gwc-seed` di samping arsip `gw` -- masing-masing
tergantung job runner-nya lolos, dan yang arm64/macOS membawa
`gwc` polos yang `build`/`run`-nya memakai `cc` sistem. Satu
berkas `gwc` Linux x86-64 itu membawa payload TinyCC/musl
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
make test       # 162 tes
make build      # target/release/gw
```

Untuk binary `./gw` yang statis dan portabel, tambahkan target musl dulu:

```sh
rustup target add x86_64-unknown-linux-musl
make portable   # membangun lalu memasang ./gw
./gw --version  # Gwejh Code 2.0.2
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

Versi 2.0.2 adalah rilis awal untuk program CLI kecil, dengan Linux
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

- **2.0.2** — pin runner CI dan tabel std checker satu
  sumber: CI dan rilis mem-pin `ubuntu-24.04` dan
  `macos-15` (image `macos-14` yang pensiun tidak pernah
  mendapat runner, dan `ubuntu-latest` pindah ke Ubuntu
  26.04), actions naik ke major terkini di Node 24, dan
  langkah paritas serta seed mengunggah log-nya bila
  gagal. Dua bug marker penolakan payload dari kerja
  HTTPS/SQL dlopen diperbaiki: marker sqlite cocok lagi
  dengan shim names-array, dan marker call-site https
  tidak lagi muncul di C hasil emit gwc sendiri. Checker
  menghapus tabel signature dan origin std yang dirawat
  manual; signature, field record, extern, parameter
  generik, dan origin deklarasi didaftarkan dengan
  mem-parse sumber inline tiap modul, satu-satunya salinan
  yang dibagi dengan emitter, dijaga byte-per-byte
  terhadap konstanta Rust oleh `check-std-table.sh`.
  Paritas checker 488 kasus, parser 171 berkas, korpus
  emit 160 positif dan 42 negatif. Seed diperbarui sekali
  di rilis ini.

- **2.0.1** — leg CI/rilis platform, HTTPS/SQL dlopen,
  builtin filesystem emitter, dan skill adopsi agent: CI
  mendapat build gw Linux arm64 dan artefak seed
  arm64/macOS, runner-pending sampai run hijau
  pertamanya, dengan arsip rilis hanya diterbitkan bila
  job runner-nya lolos. Program HTTPS dan `std:sql`
  tidak menautkan OpenSSL maupun SQLite;
  `libssl`/`libsqlite3` di-dlopen pada panggilan pertama
  (`GW_LIBSSL` / `GW_LIBSQLITE3` menimpa jalurnya), jadi
  program tetap ter-build dan jalan tanpa keduanya dan
  hanya panggilan itu yang mengembalikan `err` jelas
  yang menyebut library yang hilang, di semua rute
  termasuk stub Wasm. Emitter C self-hosted menurunkan
  `list_dir`, `file_size`, `temp_dir`, `file_mode`,
  `path_stem`, dan `path_is_within` dengan semantik
  native termasuk pemisahan NUL tertanam, dan
  `path_extname` kini menyamai native. SKILL.md mendapat
  bagian adopsi agent dengan tiga contoh yang bisa
  dijalankan untuk skrip batch .gw internal. Korpus emit
  160 positif dan 42 negatif. Seed diperbarui sekali di
  rilis ini.

- **2.0.0** — suite paritas CI, effects/ownership Wasm,
  dan paritas lambda/builtin emitter: suite paritas
  self-hosting (check, check-wasm, check-tools,
  check-gwc, measure-parity) kini berjalan di CI pada
  Linux x86-64 dari satu build gw ter-cache, masing-
  masing dibatasi timeout job-nya sendiri, dengan
  measure-parity digerbang nol reject dan nol skip;
  paritas arm64/macOS/Windows tidak diklaim, dan run CI
  hijau pertama adalah bukti runner-nya. Backend Wasm
  self-hosted menurunkan klausa `needs`, blok `provide`,
  dan `move`/`borrow` persis seperti backend Rust, jadi
  dua kasus reject Wasm terakhir masuk korpus dan
  direktori reject kosong; literal float menyeberang
  dengan ejaan sumber persisnya. Emitter C self-hosted
  menyelesaikan nama bebas lambda terhadap lingkungan
  leksikalnya -- const dan semua builtin checker adalah
  global, shadow milik user tetap tertangkap --,
  memperlakukan `fn() -> int?` sebagai fungsi ber-return
  optional di mana-mana, mendapat builtin skalar dan
  acak yang dulu ditolaknya, dan menyamai `parse_date`
  native. Korpus persis pada 316 kasus tolak, 52 ok, dan
  8 strict; korpus emit 158 positif dan 42 negatif, Wasm
  18 positif dan 61 superset dengan 0 negatif. Seed
  diperbarui sekali di rilis ini.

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


## Berkontribusi

Jalankan `make test` dan `sh selfhost/check.sh` sebelum mengirim
perubahan; dua-duanya harus lulus. Jaga bahasanya tetap kecil: fitur
layak masuk kalau membuat program nyata lebih pendek atau lebih jelas,
bukan karena meniru bahasa lain.

## Lisensi

Apache License 2.0. Lihat [LICENSE](LICENSE). Program yang kamu tulis
dengan Gwejh Code boleh disebarkan dengan lisensi apa pun pilihanmu.
