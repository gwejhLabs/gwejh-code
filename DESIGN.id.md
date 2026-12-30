# Keputusan desain

[English](DESIGN.md) · Bahasa Indonesia

## Generics — belum ditambahkan

Penilaian prototipe (0.11): generics buatan pengguna butuh parameter
tipe di parser, substitusi di checker, dan monomorfisasi di emitter.
Itu tiga konsep baru untuk tiap pembaca dan model AI, sedangkan kasus
umum sudah ditutup array homogen `[T]`, map, optional `T?`, result
`T!`, dan record bermethod. Keputusan: jangan tambah generics sampai
ada program nyata di repo ini yang terbukti dirugikan ketiadaannya.

## Async — tugas kooperatif

Arena memang satu thread. `std:task` memberi antrean kooperatif dan
event loop (`fd_poll`) menutup tunggu I/O tanpa thread, race, atau
fungsi berwarna. Keputusan: tanpa sintaks async/await; paralelisme
masa depan berbasis proses atau worker terisolasi, bukan thread
berbagi arena.

## Ownership — move pasti, borrow satu statement

Checker ownership melacak variabel yang pasti moved dan yang
mungkin moved. Pemakaian biasa hanya error pada move yang pasti,
jadi variabel yang di-move di satu cabang tetap bisa dipakai
sesudah cabang; himpunan mungkin ada supaya loop menolak move yang
akan terlihat iterasi berikutnya. `borrow xs` adalah bacaan
terperiksa selama satu statement, bukan lifetime atau tipe
referensi: nilai pinjamannya nilai biasa, dan hanya move atau
assignment `xs` dalam statement yang sama yang konflik. Lifetime
penuh tidak ditambahkan; itu butuh tipe referensi di signature,
record, dan closure untuk keuntungan yang belum dibutuhkan program
mana pun. Tinjau lagi bila ada program nyata yang perlu membagikan
tampilan nilai yang terus ia ubah.

## Layout Wasm — slot tetap dan handle map

Backend Wasm memberi tiap field record satu slot 8 byte di linear
memory, apa pun tipenya, jadi offset field tidak bergantung pada
aturan alignment dan record cukup berupa pointer. Map
`{str: int}` adalah sel handle yang menunjuk tabel entri yang
bisa tumbuh; pertumbuhan menulis ulang selnya, jadi semua alias
melihat tabel baru, sama seperti map native yang berbagi
referensi. Alokasi memakai bump pointer yang menumbuhkan memori
saat perlu dan tidak pernah membebaskan: subset ini untuk modul
kecil, dan kolektor berarti runtime kedua yang harus dijaga
benar. Bool tercetak 1/0 lewat import host, bukan memformat teks
di dalam modul.

## Import checker self-hosting

Checker subset memuat import sendiri, dalam Gwejh Code: loader
rekursif kecil menormalkan tiap path secara leksikal (absolut, lalu
`path_clean`), menyimpan stack untuk deteksi siklus dan daftar
selesai supaya berkas yang tercapai dua kali dimuat sekali, dan
menambahkan modul post-order supaya const impor dikenal sebelum
const pengimpor diinferensi. Deteksi siklus bersifat leksikal,
jadi dua symlink ke satu berkas terlihat seperti dua berkas; itu
diterima untuk subset yang tugasnya setuju dengan `gw check` pada
kasus di `selfhost/check.sh`, bukan menggantikannya. Menolak siklus
padahal loader Rust menerimanya disengaja: siklus di subset belajar
adalah kesalahan yang layak disebut, dan pesannya menyebut
siklusnya. Import `std:`/`pkg:` ditolak menyebut nama, bukan
dilewati diam-diam, karena checker yang meluluskan yang tidak
dibacanya lebih buruk daripada yang menolak.

## Pertumbuhan stdlib — ditulis dalam Gwejh Code, terbatas secara bawaan

Modul `std:` baru (1.5.2: routing HTTP, parameter SQL terikat,
tabel/menu terminal, `std:uuid`, `std:base32`, `std:jsonpath`)
ditulis dalam Gwejh Code sendiri di dalam compiler, di atas
builtin inti dan FFI yang sudah ada. Tidak ada permukaan runtime
baru: routing memakai TCP, binding SQL memakai FFI sqlite3, UUID
memakai `rand_bytes`. Setiap helper yang menyentuh masukan tak
tepercaya punya batas keras (target request, header, body,
parameter SQL, ukuran tabel, panjang path) dan menolak masukan
kebesaran, bukan memotongnya menjadi request lain. Fitur yang
sudah ada sebagai builtin inti (regex, SHA/HMAC) tidak mendapat
modul `std:` duplikat. UI terminal tetap terminal saja; toolkit
GUI adalah keputusan terpisah, bukan tambahan stdlib.
