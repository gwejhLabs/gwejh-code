# Benchmark kecil Gwejh Code

[English](README.md) · Bahasa Indonesia

Jalankan dari akar proyek dengan Python 3.9+. Tanpa `--tiktoken`, skrip hanya
memakai pustaka standar Python dan tidak mengunduh data.

```sh
python3 benchmark/bench.py                         # ukuran fungsi ringkas
python3 benchmark/bench.py --check                 # Gwejh Code + kedua varian Python
python3 benchmark/bench.py --check all             # juga Go 1.21+
python3 benchmark/bench.py --baseline --check all  # uji fungsi versi awal
python3 benchmark/bench.py --tiktoken              # opsional, izinkan unduhan kosakata
python3 benchmark/bench.py --baseline --tiktoken   # hitung kembali versi awal
python3 -B -m unittest discover -s benchmark -v    # tes offline harness benchmark
```

`--check` memakai `./target/release/gw run` atau `./gw run` jika hanya ada
paket siap pakai. Pilih `--check gw`, `--check py`, atau `--check go` untuk
satu bahasa. Setiap fungsi dijalankan dengan argumen dan hasil acuan di
`bench.py` (18 kasus per varian). Kode keluar harus nol dan stdout harus
sama persis. Ini bukan pemeriksaan statis anotasi Python.

## 1. Panjang kode referensi

`--baseline` memilih sumber awal **untuk semua bahasa**. Profil bawaan
**ringkas** memakai kontrak dan kasus yang sama. Gwejh Code memakai inferensi
tipe hasil, ternari, `sum` berfilter dan `cumsum`. Python juga memakai
ternari dan `itertools.accumulate`; Go memakai `max` untuk menjumlahkan
mutasi positif. Solusi yang sudah ringkas dipakai kembali. Pada `puncak`,
`cumsum` mengalokasikan larik, sedangkan `accumulate` menghasilkan nilai
lewat iterator. Ukuran kode bukan ukuran waktu atau memori.

Setiap fungsi dihitung terpisah, termasuk tanda tangan, indentasi, satu LF
akhir dan **impor yang diperlukan fungsi**. Pembungkus tes, `package`, impor
`fmt` untuk mencetak hasil tes, serta pemanggil tidak dihitung. `py` menghapus
hanya anotasi dari `py_typed`. Go memakai tab sesuai `gofmt`; lainnya empat spasi.

Tanpa `--tiktoken`, tabel menunjukkan byte UTF-8 dan **perkiraan kasar**
⌈byte/4⌉ per fungsi. Rumus ini bahkan membalik urutan Gwejh Code dan `py`
pada profil ringkas. Jangan pakai untuk menyimpulkan penghematan token.
`--tiktoken` perlu paket `tiktoken` terpasang dan dapat mengunduh kosakata
resmi jika belum ada di cache. Berikut total lima fungsi (`encode_ordinary`,
`tiktoken` 0.14.0):

| Profil | Encoding | Gwejh Code | `py` | `py_typed` | Go |
| --- | --- | ---: | ---: | ---: | ---: |
| Awal | `o200k_base` | 206 | 143 | 177 | 200 |
| Ringkas | `o200k_base` | 121 | 116 | 150 | 194 |
| Awal | `cl100k_base` | 213 | 149 | 183 | 205 |
| Ringkas | `cl100k_base` | 125 | 119 | 153 | 199 |

Pada contoh ringkas ini, Gwejh Code lebih pendek dari Python beranotasi dan
Go, tetapi lebih panjang dari Python tanpa anotasi. Jika `accumulate` sudah
diimpor, menghilangkan `from itertools import accumulate` beserta baris
kosong mengurangi kedua kolom Python ringkas sebesar 5 token di tiap encoding.
Hasil ini tidak mewakili seluruh bahasa atau biaya tugas AI.

## 2. Tugas AI sampai lulus

`trial.py` menjalankan protokol ini secara offline. Ia **tidak** menghubungi
API: prompt dikirim ke model secara manual, jawabannya ditempel,
ditinjau, lalu diserahkan ke runner. Runner mengeksekusi kode, jadi
**bukan sandbox** — jalankan hanya kode tepercaya.

