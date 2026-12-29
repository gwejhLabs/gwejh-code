# Proyek catatan

Contoh proyek kecil multi-berkas: aplikasi catatan baris perintah
yang datanya tersimpan sebagai JSON.

| Berkas | Isi |
| --- | --- |
| `main.gw` | titik masuk, membaca argumen perintah |
| `catatan.gw` | modul: record `Catatan`, muat/simpan JSON, tambah/cari/selesai/hapus |
| `catatan_test.gw` | tes modulnya, dijalankan dengan `gw test` |

Jalankan dari folder akar Gwejh Code:

```sh
./gw run examples/proyek-catatan/main.gw -- tambah beli kopi
./gw run examples/proyek-catatan/main.gw -- tambah belajar Gwejh Code
./gw run examples/proyek-catatan/main.gw -- list
./gw run examples/proyek-catatan/main.gw -- cari kopi
./gw run examples/proyek-catatan/main.gw -- selesai 1
./gw run examples/proyek-catatan/main.gw -- hapus 2
./gw test examples/proyek-catatan/catatan_test.gw
```

Data tersimpan di `catatan.json` pada folder saat ini (tulis atomik,
mode `0600`). Ganti lokasinya lewat variabel lingkungan `CATATAN_DB`,
misalnya `CATATAN_DB=/tmp/catatan.json ./gw run ...`.

Bangun jadi satu executable:

```sh
./gw build examples/proyek-catatan/main.gw -o catatan
./catatan list
```

Penjelasan langkah demi langkahnya ada di `TUTORIAL.md` bab terakhir.
