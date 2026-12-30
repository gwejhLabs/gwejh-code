# Notes project

English · [Bahasa Indonesia](README.id.md)

A small multi-file example project: a command-line notes app whose
data is stored as JSON.

| File | Contents |
| --- | --- |
| `main.gw` | entry point, reads the command arguments |
| `notes.gw` | module: the `Note` record, JSON load/save, add/search/done/delete |
| `notes_test.gw` | module tests, run with `gw test` |

Run from the Gwejh Code root folder:

```sh
./gw run examples/notes-project/main.gw -- add buy coffee
./gw run examples/notes-project/main.gw -- add learn Gwejh Code
./gw run examples/notes-project/main.gw -- list
./gw run examples/notes-project/main.gw -- search coffee
./gw run examples/notes-project/main.gw -- done 1
./gw run examples/notes-project/main.gw -- delete 2
./gw test examples/notes-project/notes_test.gw
```

The subcommands are `add`, `list`, `search`, `done`, and `delete`.

Data is stored in `notes.json` in the current folder (atomic write,
mode `0600`). Override the location with the `NOTES_DB` environment
variable, for example `NOTES_DB=/tmp/notes.json ./gw run ...`.

Build it into one executable:

```sh
./gw build examples/notes-project/main.gw -o notes
./notes list
```

The step-by-step explanation is in the last chapter of `TUTORIAL.md`.
