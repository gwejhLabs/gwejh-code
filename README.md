# Gwejh Code

Bahasa kecil bertipe statis untuk program CLI di Linux. Berkasnya `.gw`,
perintahnya `gw`, hasil build-nya satu executable statis yang bisa disalin
ke mesin lain tanpa memasang runtime.

Gwejh Code dibuat dengan dua pembaca dalam pikiran: manusia yang baru
belajar, dan model AI yang harus menulis kode yang benar dalam sekali
jalan. Karena itu sintaksnya pendek, pesan kesalahannya satu baris dengan
posisi yang tepat, dan `gw guide --mini` mencetak ringkasan bahasa yang
bisa langsung diberikan sebagai konteks ke model mana pun.

## Langsung coba

Di folder ini ada `./gw` siap pakai. Tidak perlu menginstal Rust, GCC, Python,
VM, atau paket pengembangan C untuk perintah dasar.

```sh
./gw --version
./gw eval 'sum(x * x for x in range(1, 5))'  # 30
./gw check examples/stok.gw
./gw run examples/stok.gw
./gw build examples/stok.gw -o stok
./stok
```

Hasil dua perintah yang menjalankan program stok:

```text
Terjual: 20
Sisa stok: 6
Pesan lagi: 14
```

`gw build` menghasilkan satu executable statis. Salin hasilnya saja untuk
menjalankan aplikasi di Linux x86-64 lain. Tanpa `-o`, output memakai nama
dasar berkas sumber, tanpa ekstensi, di direktori saat ini. `gw build
--release` memakai `cc -O2` eksternal (`CC` bisa diatur), bukan syarat untuk
build biasa. `gw run` dan `gw eval` membuat executable sementara dalam
direktori privat di `$TMPDIR` atau `/tmp`; direktori itu harus mengizinkan
eksekusi. Ini **bukan sandbox**. Jalankan hanya kode yang dipercaya.

## Alur kerja untuk AI

`./gw guide` mencetak [ringkasan sintaks yang bisa dijalankan](guide.gw).
Untuk hemat konteks, `./gw guide --mini` mencetak
[versi pendek](guide-mini.gw) yang tetap bisa dijalankan. Cukup kirim salah satunya ke model yang belum mengenal bahasanya.
Model bisa mengecek hasil lewat stdin tanpa membuat proyek baru:

```sh
./gw guide --mini | ./gw run -
printf 'fn luas(p, l: int) = p * l\n' | ./gw check --lib -
printf 'print(2 + false)\n' | ./gw check -
printf 'print(2 + 3)\n' | ./gw check - --json
```

`eval` mencetak nilai ekspresi terakhir jika ada. `check --lib` juga menerima
kumpulan fungsi tanpa titik masuk. `check` tidak memanggil backend.
Jika benar, ia diam dan keluar dengan kode
0 (`{"ok":true}` dalam mode JSON). Jika salah, satu diagnostik dikirim ke
stderr dan kode keluar bukan 0. Contoh: `<stdin>:1:9 E213 cannot apply '+' to
int and bool`. Posisi baris dan kolom mulai dari 1; kolom menghitung karakter
Unicode, bukan byte. `--json` memberi `file`, `line`, `column`, `code`, `message`.

## Sintaks singkat

```text
fn bayar(harga, jumlah, diskon: int) = harga * jumlah - diskon
fn status(stok: int) = stok == 0 ? "habis" : stok < 5 ? "tipis" : "aman"

let transaksi = [50, -20, 10]
let masuk = sum(x for x in transaksi if x > 0)
print(masuk)                   // 60
print(cumsum(transaksi))       // [50, 30, 40]
print(status(3))               // tipis
print(bayar(12000, 3, 5000))   // 31000
```

- Tulis pernyataan langsung **atau** `fn main() { ... }`. Titik koma opsional.
  `fn f(x: int) = x + 1` mengembalikan ekspresi. Bentuk blok memakai `return`.
  Parameter perlu tipe, hasil fungsi dapat diinferensi kecuali untuk rekursi
  (`fn faktorial(n: int) -> int = n < 2 ? 1 : n * faktorial(n - 1)`).
