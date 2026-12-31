# Bootstrap seed

This directory holds the official bootstrap seed: the C code
that `gwc` emits for `selfhost/gwc.gw`, checked into the
repository so that a first `gwc` binary can be built with
nothing but a C compiler. Before the seed, producing that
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

- Seed C bytes: 4611311
- Seed C SHA-256: `dda1de185768cb906175a2623e33bab25558203464e0a117f145a06e1f051f8e`
- Seed gzip bytes: 732811
- Seed gzip SHA-256: `05e3e53fdce16b7ecc597cdf66f4d49cb71e71804bd51d61a01a4cf12347cce5`
- Source commit: `f015150cf33c7ed9632658febb9a43a0c642b0c6`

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
sh selfhost/seed-build.sh          # writes ./gwc
make seed                          # same, via the Makefile
sh selfhost/seed-build.sh ./gwc --payload
                                   # also builds ./gwc-payload/
                                   # beside ./gwc (see below)
```

Requirements: `cc` (or `$CC`), `gzip`, `nice`,
`timeout`/`gtimeout` where available (stock macOS has
neither; commands then run under `nice` only, with a
warning),
and `sha256sum` or `shasum`. No Rust, no Cargo, no `gw`
binary, no network. The script puts failing `gw`/`cargo`/
`rustc`/`rustup` shims first on `PATH` for its whole run, so
the Rust-free property is enforced, not just intended.

What it proves before installing the output:

1. Both SHA-256 sums match the checked-in files.
2. `cc` builds the seed C into `gwc-seed`.
3. `gwc-seed` checks `selfhost/gwc.gw` and emits it
   byte-identically to the seed C (fixed point; also the
   stale-seed detector).
4. `gwc-seed` builds `selfhost/gwc.gw` itself into the new
   `gwc`, which checks `gwc.gw` and re-emits the seed C
   byte-identically again.
5. The new `gwc` checks, builds, and runs
   `selfhost/fixture.gw`.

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

- Building `gwc` needs a system C compiler. There is no
  embedded TinyCC/musl payload in `gwc` (that payload is in
  the Rust `gw` on Linux x86-64). `gwc build`/`run` need
  `cc` at use time only when no companion `gwc-payload/`
  directory sits beside the `gwc` executable (or at
  `$GW_GWC_PAYLOAD`): with one, they compile through its
  TinyCC/musl and produce static musl executables with no
  system cc. `seed-build.sh --payload` builds that
  directory from `vendor/` (which needs cc, make, and tar
  once, on the packager's machine) and proves it with
  failing cc shims; the release `gwc-seed` archive carries
  it. Without a payload, `--static` needs a static libc or
  a musl cc, and built programs are ordinary dynamic
  executables unless `--static` succeeds.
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
  What is proven today: the Linux seed build end to end,
  and each guarded branch compiled, linked, and run by
  `selfhost/check-seed-xplat.sh`, which extracts the GC
  block verbatim from this seed (simulated with stub APIs
  on a non-matching host, native on a matching one). What
  is not proven: any real macOS or Windows runner. CI
  carries `seed-macos` (the full `make seed-check` through
  the system cc) and `seed-windows` (the GC probe through
  MinGW gcc; the emitted runtime body is still POSIX --
  fork, poll, BSD sockets, dlopen -- so a full Windows
  seed build remains blocked on that port, not on the GC
  roots) jobs that had not run when they were added. The
  release workflow therefore still publishes the
  seed-built `gwc` for Linux x86-64 only; macOS and
  Windows `gw` binaries still come from the Rust build.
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
