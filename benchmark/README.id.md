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
bawaan dan `--release`, dan juga mencetak ukuran executable, waktu
compile, serta peak RSS program yang sama.

```sh
python3 benchmark/perf.py            # median 7 kali jalan
python3 benchmark/perf.py --runs 15 --timeout 20 --compile-runs 5
GW_BIN=./gwc python3 benchmark/perf.py --runs 15 --timeout 20 --compile-runs 5
```

Terakhir diukur: 2.0.8 pada 2027-01-02, median 15 kali jalan
proses utuh termasuk startup, milidetik, di VPS lab bersama yang
sedang berbeban (load average sekitar 1,7-3,6 selama dua jalan
harness, benchmark nice 19 di core 0-6), checksum keluaran
diverifikasi sama. Lebih kecil lebih baik; tanda - berarti tidak
diukur pada beban itu, dan DNF berarti program tidak selesai dalam
timeout 20 detik per jalan. Toolchain: Go 1.22.2, Python 3.12.3,
Node 18.19.1, rustc 1.97.1 `-O`, PHP 8.3.6 CLI. Blood tidak
terpasang di mesin lab, jadi dilewati. Dua compiler Gwejh Code
ditampilkan: `gw --release` adalah build release compiler Rust,
dan `gwc --release` adalah compiler self-hosted dari seed, diukur
pada jalan harness kedua beberapa menit sesudahnya di mesin yang
sama dengan beban agak berbeda; kolom lain dari jalan pertama, jadi
selisih kecil antarjalan (terutama concat) bukan bukti menang.

| Beban | gw --release | gwc --release | Go | Python | Node | Rust | PHP |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| fib(32) rekursif | 12,0 | 46,0 | 24,1 | 733,3 | 293,1 | 14,2 | 235,0 |
| append 500rb int + sum | 8,6 | 15,3 | 32,2 | 141,3 | 336,3 | 9,8 | 47,3 |
| concat 100rb x 10 char | 3,7 | 2,4 | 10,1 | 49,2 | 256,0 | 3,3 | 22,8 |
| regex find-all 63 KB x 30 | 47,9 | 45,8 | 315,6 | 233,0 | 355,3 | - | 59,7 |
| map 100rb insert + lookup | 49,6 | 88,2 | 106,7 | 217,2 | 449,7 | 117,5 | 70,3 |
| startup (print 1) | 0,6 | 0,8 | 2,2 | 44,9 | 243,6 | 2,9 | 25,3 |

Membaca pengukuran 2.0.8 apa adanya:

- `gw --release` tercepat pada fib (12,0; Rust 14,2), append
  (8,6; Rust 9,8), regex (47,9; PHP 59,7), map (49,6; PHP 70,3),
  dan startup (0,6). Rust lebih cepat pada concat (3,3 vs 3,7),
  jadi tidak ada klaim tercepat di semua beban untuk `gw`.
- `gwc --release` self-hosted tidak DNF lagi: append, concat, dan
  regex, yang lewat timeout 20 detik pada pengukuran 2.0.4, kini
  selesai dalam 15,3, 2,4, dan 45,8. Angka concat dan regex-nya
  secara nominal terkecil di tabel, tetapi berasal dari jalan
  kedua dengan beban berbeda, jadi anggap kurang lebih seri dengan
  `gw`/Rust, bukan kemenangan terbukti. Ia masih tertinggal di fib
  (46,0, sekitar 4x `gw --release`, lebih lambat dari Go dan Rust)
  dan map (88,2, lebih lambat dari `gw` dan PHP, lebih cepat dari
  Go dan Rust). Startup (0,8) baik.
- PHP 8.3 CLI kedua pada regex (59,7) dan map (70,3) dan
  mengalahkan Go di keduanya; ia kalah dari Go pada fib, append,
  concat, dan startup.
- Node dan Python paling lambat di kebanyakan baris di sini,
  didominasi startup dan overhead interpreter; regex Python
  (233,0) tetap mengalahkan Go (315,6) dan Node (355,3). Rust
  tidak punya regex di std, jadi sel itu tetap tanda - daripada
  mengarang matcher tangan.