- `let` untuk deklarasi; `=`, `+=`, `-=`, `*=`, `/=`, `%=` untuk mengubah nilai.
  Ada `if`/`else if`/`else`, `for x in xs`, dan `while`. Evaluasi kiri ke kanan;
  `&&`, `||` dan `? :` tidak menjalankan cabang yang dilewati.
- `int` bertanda 64 bit, `float` 64 bit, `bool` (`true`/`false`), `str` UTF-8, `bytes`, array homogen
  `[T]` (termasuk bersarang dan `[Record]`), record, dan map `{str:T}`.
  Array tidak dapat dimutasi dan indeks dimulai dari 0; literal kosong perlu
  anotasi (`let xs: [int] = []`). `len(teks)` menghitung nilai skalar Unicode.
  `+` juga menyambung dua string; `str(n)` mengubah nilai apa pun menjadi teks.
- `range(end)` atau `range(start, end)` tidak menyertakan batas akhir; rentang
  naik saja, dihitung tanpa menyimpan seluruh larik. `sum`, `min`, `max` bekerja
  pada `[int]` atau reduksi seperti `max(len(s) for s in kata if len(s) > 1)`.
  `min(a,b)` dan `max(a,b)` juga menerima dua `int`. `cumsum(xs)` menghasilkan
  larik jumlah kumulatif. `print` menerima satu nilai dan menambahkan baris baru.
- Pembagian bulat membulat ke arah nol. Overflow, pembagian dengan nol, indeks
  di luar batas, `min`/`max` dari urutan kosong dan rekursi terlalu dalam
  (sekitar 100 ribu panggilan bersarang) menghentikan program dengan lokasi
  dan kode error. `sum` dari urutan kosong bernilai 0.

Contoh: [kasir](examples/kasir.gw), [rekap dengan main](examples/rekap.gw),
[stok](examples/stok.gw), [nilai siswa](examples/nilai-siswa.gw),
[voucher](examples/voucher.gw), [jadwal](examples/jadwal.gw).
Baru belajar bahasanya? Ikuti [panduan belajar dari dasar](BELAJAR.md)
— contoh per contoh yang sudah diverifikasi jalan, lembar hafalan, dan latihan.

## Mengukur hasil

```sh
python3 benchmark/bench.py --check all            # Gwejh, Python dan Go 1.21+
python3 benchmark/bench.py --tiktoken              # opsional: butuh tiktoken
python3 benchmark/bench.py --baseline --tiktoken   # solusi awal
python3 benchmark/trial.py plan                    # urutan tugas-bahasa
python3 benchmark/usage.py log.jsonl               # dari penggunaan API nyata
python3 tools/timing.py --repeat 25 --release      # sertakan perbandingan cc
```

`trial.py` menyiapkan delapan tugas tertahan dan menguji jawaban yang sudah
Pengguna tinjau; `usage.py` merangkum token API nyata dari log yang sama. Lihat
[protokol lengkap](benchmark/README.md).

Pada lima fungsi referensi `o200k_base`, penulisan Gwejh awal butuh 206 token,
versi ringkas 121. Versi ringkas Python tanpa anotasi 116, dengan anotasi 150,
Go 194. Ini hasil untuk **teks lima fungsi**, bukan bukti penghematan per sesi AI.
Lihat [metode, kasus, dan protokol pengukuran total](benchmark/README.md).

## Membangun ulang compiler

Khusus pengembang compiler: Linux x86-64, Rust/Cargo 1.77+, GCC, binutils,
GNU Make, `tar`, `gzip`, `bzip2`, `sha256sum` dan utilitas shell standar.
Arsip sumber [TinyCC dan musl](vendor/README.md) sudah disertakan; tidak ada
dependensi crate eksternal. Untuk `make portable`, target Rust
`x86_64-unknown-linux-musl` harus tersedia (jika memakai rustup, tambahkan
terlebih dahulu dengan `rustup target add x86_64-unknown-linux-musl`).

