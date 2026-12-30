# Proyek catatan

[English](README.md) · Bahasa Indonesia

Contoh proyek kecil multi-berkas: aplikasi catatan baris perintah
yang datanya tersimpan sebagai JSON.

| Berkas | Isi |
| --- | --- |
| `main.gw` | titik masuk, membaca argumen perintah |
| `notes.gw` | modul: record `Catatan`, muat/simpan JSON, tambah/cari/selesai/hapus |
| `notes_test.gw` | tes modulnya, dijalankan dengan `gw test` |

Jalankan dari folder akar Gwejh Code:

```sh
./gw run examples/notes-project/main.gw -- tambah beli kopi
./gw run examples/notes-project/main.gw -- tambah belajar Gwejh Code
./gw run examples/notes-project/main.gw -- list
./gw run examples/notes-project/main.gw -- cari kopi
./gw run examples/notes-project/main.gw -- selesai 1
./gw run examples/notes-project/main.gw -- hapus 2
./gw test examples/notes-project/notes_test.gw
```

Data tersimpan di `catatan.json` pada folder saat ini (tulis atomik,
mode `0600`). Ganti lokasinya lewat variabel lingkungan `CATATAN_DB`,
misalnya `CATATAN_DB=/tmp/catatan.json ./gw run ...`.

Bangun jadi satu executable:

```sh
./gw build examples/notes-project/main.gw -o catatan
./catatan list
```

Penjelasan langkah demi langkahnya ada di `TUTORIAL.id.md` bab terakhir.
