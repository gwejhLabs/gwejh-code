<p><img src="docs/logo.svg" alt="Gwejh Code" width="420"></p>

# Gwejh Code

**Bahasa bertipe statis yang ringkas dan menghasilkan satu executable statis — mudah dipelajari manusia, mudah ditulis dan diperbaiki AI.**

[![Versi](https://img.shields.io/badge/version-2.1.1-blue)](https://github.com/gwejhLabs/gwejh-code)
[![Lisensi](https://img.shields.io/badge/license-Apache--2.0-green)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-lightgrey)](#instalasi)

[English](README.md) · Bahasa Indonesia

Gwejh Code adalah bahasa kecil untuk program command-line. Berkas
sumbernya berakhiran `.gw` dan compiler-nya bernama `gw`. Di Linux
x86-64 hasil build-nya satu executable statis yang bisa disalin ke
mesin Linux x86-64 lain lalu langsung dijalankan; macOS arm64
dan Windows x86-64 membangun dan menjalankan program lewat compiler
C sistem (lihat tabel platform di bagian Instalasi). Sintaksnya sengaja sempit: satu cara jelas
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
| Windows x86-64 | dinamis | ya | ya, lewat `gcc` MinGW-w64 atau `clang` (`CC` menimpa; MSVC `cl` tidak didukung) | `.exe` biasa |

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
./gw --version  # Gwejh Code 2.1.1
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
`gwc run` dengan flag yang sama, atau `--allow=none`) hanya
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
  biasa yang dibuktikan `gw check --lib`, dan `gwc bindgen`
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

## Status dan batasan

Versi 2.1.1 adalah rilis awal untuk program CLI kecil, dengan Linux
x86-64 sebagai platform acuan dan dukungan macOS/Windows seperti
dijelaskan di bagian Instalasi.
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

- **2.1.1** — DWARF tahap 2 dan bindgen tahap 2:
  `gwc -g` kini mencap modul std dengan nama
  import-nya di #line/DWARF, mereset kode hasil
  generate sesudah fungsi ke penanda gw-generated
  alih-alih baris .gw yang membengkak, dan menjaga
  nama lokal serta parameter sumber di C debug
  (nama generate dipertahankan bila nama sumber
  akan membayangi C, libc, atau identifier hasil
  generate), terbukti dengan gdb dan addr2line
  melintasi import dan masuk std:math; emit biasa
  tetap identik byte-per-byte, dan jalur payload
  TinyCC mengeluarkan stabs, bukan DWARF.
  `gw bindgen` dan `gwc bindgen` mendapat
  preprocessor terbatas (include, kondisional,
  makro objek/fungsi/variadic dengan stringify/paste,
  -I/-D/-U/--include-system/--no-includes) dan
  layout struct/union LP64 dengan bitfield,
  packed/aligned, pragma pack, dan member
  anonim/bersarang, mengeluarkan konstanta layout
  dan aksesori ptr untuk record berukuran; cermin
  Rust dan self-hosted menghasilkan keluaran
  identik byte-per-byte, dicek sapuan header host.
  Seed disegarkan sekali di rilis ini.

- **2.1.0** — margin performa dan Windows tahap 3:
  lantai auto-collection GC turun dari 32 MiB ke
  4 MiB sampah, kunci dan nilai map dipadatkan
  (RSS map 18,1 ke 8,9 MiB dalam dua langkah, di
  bawah pembanding Rust 9,9 MiB, waktu map sekitar
  25% lebih baik), string tumbuh x8 dan array x16,
  dan append 500k serta concat interleaved kini
  mengalahkan pembanding Rust pada median terukur
  lane, tanpa regresi fib/startup/regex yang
  dilaporkan. Windows x86-64 mendapat context
  switch coroutine Win64 (register callee-saved,
  xmm6-xmm15, batas stack TEB), jalur backend cc
  lewat MinGW-w64 gcc atau clang (MSVC cl tidak
  didukung) yang menghasilkan .exe biasa, dan
  pemuatan shim sqlite3.dll; ini terbukti melawan
  header Win32 stub dan harness native saja --
  belum ada bukti MinGW, Wine, atau .exe nyata,
  Windows aarch64 tetap thread-per-future, dan
  emitter/seed self-hosted tetap celah Windows
  terbesar. Seed disegarkan sekali di rilis ini.

- **2.0.9** — runtime Win32 tahap 2, exhaustiveness
  match, dan pengukuran ulang benchmark penuh:
  seluruh runtime/gw.c kini di atas
  runtime/gw_platform.h tanpa ejaan POSIX di luar
  komentar (mutex/cond/once/TLS, reaktor
  epoll/poll, termios, dirent, stack tugas
  guard-page, pemindaian stack GC, RtlGenRandom,
  pohon proses job-object, https di Windows,
  setjmp Windows x64); tools/check-platform.sh
  membuktikannya secara native dan melawan header
  Win32 stub, tapi belum ada MinGW atau bukti .exe
  nyata, context switch coroutine tetap khusus
  POSIX jadi Windows tetap thread-per-future, dan
  program belum bisa dibangun di Windows. `match`
  kini wajib exhaustive di kedua checker (E211):
  subjek enum, bool, optional, dan result menutup
  semua varian atau berakhir else berbadan, subjek
  lain selalu butuh else, dan match exhaustive yang
  semua arm-nya return kini return di semua jalur.
  Benchmark diukur ulang penuh termasuk waktu
  compile (benchmark/README.id.md): gw --release
  tercepat pada fib/append/regex/map/startup, Rust
  lebih cepat pada concatenation, gwc --release
  tidak DNF lagi tapi compile 3,6-4,5 detik per
  program kecil lawan 13-22 ms build gw bawaan. CI
  tidak lagi membatalkan jalan main, leg Windows
  dipin ke windows-2025, probe seed lintas platform
  ter-link lagi, dan workflow release dapat dry-run
  dengan tujuh arsip dan atestasi provenance.

- **2.0.8** — sandbox kapabilitas di kedua compiler,
  scheduler M:N, lapisan runtime Win32, dan bindgen
  header C: `gw run --allow=fs,net,env,process file.gw`
  dan `gwc run` dengan flag yang sama (atau
  `--allow=none`; bisa diulang, daftar koma
  terakumulasi) hanya memberi kapabilitas runtime yang
  disebut ke program yang dijalankan -- builtin berkas
  di fs, tcp/https_request di net, builtin lingkungan
  di env, dan run_cmd, panggilan extern (FFI), serta
  memori ptr mentah di process -- dan menolak sisanya
  secara fail-closed dengan R012 sebelum operasi
  dimulai; nilai tak dikenal dan `--allow` di build
  atau perintah lain adalah E_CLI, tanpa `--allow`
  program tetap tak terbatas, dan compiler-nya sendiri
  tidak pernah di-sandbox. Ini gerbang kapabilitas
  builtin, bukan isolasi OS. spawn/async kini
  mengantre tugas coroutine di worker pool (CPU online
  dibatasi 2..8, atau GW_WORKERS=1..64), bukan satu
  thread per future: di dalam tugas, await, channel
  recv/recv_timeout/select_recv, future.wait, sleep_ms,
  dan yield_now men-suspend dan membebaskan worker,
  spawn/await bersarang tetap maju bahkan dengan
  GW_WORKERS=1, dan kedalaman panggilan per tugas
  dibatasi 8192; tanpa preemption, thread utama tetap
  memblokir, dan Windows aarch64/arsitektur lain tanpa context
  switch tetap thread-per-future
  (examples/scheduler.gw). runtime/gw_platform.h
  menulis permukaan POSIX runtime dalam Winsock2/Win32
  di belakang _WIN32 -- dlopen LoadLibrary, socket,
  thread SRWLOCK/CONDITION_VARIABLE, subproses
  CreateProcess dengan quoting command-line persis,
  tanpa winpthreads -- dan gw.c memindahkan loader
  https, thread future, situs socket, dan spawn
  run_cmd ke sana; tools/check-platform.sh
  membuktikannya secara native dan melawan header
  Win32 stub (tanpa MinGW di sini). Program tetap
  belum bisa dibangun di Windows: poll/epoll, fcntl,
  sigaction, termios, dirent, internal pthread, dan
  pemindaian stack GC tersisa untuk tahap berikutnya.
  `gw bindgen [--lib NAME] FILE.h` (dan gwc, byte per
  byte) mem-parse subset header C -- prototipe dengan
  varargs dan callback, typedef, enum, konstanta
  #define, record layout persis -- menjadi deklarasi
  extern; apa pun di luar subset menjadi komentar
  terlewat yang menyebut alasannya, return lebih
  lebar/unsigned membawa catatan, dan #include tidak
  diikuti. Paritas checker 536 kasus, parser
  175 berkas, korpus emit 175 positif
  dan 44 negatif plus 9 runtime-fail
  dan 48 runtime-error, Wasm 18 positif
  dan 65 superset. Seed diperbarui sekali di
  rilis ini.

- **2.0.7** — build debug DWARF, seed 34% lebih kecil,
  regex_match Wasm, dan lokasi error runtime: `gwc
  build -g` (dan `emit-c -g`) mengeluarkan direktif
  `#line` yang menyebut berkas .gw dan baris setiap
  fungsi dan statement, import termasuk, lalu me-link
  `-g -O0` tanpa strip di semua rute (cc biasa, cc
  payload, TinyCC payload, aarch64), jadi DWARF dan
  addr2line/gdb menyebut sumber Gwejh Code, bukan C
  hasil generate; `-g` bersama `--release` ditolak,
  dan build biasa tanpa `#line` tetap identik
  byte-per-byte. Companion concat kini hanya inline di
  situs builder-loop -- builder garis lurus tetap satu
  panggilan amortized per situs -- jadi seed C
  ter-check-in turun 34% (13.205.462 ke 8.698.501
  byte, tambahan lane lain termasuk) sementara
  kemenangan loop-nya bertahan
  (terukur di lane: median concat 25,32 ms melawan
  Rust push_str 25,83 ms pada 2M). Backend Wasm
  meng-inline `regex_match` sebagai Thompson NFA
  prelude yang mencerminkan parser native aturan demi
  aturan, jadi `std:money`, `std:semver`, `std:units`,
  dan `std:validate` jalan di sana; sisa keluarga
  regex tetap ditolak dengan nama. Error runtime pada
  program hasil gwc kini mencetak prefiks native
  `file:line:column R-code` byte per byte --
  aritmetika, bounds, kunci map, parse, batas,
  rekursi -- dengan 48 kasus runtime-error dibandingkan
  byte-per-byte di stdout, stderr, dan exit code.
  Paritas checker 536 kasus, parser 173 berkas, korpus
  emit 174 positif dan 44 negatif plus 9 kasus
  runtime-fail dan 48 runtime-error, Wasm 18 positif
  dan 65 superset. Seed diperbarui sekali di rilis ini.