```sh
make test      # cargo test --locked --offline
make build     # target/release/gw untuk host
make portable  # build statis lalu perbarui ./gw
```

Parser dan pemeriksa tipe di Rust menerjemahkan program ke subset C99.
`libtcc` tertanam mengompilasi kode itu dan menautkan `runtime.o`, yang sudah
memuat bagian musl yang diperlukan. Tidak perlu header C di mesin pemakai.
Lihat `./gw --licenses` dan [catatan redistribusi](vendor/README.md).

**v0.3:** record bertipe statis dan map string, fondasi struct/atribut
whatsmeow:

```gw
record Node { tag: str, attrs: {str: str}, kids: [Node], data: bytes }
let node = Node{tag: "iq", attrs: {"id": "abc"}, kids: [], data: bytes("")}
node.attrs["from"] = "628@s.whatsapp.net"
node.kids = append(node.kids, Node{tag: "pair", attrs: {}, kids: [], data: bytes("")})
print(node)                 // Node{tag: iq, attrs: {id: abc, from: ...}, kids: [...], data: }
print(map_get(node.attrs, "x", "-"))
for k in node.attrs { print(k) }
```

- Deklarasi `record Nama { field: tipe, ... }` di level atas (boleh diimpor);
  literal `Nama{field: nilai, ...}` wajib semua field tepat sekali, urutan bebas.
  Akses `j.user`, mutasi `j.device = 2` / `j.device += 1`, termasuk rantai
  `node.kids[0].attrs["id"] = "x"`. Record boleh rekursif lewat array/map
  (`kids: [Node]`) dan saling merujuk antar-deklarasi.
- Map `{str:T}`: literal `{"id": "abc"}`, kosong perlu anotasi
  `let m: {str:int} = {}` (juga terinferensi dari konteks argumen/return/field).
  Baca `m["id"]` (kunci hilang = error runtime `R009` berlokasi), tulis
  `m["id"] = "x"` / `m["n"] += 1`, `len(m)`, `map_has`, `map_get(m, k, bawaan)`,
  `map_keys`, `map_values`, `map_del`; `for k in m` mengiterasi kunci urutan
  sisipan (snapshot). Kunci duplikat di literal: yang terakhir menang.
- Record dan map adalah **referensi bersama**: penugasan/argumen berbagi objek
  yang sama, mutasi terlihat lewat semua alias. Array tetap nilai tak berubah
  (`append` mengembalikan array baru; `xs[0] = 1` ditolak).
- `print`, `str`, `==`/`!=` bekerja struktural untuk record/map/array
  (bytes di dalam komposit dicetak hex; nilai siklik dicetak `...`).
- Anotasi `let` umum: `let j: Jid = ...`.

**v0.2:** modul `import`, tipe `bytes`, bitwise, `append`/`slice`,
argumen program, stdin, file, TCP, dan kripto (SHA-256/512, HMAC, HKDF,
AES-GCM/CBC, X25519) — fondasi menuju library besar. Porting whatsmeow
ada di `whatsmeow/` (lihat bagian whatsmeow di bawah), statusnya di
`whatsmeow/STATUS.md`. Record belum punya method/default field;
map hanya berkunci `str`. Runtime menggunakan arena; sejak v0.5 ada
`arena_mark`/`arena_reset` eksplisit buat program event-loop yang hidup
lama (lihat v0.5 di bawah), tanpa itu alokasi berulang tetap bertambah
sampai program selesai.

**v0.4:** float, dekripsi kripto yang bisa gagal tanpa abort, file atomik,
dan event loop TCP — celah bahasa menuju client whatsmeow penuh:

