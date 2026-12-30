# Notes project

English · [Bahasa Indonesia](README.id.md)

A small multi-file example project: a command-line notes app whose
data is stored as JSON.

| File | Contents |
| --- | --- |
| `main.gw` | entry point, reads the command arguments |
| `notes.gw` | module: the `Catatan` record, JSON load/save, add/search/done/delete |
| `notes_test.gw` | module tests, run with `gw test` |

Run from the Gwejh Code root folder:

```sh
./gw run examples/notes-project/main.gw -- tambah beli kopi
./gw run examples/notes-project/main.gw -- tambah belajar Gwejh Code
./gw run examples/notes-project/main.gw -- list
./gw run examples/notes-project/main.gw -- cari kopi
./gw run examples/notes-project/main.gw -- selesai 1
./gw run examples/notes-project/main.gw -- hapus 2
./gw test examples/notes-project/notes_test.gw
```

The subcommands (`tambah`, `cari`, `selesai`, `hapus`) are the app's
own command names, kept as written in `main.gw`.

Data is stored in `catatan.json` in the current folder (atomic write,
mode `0600`). Override the location with the `CATATAN_DB` environment
variable, for example `CATATAN_DB=/tmp/catatan.json ./gw run ...`.

Build it into one executable:

```sh
./gw build examples/notes-project/main.gw -o notes
./notes list
```

The step-by-step explanation is in the last chapter of `TUTORIAL.md`.
