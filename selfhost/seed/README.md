# Bootstrap seed

This directory holds the official bootstrap seed: the C code
that `gwc` emits for `selfhost/gwc.gw`, checked into the
repository so that a first `gwc` binary can be built with
nothing but a C compiler -- a system `cc`, or, once a
TinyCC/musl payload exists, that payload's TinyCC with no
system compiler at all (see "Building from the seed"). Before the seed, producing that
first binary required the Rust compiler (`gw run
selfhost/emit.gw -- selfhost/gwc.gw`, then `cc`); after it,
Rust is one way to build the full `gw`, not a prerequisite
for building `gwc` from source.

## Files

| File | What it is |
|---|---|
| `gwc-seed.c.gz` | The emitted C for `selfhost/gwc.gw`, gzip-compressed (`gzip -9 -n`, so no stored name or timestamp). |
| `gwc-seed.c.gz.sha256` | SHA-256 of the compressed seed, in `sha256sum` format. |
| `gwc-seed.c.sha256` | SHA-256 of the decompressed C, in `sha256sum` format. |
| `README.md` | This file: provenance, trust model, refresh procedure. |

The two scripts that use it live one directory up:
`selfhost/seed-build.sh` (build `gwc` from the seed) and
`selfhost/update-seed.sh` (refresh the seed).

## Provenance

- Seed C bytes: 10194720
- Seed C SHA-256: `3a21960bc7dcdeb3ad36a9651f7cb3b7f7aa066a64d3b475e43a6b65f3ace2fc`
- Seed gzip bytes: 1574550
- Seed gzip SHA-256: `22bf888f729c6ab6b0b03230443fac7aea2b109c6bc5cfca17cf22cfd41973b0`
- Source commit: `a9dcb617743d1a9ce21ac8d9ccd3885e4bbabc1c`

The seed was produced from the sources at that commit by the
chain the self-hosting proof already used: the Rust `gw` ran
`selfhost/emit.gw` on `selfhost/gwc.gw` (stage 0), `cc`
built that C into a first `gwc`, and that `gwc` emitted
`selfhost/gwc.gw` again. The second emission is the seed,
and it was byte-identical to the first: the seed is a fixed
point, not merely stage-0 output. Later refreshes do not
need the Rust step at all; `update-seed.sh` takes an
existing `gwc` and only falls back to `--from-gw` when no
`gwc` can emit the new sources yet.

At roughly 650 KB compressed (about 4.2 MB of C) the seed is
small enough to keep in git next to the sources it must
match, which is what makes the fixed-point check below run
on every CI build instead of only at release time. The cost
is churn: each refresh replaces a ~650 KB blob, and gzip
output does not delta-compress between versions. Refresh
only when the `.gw` sources actually change the emission;
`seed-build.sh` failing its fixed-point step is the signal.

## Building from the seed

```sh
sh selfhost/seed-build.sh          # writes ./gwc (system cc;
                                   # payload embedded by
                                   # default on Linux x86-64)
make seed                          # same, via the Makefile
sh selfhost/seed-build.sh ./gwc --payload
                                   # force the embed: build the
                                   # payload and embed it into
                                   # ./gwc itself, or fail
sh selfhost/seed-build.sh ./gwc --no-payload
                                   # force the plain ./gwc: no
                                   # embedded payload (make
                                   # seed-plain)
sh selfhost/seed-build.sh ./gwc --no-cc --payload-dir ./gwc-payload --payload
                                   # no system cc: the payload
                                   # TinyCC compiles the seed,
                                   # gwc self-builds through it,
                                   # and that payload is embedded
sh selfhost/seed-build.sh ./gwc --from-gwc ./gwc-release --payload
                                   # same, extracting the payload
                                   # embedded in an existing gwc
make seed-no-cc                    # --no-cc via $(GW_SEED_PAYLOAD)
make seed-no-cc-check              # proof in a cc-free PATH
```

Requirements, system-cc route: `cc` (or `$CC`), `nice`,
`timeout`/`gtimeout` where available (stock macOS has
neither; commands then run under `nice` only, with a
warning), and `sha256sum` or `shasum`. On Linux x86-64
the default embed also builds the payload, which
needs `make`, `tar`, `gzip`, `bzip2`, `timeout`,
`sha256sum`, `find`, `sort`, and `xargs` once; if one is
missing the build names it and produces the plain gwc
instead of failing, and `--no-payload` skips the embed
(and those requirements) outright. `gzip` is optional:
the seed decompresses with `gzip` when present, else
`python3`, else `perl`, and must match the checked-in
SHA-256 either way. No Rust, no Cargo, no `gw` binary, no
network. The script puts failing `gw`/`cargo`/`rustc`/
`rustup` shims first on `PATH` for its whole run, so the
Rust-free property is enforced, not just intended.