```gw
let suhu: float = 36.5
print(suhu + 0.5)                       // 37.0; int/float tidak dicampur otomatis
print(float(3) + float("2.5"))          // 5.5
print(int(-2.9))                        // -2 (potong ke arah nol)

let hasil = aes_gcm_decrypt_try(kunci, nonce, cipher, aad)  // [bytes]
if len(hasil) == 0 { print("auth gagal, program tetap hidup") }
else { print(str(hasil[0])) }           // aes_cbc_decrypt_try sama bentuknya

print(write_bytes_atomic("store.bin", data, 0o600))  // temp+fsync+chmod+rename
print(file_mode("store.bin"))           // 384
print(chmod_file("store.bin", 0o600) && rename_file("store.bin", "store2.bin"))
print(delete_file("store2.bin"))

let siap = fd_poll([sock], 1000)        // [1] terbaca, [0] timeout, [-1] error/hangup
let chunk = tcp_recv_timeout(sock, 65536, 0)  // kosong = timeout/EOF/error
let terkirim = tcp_send_nb(sock, data)  // >=0 byte terkirim, 0 would-block, -1 error
```

- **Float** (`float`, f64): literal `1.5`, `2e3`, `1.25e-2`; `+ - * / %`,
  perbandingan, unary `-`, di array/record/map, `print`/`str`/`==`,
  `sum`/`min`/`max`/`cumsum`/reduksi `[float]`, `float(int)`, `float(str)`,
  `int(float)`. Campur `int`+`float` ditolak saat check. Bagi nol float
  mengikuti IEEE: `inf`/`nan`, bukan abort. Literal oktal `0o600` juga baru.
- **Dekripsi aman**: `aes_gcm_decrypt_try(key, nonce, cipher, aad)` dan
  `aes_cbc_decrypt_try(key, iv, cipher)` mengembalikan `[bytes]` — `[]`
  untuk kegagalan apa pun (auth, padding, panjang, kunci), `[plain]` bila
  berhasil (plain boleh kosong). Varian tanpa `_try` tetap abort.
- **File**: `chmod_file(path, mode)`, `rename_file(a, b)`,
  `delete_file(path)`, `make_dir(path)` (termasuk induknya) → `bool`;
  `file_mode(path)` → bit izin (`-1` bila tidak ada);
  `write_bytes_atomic(path, data, mode)` / `write_file_atomic(path, teks, mode)`
  menulis ke berkas temp di direktori yang sama, `fsync`, `fchmod(mode)`,
  lalu `rename` menimpa target dan `fsync` direktori (best effort) —
  pembaca tidak pernah melihat isi setengah jadi, dan mode persis seperti
  diminta. Gagal = `false`, temp dibersihkan.
- **Event loop, bukan thread**: arena dan record/map bersama tidak aman
  diakses banyak thread, jadi model konkurensinya satu thread yang
  menunggu banyak fd sekaligus: `fd_poll(fds, ms)` / `fd_poll_write(fds, ms)`
  → `[int]` flag per fd (`1` siap, `0` timeout, `-1` error/hangup),
  `tcp_poll(fd, ms)` versi satu fd, `tcp_recv_timeout(fd, maks, ms)`,
  `tcp_send_nb(fd, data)` (kirim sebagian; antrekan sisanya sendiri),
  `tcp_connect_timeout(host, port, ms)`, `tcp_set_nonblocking(fd, bool)`,
  `tcp_port(fd)`, dan `now_ms()` (monotonik, buat deadline/timer).
  Timeout `< 0` = tunggu selamanya, `0` = langsung kembali. Pola client:
  hitung timeout poll dari timer terdekat (mis. keepalive), layani fd yang
  siap, ulangi. `tcp_recv`/`tcp_send`/`tcp_accept` lama tetap ada.

**v0.5:** zlib/gzip dan arena mark/reset — node terkompresi dan
appstate whatsmeow, plus memori proses client yang hidup lama:

