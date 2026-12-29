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
