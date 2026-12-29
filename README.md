# Gwejh Code

[English](#gwejh-code) · [Bahasa Indonesia](#bahasa-indonesia) ·
[Language guide (English)](LEARN.md) · [Panduan bahasa](BELAJAR.md)

Gwejh Code is a compact, statically typed programming language designed to
be easy to write and check, for both humans and AI. Source files use the
`.gw` extension, the compiler is called `gw`, and the currently supported
target is **Linux x86-64**. `gw build` produces a single static executable.

Current version: **0.10.0**.

## Key features

- Static types with one-line diagnostics that point to the exact line and
  column.
- Records with methods (`obj.method()`, `self`) and default field and
  argument values, without inheritance.
- Rest parameters (`...args`), spread, and the pipe operator (`x |> f()`).
- Optional values (`T?`, `none`, `??`, `?.`) and results (`T!`, `ok`,
  `err`, `try`).
- Enums and `match` without fallthrough, tuples, and destructuring.
- Function values and lambdas without capture, comprehensions,
  `break`/`continue`.
- Regular expressions without backtracking (Thompson NFA and Pike VM), so
  hostile patterns cannot make a program stop responding.
- Standard library: text, arrays, maps, bounded JSON, dates, mathematics,
  randomness, base64, URL encoding, CRC32, SHA-1, MD5, files, paths, and
  environment variables.
- `run_cmd` subprocesses without a shell, with time and output limits.
- `assert`/`assert_eq` and the `gw test` command.
- Built-in modules `std:queue`, `std:set`, and `std:http`.
- `extern` FFI for calling selected C library functions.

## Installation and build

Build prerequisites: Linux x86-64, Rust/Cargo 1.77+, GCC, binutils, GNU
Make, `tar`, `gzip`, `bzip2`, and `sha256sum`. `make portable` also needs
the Rust target `x86_64-unknown-linux-musl`:

```sh
rustup target add x86_64-unknown-linux-musl
git clone https://github.com/gwejhLabs/gwejh-code.git
cd gwejh-code
make test
make portable
./gw --version
```

`make test` runs the compiler test suite. `make portable` builds the
static `gw` binary in the repository directory. The required TinyCC and
musl source archives are included under `vendor/`; there are no external
crate dependencies.

## Usage

```sh
./gw eval 'sum(x * x for x in range(1, 5))'
./gw check examples/stok.gw
./gw run examples/stok.gw
./gw build examples/stok.gw -o stok
./stok
./gw test examples/fondasi.gw
```

`gw check` checks a program without running it. The `--json` mode returns
a structured diagnostic with `file`, `line`, `column`, `code`, and
`message`. `gw guide` prints a runnable syntax summary; `gw guide --mini`
prints the compact version intended as AI context.

Note: `gw run` and `gw eval` execute the given code and are **not a
sandbox**. Only run code you trust.

## Example

```gw
record User {
    name: str,
    age: int = 0,
    fn greet(prefix: str = "halo") -> str = prefix + " " + self.name
}
fn total(...nums: int) -> int = sum(nums)

let u = User{name: "Pengguna", age: 20}
print(u.greet(), total(1, 2, 3), "  x " |> trim() |> upper())
print(regex_find("^\\.([a-z]+) (.+)$", ".menu halo"))
```

A complete example is available in `examples/fondasi.gw`.

## Documentation

- [Language guide (English)](LEARN.md) — a summary guide to the language.
- [Panduan bahasa (Indonesia)](BELAJAR.md) — the full step-by-step guide.
- `guide.gw` and `guide-mini.gw` — runnable syntax summaries.
- `examples/` — example programs.
- `benchmark/README.md` — token measurement method and protocol.

On five reference functions with the `o200k_base` tokenizer, compact Gwejh
Code requires 121 tokens, compared with unannotated Python at 116,
annotated Python at 150, and Go at 194. These figures measure the text of
five functions, not the total tokens of an AI session.

## Status and limitations

Gwejh Code 0.10.0 is an early development version for small CLI programs on
Linux x86-64. Deliberate limitations in this version:

- No inheritance, closure capture, generics, interfaces, or traits.
- No async/await or threads; concurrency uses a single-threaded event loop
  (`fd_poll`).
- No exceptions; failures are expressed with the result type `T!`.
- No reflection, macros, or operator overloading.
- Memory management uses an arena, not a tracing garbage collector.
- `std:http` supports plain HTTP only.
- The `extern` FFI is limited to basic types; pointers, structs, variadic
  functions, and callbacks are not yet supported.

## Tooling

`gw fmt FILE [--check]` formats source. `gw lsp` runs a stdio language
server (diagnostics, hover, completion, formatting). Repeat builds use
a content-keyed cache (`GW_NO_CACHE=1` disables it), and unused runtime
sections are pruned from the produced binary.

## License

Gwejh Code is licensed under the Apache License, Version 2.0. See
[LICENSE](LICENSE). Programs written in Gwejh Code may be distributed under
any license chosen by their authors. Third-party components included under
`vendor/` remain under their respective licenses; see `vendor/README.md`
and run `./gw --licenses` for redistribution notices.

---

# Bahasa Indonesia


Gwejh Code adalah bahasa pemrograman bertipe statis yang ringkas, dirancang
agar mudah ditulis dan diperiksa oleh manusia maupun AI. Berkas sumber
menggunakan ekstensi `.gw`, compiler-nya bernama `gw`, dan target yang
didukung saat ini adalah **Linux x86-64**. Hasil `gw build` adalah satu
executable statis.

Versi saat ini: **0.10.0**.

## Fitur utama

- Tipe statis dengan diagnostik satu baris yang menunjuk baris dan kolom.
- Record dengan method (`obj.method()`, `self`), nilai bawaan field dan
  argumen, tanpa inheritance.
- Rest parameter (`...args`), spread, dan operator pipe (`x |> f()`).
- Optional (`T?`, `none`, `??`, `?.`) dan result (`T!`, `ok`, `err`, `try`).
- Enum dan `match` tanpa fallthrough, tuple dan destructuring.
- Function value dan lambda tanpa capture, comprehension, `break`/`continue`.
- Regex tanpa backtracking (Thompson NFA dan Pike VM), sehingga pola
  berbahaya tidak dapat membuat program berhenti merespons.
- Pustaka standar: teks, array, map, JSON dengan batas yang jelas,
  tanggal, matematika, acak, base64, URL, CRC32, SHA-1, MD5, berkas,
  path, dan variabel lingkungan.
- Subprocess `run_cmd` tanpa shell, dengan batas waktu dan ukuran output.
- `assert`/`assert_eq` dan perintah `gw test`.
- Modul bawaan `std:queue`, `std:set`, dan `std:http`.
- FFI `extern` untuk memanggil fungsi library C tertentu.

## Instalasi dan build

Prasyarat build: Linux x86-64, Rust/Cargo 1.77+, GCC, binutils, GNU Make,
`tar`, `gzip`, `bzip2`, dan `sha256sum`. Untuk `make portable`, target Rust
`x86_64-unknown-linux-musl` harus tersedia:

```sh
rustup target add x86_64-unknown-linux-musl
git clone https://github.com/gwejhLabs/gwejh-code.git
cd gwejh-code
make test
make portable
./gw --version
```

`make test` menjalankan rangkaian pengujian compiler. `make portable`
membangun binary `gw` statis di direktori repositori. Arsip sumber TinyCC
dan musl yang diperlukan sudah disertakan di `vendor/`; tidak ada
dependensi crate eksternal.

## Penggunaan

```sh
./gw eval 'sum(x * x for x in range(1, 5))'
./gw check examples/stok.gw
./gw run examples/stok.gw
./gw build examples/stok.gw -o stok
./stok
./gw test examples/fondasi.gw
```

`gw check` memeriksa program tanpa menjalankannya. Mode `--json`
mengembalikan diagnostik terstruktur berisi `file`, `line`, `column`,
`code`, dan `message`. `gw guide` mencetak ringkasan sintaks yang dapat
dijalankan; `gw guide --mini` mencetak versi ringkasnya untuk konteks AI.

Perhatian: `gw run` dan `gw eval` menjalankan kode yang diberikan dan
**bukan sandbox**. Jalankan hanya kode yang dipercaya.

## Contoh

```gw
record User {
    name: str,
    age: int = 0,
    fn greet(prefix: str = "halo") -> str = prefix + " " + self.name
}
fn total(...nums: int) -> int = sum(nums)

let u = User{name: "Pengguna", age: 20}
print(u.greet(), total(1, 2, 3), "  x " |> trim() |> upper())
print(regex_find("^\\.([a-z]+) (.+)$", ".menu halo"))
```

Contoh lengkap tersedia di `examples/fondasi.gw`.

## Dokumentasi

- [Panduan bahasa](BELAJAR.md) — penjelasan bertahap dari dasar sampai
  fondasi versi 0.10.0.0, dengan contoh yang terverifikasi berjalan.
- `guide.gw` dan `guide-mini.gw` — ringkasan sintaks yang dapat dijalankan.
- `examples/` — program contoh.
- `benchmark/README.md` — metode dan protokol pengukuran token.

Pada lima fungsi referensi dengan tokenizer `o200k_base`, penulisan Gwejh
Code ringkas memerlukan 121 token, dibandingkan Python tanpa anotasi 116,
Python dengan anotasi 150, dan Go 194. Angka tersebut mengukur teks lima
fungsi, bukan total token satu sesi AI.

## Status dan batasan

Gwejh Code 0.10.0 adalah versi pengembangan awal untuk program CLI kecil
di Linux x86-64. Batasan yang disengaja pada versi ini:

- Tidak ada inheritance, closure capture, generics, interface, atau trait.
- Tidak ada async/await dan thread; model konkurensi menggunakan event
  loop satu thread (`fd_poll`).
- Tidak ada exception; kegagalan dinyatakan dengan result `T!`.
- Tidak ada reflection, macro, atau operator overloading.
- Manajemen memori menggunakan arena, bukan garbage collector penelusur.
- `std:http` hanya HTTP polos.
- FFI `extern` terbatas pada tipe dasar; belum mendukung pointer, struct,
  variadic, dan callback.

## Lisensi

Gwejh Code dilisensikan di bawah Apache License, Version 2.0. Lihat
[LICENSE](LICENSE). Program yang ditulis dengan Gwejh Code boleh disebarkan
dengan lisensi apa pun pilihan pembuatnya. Komponen pihak ketiga yang
disertakan di `vendor/` mengikuti lisensi masing-masing; lihat
`vendor/README.md` dan jalankan `./gw --licenses` untuk catatan
redistribusinya.