```gw
let packed = zlib_compress(node_bytes)[0]        // level bawaan 6
let packed9 = zlib_compress(node_bytes, 9)[0]    // level 0..9
let node = zlib_decompress(packed, 16777216)     // [bytes], cap 16 MiB
if len(node) == 0 { print("node rusak / lewat cap, tetap hidup") }
let appstate = gzip_decompress(gzip_bytes, 67108864)
print(hex(zlib_compress(bytes("halo dunia"))[0]))
// 789ccb48ccc9574829cdcb4c040014f103d6 (sama dengan Python zlib)

let mark = arena_mark()
// ... proses satu pesan: record/map/bytes sementara ...
print(arena_reset(mark))   // true; arena_used() kembali seperti sebelum mark
```

- **Kompresi**: `zlib_compress(data[, level])`,
  `gzip_compress(data[, level])`, `zlib_decompress(data[, max_output])`,
  `gzip_decompress(data[, max_output])` — semuanya mengembalikan
  `[bytes]`: `[hasil]` bila berhasil (hasil boleh kosong), `[]` untuk
  kegagalan apa pun (data rusak/terpotong, checksum Adler-32/CRC-32
  salah, sampah sesudah stream, level di luar 0..9, cap negatif atau
  terlampaui). Tidak pernah abort karena data rusak. Level bawaan 6,
  cap bawaan 64 MiB; untuk data dari jaringan **sebut cap-nya
  eksplisit** — itu batas keras anti zip-bomb, buffer tidak pernah
  tumbuh melewatinya (plafon keras 1 GiB untuk cap dan input
  kompresi). Inflate menerima blok stored/fixed/dynamic, header gzip
  lengkap (FEXTRA/FNAME/FCOMMENT/FHCRC) dan multi-member; zlib dengan
  preset dictionary (FDICT) ditolak sebagai `[]`. Kompresornya LZ77
  hash-chain + Huffman tetap (stored bila lebih kecil, level 0 selalu
  stored), header gzip deterministik (mtime 0, tanpa nama). Rasio
  kalah dari Huffman dinamis zlib/Python pada data sangat berulang,
  tapi formatnya standar dan saling terbaca. Tidak ada library
  eksternal: DEFLATE ditulis di runtime seperti kripto v0.2.
- **Arena mark/reset, bukan GC**: `arena_mark()` → `int` id buram,
  `arena_reset(mark)` → `bool`, `arena_used()` → byte arena terpakai.
  Reset membebaskan semua alokasi arena sesudah mark (termasuk buffer
  internal map yang dibuat sesudahnya) dan membatalkan mark yang lebih
  baru; id tak dikenal/sudah dipakai mengembalikan `false`, tidak
  crash. **Peringatan**: nilai apa pun yang dialokasi sesudah mark —
  str/bytes/array/record/map, termasuk yang disimpan ke record/map
  lama — menjadi dangling sesudah reset. Pola aman: state berumur
  panjang dialokasi sebelum loop, di tiap iterasi ambil mark, proses
  pesan, simpan hanya int/bool atau kirim responsnya, lalu reset.
  Nilai yang harus hidup melewati iterasi tidak boleh dibuat sesudah
  mark. Tanpa reset, perilaku lama tetap: arena dibersihkan saat
  program selesai.
- **Perbaikan alokasi lain**: temporer internal yang tidak pernah
  keluar ke program sekarang scratch `malloc`/`free`, bukan arena —
  path file/host, padding SHA/HMAC/HKDF, array `fd_poll`, buffer
  baca file/input (hasil disalin persis ukurannya), dan buffer terima
  TCP (dulu `tcp_recv(fd, 65536)` menahan 64 KiB arena per paket
  sekecil apa pun, sekarang hanya byte yang benar-benar diterima).
  Internal map (keys/vals/tabel hash) juga `malloc`/`realloc`:
  tumbuh dan `map_del` membebaskan buffer lama, bukan menumpuk di
  arena. `str`/`print` nilai bersarang dibangun dalam satu buffer
  scratch, bukan concat arena kuadratik. Alokasi besar (>8 KiB)
  mendapat blok persis ukurannya agar tidak menelantarkan sisa blok
  kecil. Yang **belum** berubah: `append`/concat/`slice` tetap
  menyalin (array immutable dan bisa beralias, jadi yang lama tidak
  aman dibebaskan), dan tidak ada GC penelusur — tanpa mark/reset
  berkala, loop yang terus mengalokasi tetap menumbuhkan arena.