```sh
python3 benchmark/trial.py plan > plan.tsv          # urutan tugas-bahasa berimbang
python3 benchmark/trial.py prompt puncak gw --guide mini > soal.txt
# ... kirim soal.txt ke model, simpan jawaban sebagai jawaban.gw, lalu tinjau ...
python3 benchmark/trial.py submit puncak jawaban.gw --reviewed \
  --log runs.jsonl --attempt 1 --model NAMA --tokens 230 24 --model-seconds 1.4
python3 benchmark/usage.py --plan plan.tsv runs.jsonl
```

- Delapan tugas di `tasks.json` masing-masing punya sepuluh kasus tersembunyi
  yang tidak ikut ke prompt. Semua angka bulat dan larik tidak kosong; kedua
  bahasa memakai kontrak yang sama. `plan` menyusun urutan acak yang
  menyeimbangkan bahasa mana yang lebih dulu, dan menukarnya tiap ulangan.
- `--guide mini` (bawaan) hanya menambahkan petunjuk sintaks Gwejh Code versi
  pendek. `full` memakai petunjuk lengkap, `none` tidak menambahkan apa pun.
  Petunjuk yang sama juga tercatat di log agar konfigurasi tidak tercampur.
- Samakan model, setelan, akses dokumentasi, mesin dan batas percobaan
  (bawaan tiga). Jika gagal, runner mencetak diagnostik ringkas satu baris;
  kirim ulang itu saja bersama kode sampai lulus atau batas tercapai.
- Catat **total = Σ(input_tokens + output_tokens)** dari `usage` API semua
  panggilan, termasuk konteks, dokumentasi, pesan galat dan revisi yang
  dikirim ulang. `--tokens` dan `--model-seconds` wajib; runner menolak angka
  nol, negatif, atau tanpa `usage`. Periksa definisi penyedia agar token cache
  atau penalaran tidak dihitung ganda.
- Bila provider gagal atau `usage` tidak ada, tandai sesi itu alih-alih
  mengarang angka: `trial.py interrupt TUGAS gw api_error --log runs.jsonl`.
  Sesi terputus **tidak** dihitung sebagai kode gagal maupun lulus, dan
  biayanya dilaporkan terpisah.
- Laporkan persentase gagal pertama dan lulus akhir terhadap sesi yang
  selesai. Bandingkan median token dan waktu sampai lulus hanya untuk pasangan
  yang lulus; tampilkan juga konsumsi sesi gagal, jangan anggap nol atau lulus.

### Merangkum pemakaian API

`python3 benchmark/usage.py runs.jsonl` membaca log yang ditulis `trial.py`.
Skrip ini tidak menghubungi API, meminta kunci, atau menaksir penggunaan dari
panjang teks. Satu baris per percobaan, urut sesuai waktu. Contoh **data
ilustrasi, bukan hasil eksperimen**:

```jsonl
{"lang":"gw","task":"sisa","trial":"1","input_tokens":230,"output_tokens":24,"seconds":1.4,"passed":false}
{"lang":"gw","task":"sisa","trial":"1","input_tokens":275,"output_tokens":25,"seconds":1.6,"passed":true}
{"lang":"py","task":"sisa","trial":"1","input_tokens":235,"output_tokens":30,"seconds":2.8,"passed":true}
```

`seconds` adalah durasi percobaan itu saja, termasuk waktu sampai tes selesai,
bukan waktu kumulatif. Jika satu percobaan melibatkan beberapa panggilan model,
jumlahkan pemakaiannya sebelum mencatat baris. Biaya awal termasuk petunjuk
bahasa: `./gw guide` berukuran 182 token `o200k_base`, `./gw guide --mini`
88 token. Jika petunjuk dikirim lagi di setiap revisi, gunakan jumlah input
aktual dari API. Jangan mencatat isi prompt atau kunci API. Sesi diidentifikasi
oleh `lang,task,trial`. Gunakan log terpisah untuk tiap model dan konfigurasi;
runner menolak mencampurnya.

Untuk hasil eksperimen lama, `usage.py --raw raw.json` membaca daftar
`attempts` dan memisahkan galat API serta `usage` yang hilang dari tingkat
kelulusan kode.

## 3. Kecepatan runtime lawan bahasa lain

