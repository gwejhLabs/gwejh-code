# Komponen pihak ketiga

[English](README.md) · Bahasa Indonesia

Arsip sumber di sini tidak dimodifikasi. `tools/native.sh` memeriksa
`SHA256SUMS`, mengekstrak dan membangun keduanya di direktori build Cargo.
Tidak ada unduhan saat `cargo build --offline`.

- [TinyCC 0.9.27, snapshot 62c30a4a](https://deb.debian.org/debian/pool/main/t/tcc/tcc_0.9.27+git20200814.62c30a4a.orig.tar.bz2),
  `tcc.tar.bz2`, terutama LGPL-2.1-or-later. Lihat `TinyCC.COPYING` dan
  pemberitahuan dalam masing-masing berkas. `gw` ditautkan dengan `libtcc.a`;
  executable aplikasi **tidak** ditautkan dengan `libtcc` atau `libtcc1.a`.
- [musl 1.2.6](https://deb.debian.org/debian/pool/main/m/musl/musl_1.2.6.orig.tar.gz),
  `musl.tar.gz`, MIT dengan rincian di `musl.COPYRIGHT`. Bagian yang
  dibutuhkan oleh runtime masuk ke executable aplikasi. Sertakan pemberitahuan
  musl saat mendistribusikan hasilnya.

`gw --licenses` menampilkan teks lisensi tersebut. Untuk distribusi compiler,
sertakan juga sumber, pemberitahuan, dan petunjuk untuk membangun ulang atau
menautkan ulang dengan libtcc hasil modifikasi sesuai ketentuan LGPL 2.1 §6.
Untuk menautkan ulang: ganti arsip `tcc.tar.bz2` tanpa menambah direktori induk,
jalankan `sha256sum musl.tar.gz tcc.tar.bz2 > SHA256SUMS` di direktori ini,
lalu `make portable` dari akar proyek dengan target Rust musl tersedia.
Periksa pula lisensi toolchain yang dipakai sebelum distribusi publik.