## FFI: panggil library C (`extern`, 0.7)

```gw
extern "m" fn sqrt(x: float) -> float
extern "SDL2" fn SDL_Init(flags: int) -> int
extern "SDL2" fn SDL_Quit()
extern fn strcmp(a, b: str) -> int   // tanpa nama lib = libc
print(sqrt(144.0))
print(SDL_Init(0x20))                // SDL_INIT_VIDEO
SDL_Quit()
```

Contoh jalan: `examples/ffi-sdl.gw`
(`SDL_VIDEODRIVER=dummy ./gw run examples/ffi-sdl.gw` untuk headless).

Aturan subsetnya, jujur dan tertutup:

- Tipe parameter hanya `int`/`float`/`bool`/`str`; return ditambah
  `void`. Tidak ada pointer, struct, varargs, callback, atau array —
  fungsi C yang butuh itu belum bisa dipanggil.
- `float` = C `double` persis (libm aman). `int` return = C `int`
  (32-bit, di-sign-extend); argumen `int` dikirim 64-bit sehingga
  callee yang membaca `int`/`unsigned int` melihat 32 bit bawahnya —
  jadi `SDL_Init(0x20)` benar, tapi fungsi yang *mengembalikan*
  `long`/`size_t`/`pointer` tidak boleh dideklarasikan `-> int`.
- `str` dikirim sebagai salinan NUL-terminated (NUL di tengah
  mengakhiri string di mata C) dan return `str` disalin dari
  `const char *` (`NULL` jadi `""`, aslinya tidak dibebaskan —
  cocok untuk `SDL_GetError`/`getenv`, bukan untuk `strdup`).
- Nama lib adalah nama polos (`"m"`, `"SDL2"`), bukan path. Linker
  memakai `lib<name>.so` bila ada, kalau tidak file runtime
  `lib<name>*.so*` terpendek (jadi SDL2 tanpa paket -dev tetap bisa).
- Program yang **memanggil** extern dibangun dengan `cc` sistem +
  library-nya dan hasilnya biner dinamis biasa — bukan statis
  standalone seperti program tanpa extern, karena library glibc
  (SDL2) tidak bisa masuk biner musl statis. Deklarasi extern yang
  tidak pernah dipanggil tidak menarik library apa pun.
- `len(str)` sekarang O(1): jumlah codepoint di-cache di struct
  string saat dibuat (concat/append menjumlah cache, bukan scan
  ulang).

## whatsmeow di Gwejh Code

`whatsmeow/` berisi porting whatsmeow (fork `gwejhLabs/whatsmeow-gwejh`)
ke Gwejh Code: token/JID/binary node, Noise handshake + pairing, Signal
(libsignal) + store, protobuf runtime + 60 skema `proto_wa_*`/
`proto_instamadillo_*` hasil generate, TLS 1.3 + websocket, client
event-loop, kirim/terima pesan, grup/user/newsletter/media, appstate
sync, types/events, argo subset, armadillo/sendfb, HTTP media,
GraphQL, dan reporting token. Semua modul bisa diimpor dalam satu
program (sisi features memakai nama `WmF*`/`wm_f_*`, `node_bridge.gw`
mengonversi `WmFNode`<->`WmNode`); `whatsmeow/integration_test.gw`
membuktikannya ujung-ke-ujung secara mock.

Batas jujurnya: **belum pernah login/konek ke WhatsApp asli** — semua
tes lokal/mock (termasuk TLS/websocket/HTTP lawan server lokal).
Celah yang diketahui: codec argo penuh, SQL sqlstore (store file
atomik sebagai gantinya), root store TLS/ECDSA, HTTP/2, GC penelusur
(arena mark/reset sebagai gantinya), dan perilaku server live.
Inventaris + cakupan persis ada di `whatsmeow/STATUS.md`.

