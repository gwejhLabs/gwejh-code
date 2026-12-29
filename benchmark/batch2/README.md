# Batch2: ARM64 + benchmark regex/arena-append-concat

Tanggal ukur: 2026-12-29 18:35–18:42 WIB (jam VPS). Mesin: VPS gwejh
(9 vCPU Xeon E5-2687W v4, RAM 12 GB), **lagi ramai**: load average
4,2–9,0 selama pengukuran, steal hypervisor 4–25%. Angka absolut
terinflasi beban tetangga; yang kokoh adalah urutan dan rasio antar
varian dalam run yang sama. `gw` 0.10.0, Python 3.12.3, Go 1.22.2,
gcc 13.3.0. Bot/sesi WA/whatGw live tidak disentuh; file sumber utama
tidak diubah, semua hasil di folder ini.

## ARM64: terbukti ELF statis, belum bisa dijalankan di VPS ini

Toolchain aarch64 yang **sudah ada** (tidak ada install/unduhan baru):

| kandidat | status |
|---|---|
| gcc/clang/musl cross aarch64 di PATH | tidak ada |
| clang WASI SDK 23 (`/root/lab/tools/wasi-sdk-34.0-x86_64-linux`) | target wasm saja, `aarch64-unknown-linux-musl` ditolak |
| Rust target | terpasang: `aarch64-linux-android`, `aarch64-apple-darwin`, x86_64 gnu/musl, wasm, windows. **`aarch64-unknown-linux-musl/gnu` tidak ada** |
| Android NDK 29 (`/root/lab/android-sdk/ndk/29.0.14206865`) | clang 21 full-target + `ld.lld` + `llvm-ar/ranlib` + `libclang_rt.builtins-aarch64-android.a` — ini yang dipakai |
| Go | `GOARCH=arm64` bisa, tapi itu membuktikan Go, bukan runtime Gwejh |
| qemu-aarch64 | **tidak ada** (hanya qemu-system-x86_64 + utilitas); image emulator Android hanya x86_64; binfmt kosong |

Bukti (`arm64/build-arm64.sh`, reproduksibel, ±45 dtk):

1. musl 1.2.6 dari `vendor/musl.tar.gz` (sha256 cocok `vendor/SHA256SUMS`)
   dibangun untuk `aarch64-unknown-linux-musl` dengan clang NDK,
   `-fno-pic -fno-pie` (objek PIC membawa relokasi GOT yang tidak dikenal
   linker TinyCC arm64).
2. C hasil generate `gw` ditangkap persis dari jalur `--release`
   (wrapper `CC` menyalin `program.c`), untuk `examples/stok.gw` dan
   `arm64/contoh.gw` (append+concat+regex).
3. `runtime/gw.c` dikompilasi aarch64 bersih (tanpa warning `-Wall -Wextra`).
4. Link statis dua pola:
   - pola `--release` via `ld.lld -static --gc-sections`:
     `out/stok-aarch64` 39.224 B, `out/contoh-aarch64` 60.448 B.
     Pembanding x86-64 release stok: 38.744 B.
   - pola backend default via `arm64-tcc` cross yang dibangun dari
     `vendor/tcc.tar.bz2` + `arm64/tcc-arm64-ldst.patch`:
     `out/stok-aarch64-tcc` 282.592 B, `out/contoh-aarch64-tcc` 282.856 B
     (lebih besar karena tanpa pruning runtime + gc-sections).
   - `out/runtime-aarch64.o` 546.424 B = partial link persis pola
     `tools/native.sh` (`crt1+crti+gw.o+libc.a+builtins+crtn`).
5. Verifikasi: `ELF 64-bit LSB executable, ARM aarch64, statically linked`,
   Type EXEC, Machine AArch64, tanpa INTERP, tanpa dynamic section;
   disassembly entry musl aarch64 masuk akal. Detail di `out/verify.txt`,
   hash di `out/SHA256SUMS`.

Temuan/blocker persis untuk fase ARM64 berikutnya:

- **Belum teruji jalan.** Tidak ada qemu-aarch64/mesin ARM64 di VPS;
  ELF terbukti bentuknya, bukan perilakunya. Uji jalan butuh salah satu
  dari: install resmi `qemu-user-static` (tidak dilakukan di sini), HP Android arm64 via Termux/adb, atau VPS ARM.
- **TinyCC vendored belum bisa menautkan objek clang aarch64 apa adanya**:
  `arm64-link.c` 0.9.27 hanya mengenal `R_AARCH64_LDST64_ABS_LO12_NC`;
  runtime/musl memakai LDST8/16/32/128 (`tcc: error: Unknown relocation
  type for got: 285`, 299 untuk LDST128 dari asm musl). Patch kecilnya
  ada di `arm64/tcc-arm64-ldst.patch` (diterapkan hanya ke salinan
  ekstrak, arsip vendor tidak diubah) dan dengan patch itu link berhasil.
  Alternatif `-mcmodel=large` tidak cukup: LDST128 dari asm musl tetap ada,
  dan Scrt1/rcrt1 musl memaksa `-fPIC` yang bentrok dengan large model.