`perf.py` menjalankan enam beban kerja yang sama di Gwejh Code, Go,
Python, Node, Rust, dan PHP (Blood juga, bila terpasang). Setiap versi ditulis idiomatik di bahasanya
(Go memakai `strings.Builder` untuk concat, Python memakai `join`,
pola regex dikompilasi sekali di bahasa yang punya objek regex) dan
mencetak checksum yang sama; harness menolak membandingkan bila
checksum berbeda. Waktu adalah median jalan proses utuh, termasuk
startup, sesudah satu kali pemanasan; program yang lebih lambat dari
`--timeout` detik pada satu jalan dilaporkan DNF, tidak diulang.
Harness mengukur compiler Gwejh yang ditemukannya
(`target/release/gw`, `./gw`, `./gwc`, atau `$GW_BIN`) dalam build
bawaan dan `--release`, dan juga mencetak ukuran executable serta
peak RSS program yang sama.

```sh
python3 benchmark/perf.py            # median 7 kali jalan
python3 benchmark/perf.py --runs 15 --timeout 20
GW_BIN=./gwc python3 benchmark/perf.py --runs 15 --timeout 20
```

Terakhir diukur: 2.0.4 pada 2027-01-01, median 15 kali jalan proses
utuh termasuk startup, milidetik, di VPS lab bersama yang sedang
berbeban (load average sekitar 3-4, benchmark nice 19 di core 0-6),
checksum keluaran diverifikasi sama. Lebih kecil lebih baik; tanda -
berarti tidak diukur pada beban itu, dan DNF berarti program tidak
selesai dalam timeout 20 detik per jalan. Toolchain: Go 1.22.2,
Python 3.12.3, Node 18.19.1, rustc 1.97.1 `-O`, PHP 8.3.6 CLI.
Blood tidak terpasang di mesin lab, jadi dilewati. Dua compiler
Gwejh Code ditampilkan: `gw --release` adalah build release
compiler Rust, dan `gwc --release` adalah compiler self-hosted dari
seed, diukur pada jalan harness kedua beberapa menit sesudahnya di
mesin yang sama; kolom lain dari jalan pertama.

| Beban | gw --release | gwc --release | Go | Python | Node | Rust | PHP |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| fib(32) rekursif | 15,8 | 159,3 | 36,5 | 762,0 | 358,8 | 16,8 | 272,4 |
| append 500rb int + sum | 14,0 | DNF | 68,6 | 163,4 | 458,0 | 11,3 | 47,7 |
| concat 100rb x 10 char | 7,7 | DNF | 18,1 | 58,4 | 330,4 | 5,4 | 33,4 |
| regex find-all 63 KB x 30 | 59,2 | DNF | 412,0 | 284,0 | 359,9 | - | 69,2 |
| map 100rb insert + lookup | 65,4 | 276,9 | 140,1 | 220,3 | 486,1 | 119,4 | 72,9 |
| startup (print 1) | 0,8 | 2,0 | 6,3 | 61,7 | 290,1 | 2,2 | 25,8 |

Membaca pengukuran 2.0.4 apa adanya:

- `gw --release` tercepat pada fib, regex, map, dan startup. Rust
  lebih cepat pada append (11,3 vs 14,0) dan concat (5,4 vs 7,7),
  jadi tidak ada klaim tercepat di semua beban.
- PHP 8.3 CLI menempel dekat pada regex (69,2) dan map (72,9) dan
  mengalahkan Go pada append, concat, regex, dan map; ia kalah dari
  Go pada fib dan startup.
- Keluaran `gwc` self-hosted belum setara performanya: fib sekitar
  10x lebih lambat dari `gw`, map sekitar 4x, dan append, concat,
  serta regex DNF lewat 20 detik. Append saja pada 50rb int memakan
  18,2 detik pada satu cek, konsisten dengan perilaku kuadratik
  salin-saat-append/concat di runtime hasil emit. Startup (2,0)
  baik. Menutup celah ini pekerjaan emitter, bukan hasil bahasa:
  sumber yang sama lewat `gw` menjalankan beban append dalam
  14,0 ms.

Ukuran executable program yang sama, KiB (Go dan Rust sebagaimana
dihasilkan `go build` dan `rustc -O`, tanpa strip; kolom interpreter
tidak punya binary mandiri):

| Beban | gw --release | gwc --release | Go | Rust |
| --- | ---: | ---: | ---: | ---: |
| fib | 53,8 | 39,0 | 1849,4 | 4252,2 |
| append | 49,8 | 39,2 | 1849,5 | 4253,3 |
| concat | 49,8 | 40,3 | 1853,9 | 4252,6 |
| regex | 69,8 | 89,4 | 2217,5 | - |
| map | 57,8 | 43,0 | 1853,8 | 4277,6 |
| startup | 49,8 | 38,5 | 1849,5 | 4251,7 |