```sh
./gw run whatsmeow/integration_test.gw
python3 whatsmeow/tls_local_test.py
python3 whatsmeow/websocket_local_test.py
python3 whatsmeow/http_local_test.py ./gw
```

## Fondasi 0.8 (2026-12-29)

Method pada record (`obj.method()`, `self`, tanpa inheritance),
default argumen + default field, rest `...args`, spread `...xs`,
pipe `x |> f()`, optional `T?`/`none`/`??`/`?.`, result
`T!`/`ok`/`err`/`try`, enum + `match`, tuple + destructuring,
function value + lambda tanpa capture, comprehension, `for i, x`,
`break`/`continue`, interpolasi `"${x}"`, `format`, `print(a, b)`,
`in`, slice `xs[1:]`, regex anti-ReDoS (Thompson NFA + Pike VM:
`regex_match/find/find_all/replace/split/valid`, flag `i/m/s`),
stdlib teks/array/map/JSON/tanggal-WIB/math/random/base64/url/
crc32/sha1/md5/path/file/env, subprocess `run_cmd` tanpa shell
(timeout + batas output), `assert`/`assert_eq` + `gw test`, modul
`std:queue`, `std:set`, `std:http` (HTTP polos; HTTPS via TLS
whatGw). Contoh: `examples/fondasi.gw`, panduan: `BELAJAR.md` §22.
Sengaja tidak ada: inheritance, closure capture, generics,
async/thread, exception, reflection/macro — alasan di BELAJAR §22.


## 0.12.0

- Package registry format: `gwejh.json` manifest with versions,
  transitive dependencies, Git URL and local folder sources,
  `gwejh.lock` lockfile with SHA-256 hashes, `gw pkg install` and
  `gw pkg verify`. Installing copies `.gw` files only; package code
  is never executed at install time. No central public registry yet —
  sources are always explicit in the manifest.
- LSP: definition, references, rename, document symbols, and
  semantic tokens, on top of diagnostics/hover/completion/formatting.
- Step-by-step tutorial: `TUTORIAL.md` / `TUTORIAL.en.md`; second
  example project in `examples/proyek-catatan/`.
- Generics/async decision recorded in `DESIGN.md`.

## 0.12.0

- `gw emit-c FILE [-o PATH]` emits generated C for cross-compilation including ARM64.
- `gw fuzz FILE [N]` deterministic parse mutations, program never executed.
- Static package index schema: `docs/registry.json`.

## 1.3.0

- Public package registry: `gw pkg search [QUERY]` and
  `gw pkg add NAME` resolve from the static index at
  https://gwejhlabs.github.io/gwejh-code/registry.json
  (`GW_REGISTRY` overrides with a URL or local file). The index
  carries a SHA-256 package hash; a mismatch at install is refused
  and rolled back. First package: `gwejh-math`.
  Git sources may name a subdirectory: `git+URL#rev:subdir`.
- `gw build FILE --target aarch64` builds a static AArch64 Linux
  binary in one command when a toolchain is available (zig via
  `GW_ZIG`/PATH/cache, `GW_AARCH64_CC`, or aarch64 musl/gnu gcc).
  Nothing is downloaded implicitly. Verified running under
  qemu-aarch64. Extern/FFI is not supported for this target yet.
- Basic VS Code extension in `editors/vscode/`: syntax, snippets,
  check/format/run commands. `gw lsp` provides the language server;
  a bundled language client is not included yet.

## 1.3.0 (Indonesia)

- Registry paket publik: `gw pkg search [QUERY]` dan
  `gw pkg add NAMA` mengambil dari indeks statis
  https://gwejhlabs.github.io/gwejh-code/registry.json
  (`GW_REGISTRY` mengganti dengan URL atau file lokal). Indeks
  membawa hash SHA-256 paket; ketidakcocokan saat install ditolak
  dan dibatalkan. Paket pertama: `gwejh-math`.
  Sumber git boleh menunjuk subfolder: `git+URL#rev:subfolder`.