- **long double aarch64 = quad-precision**: musl butuh helper
  `__extenddftf2` dkk dari compiler-rt/libgcc. Di bukti ini diambil dari
  builtins NDK; build resmi nanti harus memutuskan sumbernya
  (compiler-rt sendiri vs libgcc cross) dan lisensinya.
- **Compiler `gw` sendiri belum portabel**: `build.rs` assert hanya
  x86_64 gnu/musl; `tools/native.sh` mengasumsikan CC host untuk musl+TCC;
  Rust std `aarch64-unknown-linux-musl` belum terpasang (unduhan rustup =
  keputusan terpisah). `pruned_runtime` di `src/backend.rs` generik
  ELF64-LE dan relokasi, tapi belum teruji di objek aarch64; daftar
  direktori FFI `lib_arg` masih x86_64. Runtime C sendiri bersih dari
  asm/`__x86`/syscall langsung dan memakai `unsigned char` di jalur byte,
  jadi risiko signedness `char` (aarch64 unsigned) kecil tapi tetap
  perlu tes jalan.
- Urutan kerja yang disarankan: (1) putuskan qemu-user-static vs HP
  untuk uji jalan ELF yang sudah ada; (2) masukkan patch LDST ke
  vendor TCC (ganti arsip + SHA256SUMS sesuai `vendor/README.md`);
  (3) generalisasi `native.sh`/`build.rs` untuk target aarch64-musl
  (cross CC + `arm64-tcc`/libtcc cross atau gw native di ARM64);
  (4) pasang Rust std aarch64-musl bila gw mau jalan native di ARM64.

## Benchmark: regex + arena/append/concat

Metode (`run_bench.py`, hasil mentah `results.json`): input/pola/checksum
stdout identik di semua bahasa dan diverifikasi harness sebelum timing;
waktu = wall clock proses penuh termasuk startup; RSS puncak dari
`/usr/bin/time -v`; 9 repetisi (hello 15), urutan varian dirotasi;
tanpa pin CPU (pin ke CPU 8 dicoba, justru memperparah antrean di VPS
bersama ini). Varian: `gw-release` (`gw build --release`, cc -O2),
`gw-tcc` (backend default TinyCC), Python 3.12, Go 1.22 (`go build`
default). Ukuran Python = ukuran skrip saja (interpreter tidak dihitung);
ukuran Go termasuk info simbol bawaan `go build`.

### hello (startup, print 42)

| varian | median | min | RSS median | ukuran |
|---|---:|---:|---:|---:|
| gw-release | 5,3 ms | 2,6 ms | 0,2 MB | 38.712 B |
| gw-tcc | 5,8 ms | 2,3 ms | 0,2 MB | 60.580 B |
| python | 64,2 ms | 37,4 ms | 10,0 MB | 10 B |
| go | 15,6 ms | 5,3 ms | 1,6 MB | 1.893.825 B |

### regex (find-all, teks log 4.014.080 B saat diukur, 49.152 match, pola `([0-9]{4}-[0-9]{2}-[0-9]{2}) [0-9:]+ (INFO|WARN)`)

| varian | median | min | RSS median | ukuran |
|---|---:|---:|---:|---:|
| gw-release | 1.465,4 ms | 1.297,4 ms | 16,8 MB | 55.096 B |
| gw-tcc | 1.440,4 ms | 1.183,9 ms | 16,8 MB | 86.728 B |
| python | 216,2 ms | 180,3 ms | 16,4 MB | 651 B |
| go | 586,1 ms | 429,9 ms | 14,4 MB | 2.269.885 B |

Regex Gwejh (Thompson NFA + Pike VM) linear dan aman, tapi konstanta
besar: ±2,7 MB/dtk, ±6,8× lebih lambat dari Python `re` dan ±2,5× dari
Go RE2 pada pola ini. Scaling terukur linear (0,25 MB: 80 ms, 1 MB:
390 ms, 4 MB: 1,36 dtk), jadi ini bukan kuadratik tersembunyi.
Catatan: sesudah pengukuran (18:42:45) nama di blok log sumber diganti
pihak lain (andika/sailox/eriri -> pengguna/teman/asisten) di ketiga
bahasa secara konsisten; teks sumber sekarang 4.063.232 B, pola dan
jumlah match sama, jadi rerun menghasilkan checksum panjang beda
1,2% dari tabel ini.
Bentuk hasil juga beda beban: Gwejh `regex_find_all` mengembalikan
`[[full, grup...], ...]`, Go `FindAllStringSubmatch` serupa, Python
`finditer` di sini hanya menghitung — Python diuntungkan alokasi,
tapi selisih 6,8× terlalu besar untuk dijelaskan itu saja.

### regex_evil (anti-ReDoS, `^(a+)+$` atas 30×`a`+`b`)