Requirements, `--no-cc` route (Linux x86-64, like the
payload): a TinyCC/musl payload directory that verifies
against its `MANIFEST.sha256`, named by `--payload-dir`,
`$GW_SEED_PAYLOAD`, `$GW_GWC_PAYLOAD`, or a companion
`./gwc-payload/` beside the checkout -- or an existing
`gwc` carrying an embedded payload for `--from-gwc` to
extract (`selfhost/payload-extract.sh`, which needs
`python3`). With no `cc` on `PATH` and a discoverable
payload, this route is taken automatically. The payload
TinyCC compiles the seed C with the same flags `gwc` uses
on its payload pathway, the result self-builds through
that payload, and failing `cc`/`gcc`/`clang` shims join
the Rust shims first on `PATH`, so the no-cc property is
enforced the same way. `--payload` then embeds that same
payload instead of building one, archiving with GNU tar +
gzip when present and `python3` otherwise, so a complete
bootstrap plus embed needs no `cc`, `gzip`, or `tar`.
`selfhost/check-seed-no-cc.sh` proves exactly that in a
restricted `PATH` where those tools do not exist. The
honest limit: the first payload still comes from somewhere
-- built once with a system cc from `vendor/`
(`selfhost/payload-build.sh`, which also needs `make` and
tar with gzip/bzip2 once), or extracted from a release
`gwc` that embeds one. No compiler binary is checked into
this repository to shortcut that.

What it proves before installing the output:

1. Both SHA-256 sums match the checked-in files.
2. The bootstrap compiler -- `cc`, or the payload TinyCC
   under `--no-cc` -- builds the seed C into `gwc-seed`.
3. `gwc-seed` checks `selfhost/gwc.gw` and emits it
   byte-identically to the seed C (fixed point; also the
   stale-seed detector).
4. `gwc-seed` builds `selfhost/gwc.gw` itself into the new
   `gwc`, which checks `gwc.gw` and re-emits the seed C
   byte-identically again.
5. The new `gwc` checks, builds, and runs
   `selfhost/fixture.gw`.
6. When the payload is embedded (the Linux x86-64
   default, or `--payload`), a lone copy in an empty
   directory runs and `--static`-builds the fixture
   through the embedded payload with failing cc shims.

## Trust model, honestly

A checked-in generated file is a trust decision, and the
fixed-point check bounds it rather than eliminating it.
What the check proves: the seed C is exactly what the
compiler built from that seed emits for the current
`gwc.gw` sources, so the seed and the sources agree, and a
seed that drifted from the sources (stale, hand-edited,
corrupted) is caught. What it does not prove, on its own:
that the seed contains nothing beyond what the sources
describe. A deliberately self-reproducing modification
would also be a fixed point; that is the classic trusting-
trust problem, and no bootstrap seed removes it by itself.

The mitigations here are the usual ones, and they are
available to anyone: the seed is plain C once decompressed
and can be read or diffed; the `.gw` sources are the
authority and are fully in the tree; and an independent
stage 0 still exists — build `gw` with Rust, run
`selfhost/emit.gw` on `selfhost/gwc.gw`, and compare
against the seed C byte for byte (that is how this seed was
produced, and the two matched). The SHA-256 sums protect
against accidental corruption and against a seed file being
swapped without its sums; they are not signatures and do
not authenticate the committer.

## Remaining dependencies

Retiring Rust from the bootstrap does not retire `cc`, and
this document should not pretend otherwise:

- Building `gwc` needs a C compiler, but not necessarily a
  system one: `seed-build.sh --no-cc` compiles the seed
  with a TinyCC/musl payload's TinyCC and self-builds
  through it, proven with no `cc`/`gzip`/`tar` on `PATH`
  by `selfhost/check-seed-no-cc.sh`. The remaining
  dependency is the first payload: it is built once from
  `vendor/` with a system cc, make, and tar on the
  packager's machine (the default Linux x86-64 seed build
  in cc mode does this and embeds the result, as
  `--payload` forces; the release `gwc-seed` archive
  carries that single embedded `gwc`), or extracted
  from such a `gwc` with `selfhost/payload-extract.sh`.
  After that, bootstrapping and `gwc build`/`run` through
  the embedded payload, a companion `gwc-payload/` beside
  the executable, or `$GW_GWC_PAYLOAD` need no system cc
  and produce static musl executables. The payload route
  is Linux x86-64 only. Without any payload, `gwc`
  build/run fall back to a system cc, `--static` needs a
  static libc or a musl cc, and built programs are
  ordinary dynamic executables unless `--static`
  succeeds.