- `gw build FILE --target aarch64` membuat binary Linux AArch64
  statis satu perintah bila toolchain tersedia (zig via
  `GW_ZIG`/PATH/cache, `GW_AARCH64_CC`, atau gcc aarch64 musl/gnu).
  Tidak ada unduhan diam-diam. Terverifikasi jalan di qemu-aarch64.
  Extern/FFI belum didukung target ini.
- Extension VS Code dasar di `editors/vscode/`: sintaks, snippet,
  perintah check/format/run. `gw lsp` adalah server bahasanya;
  klien bahasa terbundel belum disertakan.

## 1.3.0 highlights

Regex is much faster (required-byte prefilter, epsilon-closure table,
ASCII class bitmaps) while staying a backtracking-free Pike VM.
Array `append`, string `join`, and array `sum` are optimized. The
VS Code extension bundles an LSP client, and aarch64 FFI links named
libraries (`libm` works with the static musl toolchain).
Versioning now increments the last number: 1.3.0, 1.3.1, ..., 1.3.9,
1.4.0, ..., 1.9.9, 2.0.0.

Sorotan 1.3.0: regex jauh lebih cepat dan tetap tanpa backtracking,
`append`/`join`/`sum` dioptimasi, extension VS Code membawa klien
LSP terbundel, FFI aarch64 menautkan library bernama, dan penomoran
versi naik angka terakhir.

## Repository languages / Bahasa di repositori

The compiler is written in Rust (`src/`), the runtime it links into
every program is C (`runtime/gw.c`), and programs and examples are
written in Gwejh Code (`.gw` files). Python files under
`benchmark/` and `tools/` are only measurement helpers, not part of
the language implementation, so `.gitattributes` marks them vendored
for GitHub Linguist; the C runtime stays counted honestly. GitHub
does not know the `.gw` language yet, so it is missing from the
Languages bar until Linguist accepts it.

Compiler ditulis dengan Rust (`src/`), runtime yang ditautkan ke
setiap program adalah C (`runtime/gw.c`), dan program serta contoh
ditulis dengan Gwejh Code (file `.gw`). File Python di `benchmark/`
dan `tools/` hanya alat bantu pengukuran, bukan bagian implementasi
bahasa, jadi `.gitattributes` menandainya vendored untuk GitHub
Linguist; runtime C tetap dihitung apa adanya. GitHub belum mengenal
bahasa `.gw`, jadi bahasa ini belum muncul di bilah Languages sampai
Linguist menerimanya.


## 1.3.1

Dua hal berubah di rilis ini.

Pertama, compiler mulai menulis dirinya sendiri. `selfhost/lexer.gw`
adalah lexer Gwejh Code yang ditulis dalam Gwejh Code: ia membaca berkas
`.gw` dan mencetak tokennya satu per baris. `selfhost/cek.sh` memeriksa
keluarannya terhadap fixture dan menjalankannya atas dirinya sendiri.
Parser dan pemeriksa tipe masih di Rust; lexer ini langkah pertama, bukan
klaim selesai.

Kedua, dua idiom loop yang paling sering dipakai sekarang punya jalur
cepat di header runtime. `s += potongan` dan `xs = append(xs, n)` tidak
lagi memanggil fungsi runtime bila buffer-nya masih punya ruang. Di mesin
pengembangan kami, menyambung 200.000 potongan teks pada build
`--release` turun ke sekitar 10 ms, setara `strings.Builder` Go pada
pola yang sama; append 2.000.000 int sekitar 70-110 ms melawan sekitar
150 ms Go. Angka ini dari satu mesin dan satu pola, bukan janji untuk
semua program.

## 1.3.1 (English)

Two things changed. The compiler started writing itself:
`selfhost/lexer.gw` is a Gwejh Code lexer written in Gwejh Code, checked
against a fixture and run over its own source by `selfhost/cek.sh`. The
parser and type checker are still Rust. And the two common loop idioms,
`s += piece` and `xs = append(xs, n)`, now extend their buffer inline
when it has spare capacity instead of calling into the runtime.