| varian | median | min | RSS median | ukuran |
|---|---:|---:|---:|---:|
| gw-release | 10,4 ms | 2,7 ms | 0,2 MB | 55.096 B |
| gw-tcc | 6,3 ms | 3,2 ms | 0,2 MB | 84.948 B |
| python | >8 dtk timeout | - | - | 110 B |
| go | 12,7 ms | 7,7 ms | 2,0 MB | 2.268.037 B |

Ini bukan perbandingan kecepatan yang adil, ini bukti keamanan:
backtracking Python meledak, Pike VM Gwejh dan RE2 Go selesai seketika.

### concat_naive (`s += "0123456789abcdef"` ×20.000 = 320.000 B, bentuk sama)

| varian | median | min | RSS median | ukuran |
|---|---:|---:|---:|---:|
| gw-release | 14,2 ms | 7,5 ms | 0,8 MB | 38.712 B |
| gw-tcc | 18,6 ms | 11,8 ms | 0,8 MB | 63.132 B |
| python | 69,9 ms | 54,5 ms | 10,5 MB | 283 B |
| go | 5.231,2 ms | 4.102,0 ms | 61,3 MB | 1.893.649 B |

Cap/tip in-place Gwejh bekerja: concat naif amortized, RSS terkecil.
Python di dalam fungsi terbantu optimasi in-place CPython (di level
modul/global kode sama terukur 16 dtk untuk 60.000× — jebakan nyata).
Go naif kuadratik alokasi+salin (±3,2 GB total alokasi); angka absolutnya
tidak stabil di VPS ini (probe awal 0,53 dtk, saat benchmark 4,1–6,2 dtk,
`GOGC=off` malah 6,9 dtk/RSS 3,1 GB — biayanya alokasi+salin+page fault,
bukan GC scan), tapi arahnya pasti: jangan concat string Go di loop.

### concat_idiomatic (200.000×16 B = 3.200.000 B; Gwejh append+join, Python join, Go strings.Builder)

| varian | median | min | RSS median | ukuran |
|---|---:|---:|---:|---:|
| gw-release | 69,1 ms | 52,4 ms | 20,2 MB | 42.808 B |
| gw-tcc | 95,7 ms | 86,8 ms | 20,2 MB | 65.508 B |
| python | 62,4 ms | 55,8 ms | 14,6 MB | 110 B |
| go | 29,0 ms | 17,8 ms | 4,6 MB | 1.899.141 B |

Catatan penting: di Gwejh cara "idiomatik" ini **bukan** yang tercepat —
`s +=` naif untuk 200.000× terukur ±20 ms (probe tunggal), 3–4× lebih
cepat dari append+join dan RSS jauh lebih kecil (array potongan +
salinan arena lama = 20,2 MB). Rekomendasi gaya Gwejh: pakai `s +=`.

### append_int (append 5.000.000 int + traversal sum)

| varian | median | min | RSS median | ukuran |
|---|---:|---:|---:|---:|
| gw-release | 496,2 ms | 377,9 ms | 102,1 MB | 38.712 B |
| gw-tcc | 944,6 ms | 778,6 ms | 102,1 MB | 63.396 B |
| python | 882,0 ms | 734,9 ms | 201,5 MB | 144 B |
| go | 456,1 ms | 347,9 ms | 138,2 MB | 1.893.985 B |

Gwejh release setara Go (median 496 vs 456 ms) dengan RSS lebih kecil
(102 vs 138 MB) dan binary 49× lebih kecil. Harga arena terlihat di RSS:
data akhir 40 MB (5 jt × 8 B), RSS 102 MB karena buffer lama hasil
pertumbuhan cap tidak dibebaskan. Backend TinyCC ±1,9× lebih lambat dari
release di loop ini; di regex keduanya setara (beban di runtime, bukan
kode generate).

## Kesimpulan

- ARM64: runtime + program contoh sudah terbukti jadi ELF aarch64
  statis dua jalur link, hanya dari toolchain yang sudah ada. Blocker
  tersisa persis: belum ada cara menjalankan di VPS (qemu/HP), patch
  LDST untuk TCC vendored, sumber compiler-rt quad, dan generalisasi
  build.rs/native.sh + Rust std aarch64-musl untuk compiler-nya.
- Kuat: startup, ukuran binary, RSS, concat naif, append setara Go,
  regex aman anti-ReDoS.
- Lemah: throughput regex Pike VM (±2,7 MB/dtk pada pola log ini,
  6,8× di belakang Python) dan RSS arena pada append besar.
  Optimasi regex berikutnya yang paling masuk akal: prefilter literal/
  kelas awal (mis. cari digit/`INFO|WARN` dengan memchr) sebelum VM,
  atau cache program regex terkompilasi — ukur dulu dengan workload ini.

Perintah reproduksi:

```sh
cd /root/lab/gwejh-code/benchmark/batch2
./arm64/build-arm64.sh        # bukti ARM64, hasil di arm64/out/
BENCH_CPU=none python3 run_bench.py   # benchmark, hasil di results.json
```