Waktu compile program yang sama, milidetik, median 5 kali rebuild
(sumber divariasikan tiap rebuild agar cache berbasis konten
meleset, build Gwejh dengan `GW_NO_CACHE=1`; cache build pustaka
standar Go tetap hangat seperti pemakaian normal; bahasa
interpreter tidak punya langkah compile, jadi tanpa kolom):

| Beban | gw | gw --release | gwc | gwc --release | Go | Rust |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| fib | 22,3 | 211,2 | 4472,9 | 3851,0 | 417,6 | 182,8 |
| append | 17,0 | 92,5 | 4297,8 | 3844,6 | 449,8 | 240,0 |
| concat | 13,7 | 100,6 | 4421,9 | 3943,0 | 394,8 | 226,3 |
| regex | 21,5 | 126,3 | 4350,4 | 3943,7 | 412,1 | - |
| map | 13,2 | 453,5 | 4260,7 | 3596,1 | 357,9 | 520,5 |
| startup | 16,1 | 58,4 | 4223,0 | 3628,5 | 396,7 | 145,6 |

Waktu compile adalah tempat kolom paling terpisah: build bawaan
`gw` (payload TinyCC) meng-compile program ini dalam 13-22 ms,
jauh tercepat di sini. `gw --release` membayar cc sistem di `-O3`
(58-454 ms): lebih cepat dari Go di lima baris dan Rust di tiga
baris, tetapi lebih lambat dari Go pada map (453,5 vs 357,9) dan
lebih lambat dari Rust pada fib dan startup. `gwc` self-hosted
jauh compiler paling lambat di sini, sekitar 3,6-4,5 detik per
program kecil, kira-kira 200x build bawaan `gw`; itu celah
kecepatan compiler yang diketahui, diukur dengan sumber berubah
tiap rebuild (sumber tak berubah bisa kena cache build).

Ukuran executable program yang sama, KiB (Go dan Rust sebagaimana
dihasilkan `go build` dan `rustc -O`, tanpa strip; kolom
interpreter tidak punya binary mandiri):

| Beban | gw --release | gwc --release | Go | Rust |
| --- | ---: | ---: | ---: | ---: |
| fib | 57,8 | 41,6 | 1849,4 | 4252,3 |
| append | 57,8 | 41,6 | 1849,5 | 4253,3 |
| concat | 57,8 | 45,6 | 1853,9 | 4252,7 |
| regex | 77,8 | 89,6 | 2217,5 | - |
| map | 61,8 | 45,6 | 1853,8 | 4277,7 |
| startup | 53,8 | 37,6 | 1849,5 | 4251,7 |

Peak RSS program yang sama, MiB, median 3 kali jalan (GNU time;
kolom `gwc --release` dari jalan harness kedua):

| Beban | gw --release | gwc --release | Go | Python | Node | Rust | PHP |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| fib | 0,2 | 0,2 | 1,6 | 10,0 | 50,2 | 2,0 | 15,8 |
| append | 5,1 | 7,9 | 15,1 | 29,2 | 68,8 | 5,9 | 24,3 |
| concat | 2,2 | 0,9 | 5,8 | 11,8 | 53,8 | 3,0 | 16,6 |
| regex | 21,1 | 8,5 | 7,1 | 11,1 | 52,1 | - | 16,6 |
| map | 18,1 | 20,5 | 9,9 | 22,3 | 63,0 | 9,9 | 22,8 |
| startup | 0,2 | 0,2 | 1,5 | 10,0 | 46,8 | 2,0 | 15,7 |

Jadi binary Gwejh jauh terkecil di sini (`gwc` terkecil kecuali
regex, di mana 89,6 KiB-nya melebihi 77,8 KiB `gw`), dan RSS `gw`
terendah atau seri pada fib, append, concat, dan startup, tetapi
regex (21,1 MiB) dan map (18,1 MiB) memakai memori lebih banyak
dari Go atau Rust pada beban yang sama; RSS regex `gwc` lebih
rendah (8,5 MiB) dan RSS map-nya lebih tinggi (20,5 MiB).

Historis, digantikan pengukuran 2.0.8 di atas dan disimpan hanya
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
