# Third-party components

English · [Bahasa Indonesia](README.id.md)

The source archives here are unmodified. `tools/native.sh` verifies
`SHA256SUMS`, then extracts and builds both in the Cargo build
directory. Nothing is downloaded during `cargo build --offline`.

- [TinyCC 0.9.27, snapshot 62c30a4a](https://deb.debian.org/debian/pool/main/t/tcc/tcc_0.9.27+git20200814.62c30a4a.orig.tar.bz2),
  `tcc.tar.bz2`, mostly LGPL-2.1-or-later. See `TinyCC.COPYING` and
  the notices in the individual files. `gw` links `libtcc.a`; app
  executables are **not** linked against `libtcc` or `libtcc1.a`.
- [musl 1.2.6](https://deb.debian.org/debian/pool/main/m/musl/musl_1.2.6.orig.tar.gz),
  `musl.tar.gz`, MIT with details in `musl.COPYRIGHT`. The parts the
  runtime needs go into app executables. Include the musl notice when
  distributing the result.

The same archives also build the `gwc-payload/` for the
self-hosted `gwc`: `selfhost/payload-build.sh` verifies
the sums, builds musl and a static TinyCC offline, applies
one documented patch to the extracted TinyCC (a
`__data_start` linker symbol in `tccelf.c`; the archive
itself stays unmodified), and assembles the payload with
the licence texts and the unmodified archives inside it,
so a distributed payload carries its sources. The payload
directory is used as a companion beside the `gwc`
executable (or at `$GW_GWC_PAYLOAD`), and
`selfhost/payload-embed.sh` also archives it into the
`gwc` file itself (appended after the ELF with a SHA-256
footer, as `seed-build.sh --payload` produces), so the
single embedded `gwc` carries its licences and sources
and needs no system cc for `build`/`run`.

`gw --licenses` prints those licence texts. When distributing the
compiler, also include the sources, the notices, and instructions to
rebuild or relink with a modified libtcc as LGPL 2.1 §6 requires. To
relink: replace the `tcc.tar.bz2` archive without adding a parent
directory, run `sha256sum musl.tar.gz tcc.tar.bz2 > SHA256SUMS` in
this directory, then `make portable` from the project root with the
Rust musl target available. Also check the licences of the toolchain
used before public distribution.
