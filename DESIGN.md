# Design decisions / Keputusan desain

## Generics — not added yet / belum ditambahkan

Prototype assessment (0.11): user-defined generics would need type
parameters in the parser, substitution in the checker, and
monomorphization in the emitter. That is three new concepts for every
reader and every AI model, while the common cases are already covered
by homogeneous arrays `[T]`, maps, optionals `T?`, results `T!`, and
records with methods. Decision: do not add generics until a real
program in this repo is measurably hurt by their absence. Revisit with
a concrete failing example, not by imitation of other languages.

Penilaian prototipe (0.11): generics buatan pengguna butuh parameter
tipe di parser, substitusi di checker, dan monomorfisasi di emitter.
Itu tiga konsep baru untuk tiap pembaca dan model AI, sedangkan kasus
umum sudah ditutup array homogen `[T]`, map, optional `T?`, result
`T!`, dan record bermethod. Keputusan: jangan tambah generics sampai
ada program nyata di repo ini yang terbukti dirugikan ketiadaannya.

## Async — cooperative tasks instead / tugas kooperatif

The arena is single-threaded by design. `std:task` provides a
cooperative queue and the event loop (`fd_poll`) covers I/O waiting
without threads, data races, or colored functions. Decision: no
async/await syntax; if a future workload needs parallelism, it will
be process-based (`run_cmd`) or an explicitly isolated worker, never
shared-arena threads.

Arena memang satu thread. `std:task` memberi antrean kooperatif dan
event loop (`fd_poll`) menutup tunggu I/O tanpa thread, race, atau
fungsi berwarna. Keputusan: tanpa sintaks async/await; paralelisme
masa depan berbasis proses atau worker terisolasi, bukan thread
berbagi arena.

## Ownership — definite move, one-statement borrow / move pasti, borrow satu statement

The ownership checker tracks definitely-moved and maybe-moved
variables. A plain use errors only on a definite move, so a
variable moved in one branch stays usable after the branch; the
maybe set exists so loops reject a move a later iteration would
observe. `borrow xs` is a checked read for one statement, not a
lifetime or a reference type: the borrowed value is ordinary, and
only a move or assignment of `xs` in the same statement conflicts.
Full lifetimes were not added; they would need reference types in
signatures, records, and closures for a gain no current program
needs. Revisit if a real program needs to hand out a view of a
value it keeps mutating.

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

## Wasm layout — fixed slots and a map handle / slot tetap dan handle map

The Wasm backend gives every record field one 8-byte slot in
linear memory, whatever its type, so field offsets never depend
on alignment rules and a record is just a pointer. A `{str: int}`
map is a handle cell pointing at a growable entry table; growth
rewrites the cell, so every alias sees the new table, matching
the native shared-by-reference maps. Allocation is a bump pointer
that grows memory on demand and never frees: the subset targets
small modules, and a collector would be a second runtime to keep
correct. Bool prints as 1/0 through the host imports rather than
formatting text inside the module.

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

## Self-hosting checker imports / import checker self-hosting

The checker subset loads imports itself, in Gwejh Code: a small
recursive loader canonicalizes each path lexically (absolute, then
`path_clean`), keeps a stack for cycle detection and a done list so
a file reached twice loads once, and appends modules post-order so
an imported const is known before the importer's const is inferred.
Cycle detection is lexical, so two symlinks to one file look like
two files; that is accepted for a subset whose job is agreeing with
`gw check` on the cases in `selfhost/cek.sh`, not replacing it.
Rejecting cycles while the Rust loader accepts them is deliberate:
a cycle in a teaching subset is a mistake worth naming, and the
message spells the cycle out. `std:`/`pkg:` imports are rejected by
name instead of being silently skipped, because a checker that
passes what it did not read is worse than one that refuses.

Checker subset memuat import sendiri, dalam Gwejh Code: loader
rekursif kecil menormalkan tiap path secara leksikal (absolut, lalu
`path_clean`), menyimpan stack untuk deteksi siklus dan daftar
selesai supaya berkas yang tercapai dua kali dimuat sekali, dan
menambahkan modul post-order supaya const impor dikenal sebelum
const pengimpor diinferensi. Deteksi siklus bersifat leksikal,
jadi dua symlink ke satu berkas terlihat seperti dua berkas; itu
diterima untuk subset yang tugasnya setuju dengan `gw check` pada
kasus di `selfhost/cek.sh`, bukan menggantikannya. Menolak siklus
padahal loader Rust menerimanya disengaja: siklus di subset belajar
adalah kesalahan yang layak disebut, dan pesannya menyebut
siklusnya. Import `std:`/`pkg:` ditolak menyebut nama, bukan
dilewati diam-diam, karena checker yang meluluskan yang tidak
dibacanya lebih buruk daripada yang menolak.

## Stdlib growth — written in Gwejh Code, bounded by default / pertumbuhan stdlib

New `std:` modules (1.5.2: HTTP routing, bound SQL parameters,
terminal tables/menus, `std:uuid`, `std:base32`, `std:jsonpath`)
are written in Gwejh Code itself inside the compiler, on top of
core builtins and the existing FFI. No new runtime surface was
needed: routing reuses TCP, SQL binding reuses the sqlite3 FFI,
UUID reuses `rand_bytes`. Every helper that touches untrusted
input carries a hard cap (request target, headers, body, SQL
parameters, table size, path length) and refuses oversized input
instead of truncating it into a different request. Features that
already exist as core builtins (regex, SHA/HMAC) do not get a
duplicate `std:` module. Terminal UI stays terminal-only; a GUI
toolkit is a separate decision, not a stdlib addition.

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