Peak RSS program yang sama, MiB, median 3 kali jalan (GNU time):

| Beban | gw --release | gwc --release | Go | Python | Node | Rust | PHP |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| fib | 0,2 | 0,2 | 1,5 | 10,0 | 50,6 | 2,0 | 15,7 |
| append | 5,1 | - | 16,0 | 29,2 | 69,0 | 5,9 | 24,3 |
| concat | 2,2 | - | 6,0 | 11,9 | 54,3 | 3,0 | 16,6 |
| regex | 21,1 | - | 7,0 | 11,1 | 52,7 | - | 16,6 |
| map | 18,1 | 36,4 | 9,9 | 22,4 | 63,5 | 9,9 | 22,9 |
| startup | 0,2 | 0,2 | 1,6 | 10,0 | 47,3 | 2,0 | 15,7 |

Jadi binary `gw` jauh terkecil di sini dan RSS-nya terendah pada
fib, append, concat, dan startup, tetapi regex (21,1 MiB) dan map
(18,1 MiB) memakai memori lebih banyak dari Go atau Rust pada beban
yang sama.

Historis, digantikan pengukuran 2.0.4 di atas dan disimpan hanya
sebagai riwayat; jangan dikutip sebagai keadaan saat ini: 1.7.2,
build `--release`, median 15 kali jalan proses utuh termasuk
startup, milidetik, di VPS lab bersama yang sedang berbeban. PHP dan
Blood waktu itu tidak terpasang.

| Beban | gw --release | Go | Python | Node | Rust |
| --- | ---: | ---: | ---: | ---: | ---: |
| fib(32) rekursif | 13,4 | 34,9 | 750,7 | 354,3 | 13,4 |
| append 500rb int + sum | 8,9 | 36,1 | 134,9 | 337,7 | 10,1 |
| concat 100rb x 10 char | 4,8 | 20,9 | 54,5 | 281,3 | 6,0 |
| regex find-all 63 KB x 30 | 53,4 | 358,2 | 209,2 | 334,5 | - |
| map 100rb insert + lookup | 56,4 | 125,1 | 219,0 | 411,1 | 147,9 |

Pada pengukuran 1.7.2 itu, `gw --release` lebih cepat dari Go, Python,
dan Node di kelima beban, seri dengan Rust di fib(32), dan lebih cepat
dari Rust pada append, concat, dan operasi map. Itu hanya
menggambarkan pengukuran 1.7.2.

Juga historis, digantikan kedua pengukuran di atas dan disimpan hanya
sebagai riwayat; jangan dikutip sebagai keadaan saat ini: hasil 1.5.3
di mesin lab (Xeon E5-2687W v4, Go 1.22, Python 3.12,
Node 18, rustc 1.97 `-O`, median 9 kali jalan, milidetik):

| Beban | gw | gw --release | Go | Python | Node | Rust |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| fib(32) rekursif | 197 | 131 | 34 | 865 | 380 | 21 |
| append 500rb int + sum | 74 | 31 | 78 | 146 | 308 | 7 |
| concat 100rb x 10 char | 22 | 7 | 16 | 42 | 281 | 5 |
| regex find-all 63 KB x 30 | 244 | 182 | 338 | 215 | 388 | - |
| map 100rb insert + lookup | 195 | 154 | 192 | 288 | 527 | 121 |

Membaca tabel historis 1.5.3 apa adanya saat itu:

- Build `--release` mengalahkan Go di append, concat, dan regex,
  kurang lebih seri di map, dan kalah jauh di fib rekursif
  (sekitar 4x Go, 6x Rust). Panggilan fungsi masih membayar cek
  kedalaman rekursi dan codegen tanpa optimasi agresif.
- Build bawaan TinyCC mengalahkan Python di semua beban dan Go di
  regex; sisanya di belakang Go.
- Angka Node di mesin ini didominasi startup sekitar 0,4 detik,
  jadi kolom Node lebih menunjukkan biaya start daripada kecepatan
  bebannya.
- Rust tidak punya regex di std, jadi kolom regex-nya kosong
  daripada mengarang matcher tangan. PHP dan Blood tidak terpasang
  di mesin lab, jadi tidak diukur di kedua pengukuran.
- Mesin lab dipakai bersama; angka absolut bergeser antarjalan.
  Jalankan ulang di mesinmu sebelum mengutipnya.