- Platform reach, honestly: the emitted GC runtime's
  stack/data root scans used to be the Linux-only part
  (`pthread_getattr_np`, `__data_start`/`_end`). They are
  now guarded per platform in the emitter: Linux keeps
  those, macOS uses `pthread_get_stackaddr_np` plus
  `getsectdata` over the writable `__DATA` sections,
  Windows uses `GetCurrentThreadStackLimits` plus the
  writable PE sections of the main image, and other
  platforms fall back to the main-parameter stack address
  with no data-segment scan. `MSG_NOSIGNAL` also gets a
  fallback define where the platform lacks it (macOS).
  Extern declarations reach their symbol through an
  `__asm__` label, and Mach-O prefixes C symbols with an
  underscore, so the label carries it under `__APPLE__`
  (`"_fclose"`) and stays bare elsewhere; a bare label
  alone links on ELF and fails on macOS with undefined
  `fclose`/`fopen`/... , which is what kept the
  `seed-macos` leg red through the 2.1.x runs while the
  portable macOS `gw` (whose Rust emitter declares the
  real name directly) stayed green.
  `selfhost/check-seed-xplat.sh` now extracts every such
  declaration from this seed and fails on any label
  without the paired underscore spelling, on any host.
  What is proven today: the Linux x86-64 seed build end
  to end, and each guarded branch compiled, linked, and
  run by `selfhost/check-seed-xplat.sh`, which extracts
  the GC block verbatim from this seed (simulated with
  stub APIs on a non-matching host, native on a matching
  one). Stages 1-4 of the Windows port
  (`selfhost/WINDOWS.md`) also made the emitted runtime
  itself build and run on Windows, proven cross-linked
  under Wine including this seed re-emitting itself
  byte-identically as `gwc.exe`. What is not proven: any
  real macOS, Windows, or Linux arm64 runner. CI carries
  `seed` (Linux x86-64 and arm64; payload and no-cc steps
  x86-64 only, since the payload is), `seed-macos` (the
  full seed build through the system cc, fixed point and
  fixture included, then the fixture again through the
  built `gwc`), and `seed-windows` (the same full seed
  build natively under Git Bash through the runner's
  MinGW-w64 gcc, producing the plain `gwc.exe`, then the
  fixture and the stock example through that gcc, the PE
  import check, the GC probe, and the POSIX-surface
  inventory). On Windows `seed-build.sh` builds plain
  only: `--payload`/`--no-cc` refuse by name, because
  there is no Windows payload and `gwc.exe` build/run use
  a system cc (see `selfhost/WINDOWS.md` for the payload
  options weighed). The workflow can be dispatched
  manually (`workflow_dispatch`) so those jobs can be
  verified on real runners on demand; until a run is
  green, none of them is claimed. Each seed job uploads
  its plain `gwc`/`gwc.exe` (archive plus SHA-256, seed
  and sums included) as a CI artifact only after its
  proof passes in that job. The release workflow's seed
  matrix publishes `linux-x86_64-gwc-seed` (embedded
  payload), `linux-arm64-gwc-seed`, `macos-arm64-gwc-seed`,
  and `windows-x86_64-gwc-seed` (plain `gwc`/`gwc.exe`,
  system `cc` at build/run time) under the same gate:
  packaging follows the fixed-point proof and fixture
  smoke on that platform's runner, and the release job
  needs every leg, so a failing arm64/macOS/Windows leg
  blocks the release instead of publishing an unverified
  archive -- an archive's presence is the runner
  evidence. The Windows seed leg passed its first green
  run in 2.1.8; the macOS seed leg stays runner-pending,
  not claimed. The Rust build
  remains the stage-0 bootstrap.
- `gwc` is not a drop-in `gw`: checker, emitter, and Wasm
  stages are the selfhost subsets, and the command surface
  differs (`emit`/`emit-wasm`, `check` prints `ok`, no
  `--version`, `eval`, `test`, or `signatures`). Where the
  subsets refuse a program, the Rust `gw` remains the
  authority.

## Refreshing the seed

After changing `selfhost/gwc.gw` or anything it imports:

```sh
sh selfhost/seed-build.sh ./gwc    # may fail: seed is stale
sh selfhost/update-seed.sh ./gwc   # old gwc emits the new seed
sh selfhost/seed-build.sh ./gwc    # prove the new seed
```

One exception: a change to the emitted runtime template
itself (the C header/GC block the emitter prints into
every program) is not a one-step fixed point, because the
old `gwc` emits the new sources under the old template
while the candidate built from that emission re-emits
under the new one. Build that candidate by hand first
(old `gwc` emit, then `cc`), and run `update-seed.sh`
with the candidate; its emission is the fixed point.

If the old `gwc` cannot emit the new sources, use the
stage-0 fallback once: `sh selfhost/update-seed.sh
--from-gw ./gw`. `update-seed.sh` verifies the candidate
fixed point before replacing anything, rewrites both sum
files and the provenance numbers above, and refuses to run
over uncommitted `selfhost/` changes. Commit this directory
as one unit.
