# Self-hosting

This directory holds the parts of the Gwejh Code compiler that are
written in Gwejh Code: a lexer, a parser, a type checker, a C
emitter, and a Wasm emitter. Each part is a subset, and each subset is measured against
the Rust compiler, which stays the authority (the bootstrap is
now the checked-in C seed in `seed/`; Rust stage 0 is only a
fallback for refreshing it). If
the two disagree outside the cases listed below, the Rust result is
the correct one.

The stage programs still run through `gw run`, but they are no
longer the only shape: `gwc.gw` merges lexer, parser, checker,
emitters, and driver into one program (see "The unified compiler"
below). Built once from the checked-in C seed in `seed/`
(`sh selfhost/seed-build.sh`, cc only; the Rust stage 0 that
originally produced the seed is now only a fallback), the
`gwc` binary checks, emits C and WAT, builds, and runs subset
programs -- including `gwc.gw` itself, to a fixed point --
with no Rust compiler in its path. It does not replace `gw`: the subsets below
are still subsets. The native backend does have a `.gw`
counterpart now -- the cc pathway in `gwc.gw` (default `-O2`,
`--release` `-O3` + section GC + strip, `--static` through a
probed musl-gcc or `cc -static`, and a build cache), over the
emitted runtime whose header is verified by a SHA-256 marker
(see "The native backend and runtime" below). The formatter,
the local package commands, and a
language server do, in `tools/*.gw`, and the Wasm backend
has the `wasm.gw` subset counterpart (see "The unified
compiler" and "The Wasm backend").

## Components

| File | Lines | Role | Checked against |
|---|---:|---|---|
| `lexlib.gw` | 142 | Tokenizer library. `lex_tokens(src)` returns `[Token]`, where a `Token` carries `kind`, `text`, `value`, `pos`, and `line`. A lexical error becomes one token of kind `error`; the caller stops there. | `fixture-tokens.txt`, plus the examples |
| `lexer.gw` | 24 | Command-line front end for `lexlib.gw`. Prints one `kind:text` line per token, without the end token. | Same fixture, byte for byte |
| `parselib.gw` | 1,442 | Parser library over `lexlib.gw` tokens. Builds a tree of `Node` records (`kind`, `text`, `kids`, `raw`, `pos`, `file`, `source`); the `text` of each node is the header line `gw ast` prints for that node, `dump_ast` renders the tree back to that text, `pos` is the byte offset of the node's token, mirroring the Rust AST positions, and `file`/`source` are stamped by the checker loader so diagnostics name the file a node came from. | `gw ast`, byte for byte |
| `parser.gw` | 19 | Command-line front end for `parselib.gw`. Prints the AST text for one file. | `gw ast`, byte for byte |
| `checker.gw` + `checker/*.gw` | 85 + 3,784 | Type checker over the `parselib.gw` tree, with its own import loader. Prints `ok` and exits 0 for an accepted program; a rejection prints the Rust diagnostic line `path:line:column CODE message` for the file the error came from (imports and `std:` collisions included) and exits nonzero. | `gw check`, diagnostic line exact on the measured cases |
| `emit.gw` + `emit/*.gw` | 174 + 30,399 | C emitter over the `parselib.gw` tree, in 42 modules under `emit/` (most under 500 lines; `emit/std-sources.gw` is the one large inline-std module), imported in declaration order. Writes C to standard output. | `emit-cases/` corpus via `check-emit.sh`, plus the fixed point in `bootstrap.sh` |
| `tools/*.gw` | 7,457 | Formatter, package commands, WIT bindgen, language server, and driver commands for `gwc.gw`: `fmt`, `pkg init/add/install/verify/list/search/publish` for local, git, and registry sources (publish writes a local registry index and package copies, versions immutable), `bindgen` WIT to `.gw` stubs, component WAT, and `--validate`, `lsp` initialize, diagnostics, formatting, hover, completion, definition, references, rename, document symbols, and semantic tokens over stdio, plus `check --json/--lib`, `eval`, `test`, `fuzz`, `signatures`, `guide`, `--licenses`, the `emit-c`/`wasm` aliases, and `-` stdin input (`tools/driver-*.gw`, guide/license texts embedded in `tools/guide-text.gw` and `tools/licenses-*.gw`). | `gw fmt` / `gw pkg` / `gw bindgen` / `gw lsp` via `check-tools.sh`; driver commands vs `gw` via `check-driver.sh` |
| `wasm.gw` + `wasm/*.gw` | 149 + 15,497 | Wasm emitter over the `parselib.gw` tree, in 26 modules under `wasm/`. Writes WebAssembly text (WAT) to standard output for the subset below. | `wasm-cases/` corpus via `check-wasm.sh`, output byte for byte against `gw wasm` under one host |
| `check.sh` | 492 | The parity script. Runs all stages against the Rust compiler and stops at the first mismatch. | — |
| `check-wasm.sh` + `wat-run.py` | 287 + 2,108 | The Wasm corpus script and its WAT assembler/host runner (the lab box has Node but no wat2wasm). | — |
| `check-tools.sh` | 560 | The tools parity script: `gwc fmt`/`pkg`/`bindgen`/`lsp` against the Rust commands. | — |
| `fixture.gw`, `fixture-tokens.txt`, `fixture-ast.txt` | — | One small program and its expected token list and AST text. | — |
| `cases/` | — | 181 programs that must be rejected, each with a `.txt` file holding the core error message both checkers must produce. | `gw check` |

The import graph inside the directory is a chain, not four separate
programs: `lexer.gw` imports `lexlib.gw`; `parselib.gw` imports
`lexlib.gw`; `parser.gw`, `checker.gw`, `emit.gw`, and `wasm.gw`
import `parselib.gw`. The checker and the emitter therefore run the lexer
and the parser as part of their own work.

## The driver

Since 1.6.9 `driver.gw` dispatches check/emit/ast/lex to the stages below
over subprocesses, forwarding stdout, stderr, and exit code exactly. It also
has a `build` command that chains `emit.gw` and `cc`: the emitted C goes to
a temporary `OUTPUT.gw-build.c`, `cc` (or `$CC`) builds
`OUTPUT.gw-build-bin`, and only when both succeed is the temporary binary
renamed to `OUTPUT`. If the emitter refuses or `cc` fails, the refusal or
compiler output goes to stderr, the failing stage's exit code becomes the
driver's, the temporaries are removed, and a previous `OUTPUT` is left
untouched. `build` does not run the checker first; refusing programs outside
the subset is the emitter's own decision. The `run` command chains all three
stages itself — emit, `cc`, execute — through `run_cmd`, the no-shell
subprocess builtin that captures stdout, stderr, and the exit code:

```sh
./gw run selfhost/driver.gw -- run file.gw -- program-args...
```

The emitted C goes to the temporary `file.gw.gw-run.c` and the binary to
`file.gw.gw-run-bin` (an existing temporary is never overwritten); the
driver then executes the binary with the arguments after `--`, forwards its
stdout, stderr, and exit code exactly, and removes the temporaries on
success, failure, and timeout alike. A failing emit or `cc` stage is
reported on stderr with an `error: driver run:` prefix and that stage's exit
code, and the program is not run; a program that exceeds
`GW_DRIVER_RUN_TIMEOUT_MS` (falling back to `GW_DRIVER_TIMEOUT_MS`, default
120 s) is killed and exits 124. `selfhost/driver-example.gw` is a worked
example — `./gw run selfhost/driver.gw -- run selfhost/driver-example.gw --
World`, or `-- fail` for stderr plus exit 3 — and `sh
selfhost/check-driver.sh` tests the whole driver: run output against `gw
run`, literal argument passing (no shell), stdout/stderr/exit forwarding,
emit refusal, `cc` failure, timeout, temporary refusal, and the `build` and
dispatch regressions. (`emit.gw` compiling itself is proven separately by `bootstrap.sh`, below.)
Each stage also has its own
`main()` and is invoked on its own:

```sh
./gw run selfhost/lexer.gw   -- file.gw    # kind:text, one token per line
./gw run selfhost/parser.gw  -- file.gw    # AST text, as gw ast prints it
./gw run selfhost/checker.gw -- file.gw    # prints ok, or the error
./gw run selfhost/emit.gw    -- file.gw > file.c
cc -o file file.c
./gw run selfhost/driver.gw  -- build file.gw file   # emit + cc, as above
./gw run selfhost/driver.gw  -- run file.gw -- args  # emit + cc + execute
```

No command chains load, check, emit, and compile into one step:
`driver.gw build` chains emit and `cc`, `driver.gw run` adds
executing the result, and `emit.gw` does not
run `checker.gw` first; it does its own limited type tracking for
the types it supports and refuses the rest. The other orchestration
that exists is `check.sh` and `bootstrap.sh`, shell scripts, and the
Rust `gw` binary underneath all of it. `bootstrap.sh` proves three stages: stage 1, the subset program
`bootstrap-src.gw` through `emit.gw` and `cc`, output identical
to `gw run`; stage 2, the fixed point for the emitter (below);
and stage 3, probes that emit `checker.gw`, `driver.gw`,
`parser.gw`, and `lexer.gw` exactly as they are; a probe only
counts as passing after its emitted binary also matches `gw run`
on a safe fixture argument. Since 1.7.1 all four pass: the
emitter supports `run_cmd` / `run_cmd_input`, so the driver
itself is emitted and runs. The native backend and runtime
counterparts live in `gwc.gw` and the `emit/*.gw` templates
(below); the standard library has no counterpart directory; the
Wasm backend has the subset counterpart below, and the tools
cover only part of their Rust commands.

## The unified compiler

`gwc.gw` imports `parselib.gw`, every `checker/*.gw` module,
every `emit/*.gw` module, every `wasm/*.gw` module, and every
`tools/*.gw` module into a single program and adds the driver
logic in-process: `check`, `emit`, `emit-wasm`, `ast`, and `lex`
call
the stages directly, and `build`/`run` chain check + emit + `cc`
(+ execute) without dispatching to a subprocess `gw` -- `cc` and
the built program are the only external processes. Five helper
names that collided between checker and emitter were renamed on
the checker side (`check_split_top`, `check_is_subtype`,
`check_canon_path`, `check_fn_name_of`, `check_import_path_of`),
`emit_program(path)` returns the C text `emit_main` used to
write, and `check_program(path)` is the checker entry both
`checker.gw` and `gwc.gw` call. `build`/`run` check first;
`--no-check` skips the checker for programs the emitter accepts
but the checker subset rejects. One parity fix came with
the merge: the emitted runtime `split("", sep)` returned `[]`
where Rust returns `[""]`, which crashed the emitted checker on
any `main` without a return annotation;
`emit-cases/36-split-empty.gw` pins the corrected behaviour.

```sh
sh selfhost/seed-build.sh ./gwc   # seed C + cc, no Rust
# stage 0 fallback, only if the seed cannot emit new sources:
# ./gw run selfhost/emit.gw -- selfhost/gwc.gw > gwc.c
# cc -O1 -o gwc gwc.c -lm
./gwc check file.gw [--json] [--lib]
./gwc eval '1 + 2'
./gwc test file.gw
./gwc signatures file.gw
./gwc fuzz file.gw
./gwc guide [--mini]
./gwc emit-wasm file.gw > file.wat
./gwc build file.gw file
./gwc run file.gw -- program-args...
./gwc fmt file.gw [--check]
./gwc pkg add NAME ../local-package
./gwc pkg publish ../local-package --registry ../registry
./gwc bindgen [--component] file.wit [-o out]
./gwc bindgen [--lib name] [-I dir] [-D name[=value]] [-U name] [--include-system] [--no-includes] file.h [-o out]
./gwc bindgen --validate file.wat
./gwc lsp                           # language server, stdio
./gwc build selfhost/gwc.gw gwc-b   # gwc builds itself
sh selfhost/check-gwc.sh            # full proof, bounded
sh selfhost/check-tools.sh          # fmt/pkg/bindgen/lsp vs gw, bounded
```

The tools mirror the Rust commands where they cover them:
`fmt` re-indents on brace depth and refuses unparseable files;
`pkg` installs local folder, git (`[git+]URL[#REV[:SUBDIR]]`,
cloned shallow through `git`), and registry sources
(`search`, `add NAME` against the `GW_REGISTRY` index, hash
checked) transitively into `.gw-packages/`, writes the same
manifest and lockfile, hashes packages over their raw file
bytes, and publishes to a local registry folder or
`registry.json` (`publish`, immutable name+version,
descriptions inherited on republish); `bindgen` turns WIT
into `.gw` stubs or component WAT, structurally
validates component WAT, and turns a C header subset
(includes, conditionals, macros, LP64 struct/union layout
with `ptr` accessors) into an `extern` `.gw` wrapper,
byte-identical to the Rust command, with the Rust
messages; `sweep-headers.sh` sweeps the host system
headers through both compilers as a manual coverage
probe; `lsp` answers initialize with
the Rust server's capabilities, publishDiagnostics on
didOpen/didChange, formatting, hover, completion, definition,
references, rename, document symbols, semantic tokens, and
shutdown/exit, mirroring the Rust text scans (occurrences
skip strings and comments; positions count codepoints). Parse
and type diagnostics carry the Rust range, code, and message:
the checker reports `path:line:column CODE message` and the
server converts that position to its range. Diagnostics check the single document alone, like
the Rust server: imports are not followed and `std:` names
are not registered, so a name that only collides with an
imported `std:` module reports nothing. Measured against
the Rust server over the 181 `cases/*.gw` documents, all
181 diagnostics match exactly (`check-tools.sh`).

`check-gwc.sh` proves the chain end to end: stage 0 (Rust) builds
compiler A; A checks `gwc.gw` and builds it into B (check + emit
+ `cc` in one process, no Rust); B emits `gwc.gw` to `stage2.c`,
`cc` builds C, C emits `stage3.c`, and the two are byte-identical
-- the fixed point for the unified compiler. It then exercises B on fixtures, a
corpus sample against `gw run` output (oracle only), argument/
stderr/exit forwarding, and refusal cleanup. Self-check takes
roughly 20 s and self-emit roughly 30 s on the lab VPS; the
emitted compiler is still slow (quadratic string building).

## The native backend and runtime

`gwc build` is the native backend counterpart of `gw build`.
There are three pathways, in order: the TinyCC/musl
payload embedded in the `gwc` file itself when it carries
one, a companion `gwc-payload/` directory beside the `gwc`
executable when one is present, else the system `cc`
(an explicit `$CC`/`$GW_MUSL_CC` wins over both payloads,
`$GW_GWC_PAYLOAD` names a companion outright, and
`$GW_NO_PAYLOAD=1` disables both):

```sh
./gwc build file.gw output            # -std=c99 -O2, sections
./gwc build file.gw --release -o out  # -O3, -Wl,--gc-sections, -s
./gwc build -g file.gw -o out         # DWARF debug, -O0, unstripped
./gwc build --release --static file.gw -o out
./gwc emit-c -g file.gw               # C with #line to the .gw source
./gwc run [--static] file.gw -- args
```

`build -g` (or `--debug`) is the DWARF debug build: the
emitter prefixes every function definition and statement
with a `#line` directive naming the `.gw` file and line
it came from -- the entry file and every imported file
by canonical path, a `std:` module by its import name
(`std:math`; it has no file on disk, so a debugger
shows the line but cannot list the source, and breaks
there by function name or a quoted `'std:math':line`).
Generated code (wrappers, vtables, the C `main`) resets
to `gw-generated` instead of inheriting the last `.gw`
line, and the runtime header carries no directives.
Debug locals and parameters keep their source names in
the C, so `gdb` `info locals` / `print name` show the
`.gw` name and value; a name that would shadow a C
keyword, a libc/runtime identifier or macro, a
generated `gw_`/`Gw`/`_gw` name, or a program
declaration keeps the generated `_gw_vN` instead, and a
repeated visible name gets a `_2` suffix. The link is
`-g -O0` with frame pointers, no section garbage
collection, and no stripping, so `gdb prog` breaks on
`file.gw:line`, steps statement by statement (`next`
stays in the `.gw` line; `step` can enter a runtime
helper), and `addr2line` maps addresses back to Gwejh
Code source. On a payload build a usable system cc
compiles against the payload musl at `-g -O0` (still
static musl, like `--release` at `-O3`), falling back
to the payload TinyCC with `tcc -g` when no cc is
usable or the cc build fails; TinyCC `-g` is stabs, not
DWARF, and it prefixes the generated-C directory onto
`#line` paths, so there a debugger breaks by function
name and the frame still names the `.gw` file and line.
`--target aarch64 -g` likewise links `-g -O0` unstripped
for a cross debugger. `-g` and `--release` cannot
combine. `emit-c -g` prints the same `#line` C without
building; a plain `emit-c`/`build` carries no `#line`
directives, keeps the generated local names, and stays
byte-identical, so no source paths leak into release C
or the seed fixed point.

Flags may come before or after the file, and `-o PATH` or a
positional output both work, as in `gw build FILE [-o PATH]
[--release]`. The optimization levels mirror the Rust cc
pathway in `src/backend.rs` (`-O2` default, `-O3` release);
release also garbage-collects unused sections and strips,
like the `gw --release` link. `--static` adds `-static`
through, in order, `$GW_MUSL_CC`, a probed `musl-gcc` /
`x86_64-linux-musl-gcc` / `aarch64-linux-musl-gcc` (when
`$CC` is unset), `$CC`, or plain `cc`. A static binary is
therefore a musl binary only when a musl cc is actually
present, and a static glibc binary otherwise -- larger, and
still needing that cc's static archives. On the cc pathway
there is no `-nostdlib` link: the emitted C needs the
chosen cc's libc, where `gw --release` links its pruned
embedded musl runtime object. FFI programs link their
`/* gw-link: NAME */` libraries dynamically either way, so
`--static` can fail at the cc stage for them; the failure
names the static-libc requirement and leaves a previous
output untouched.

The payload pathway retires the system cc at use time.
`sh selfhost/payload-build.sh ./gwc-payload` (or `make
payload`) builds, offline from the vendored TinyCC/musl
archives in `vendor/`, a `gwc-payload/` directory: a
static-musl TinyCC binary, the musl headers and archives,
a compat header, and the licence texts and unmodified
source archives. That directory is the payload in both
forms: a companion beside the executable, and the archive
`sh selfhost/payload-embed.sh ./gwc ./gwc-payload
./gwc-embedded` appends after the ELF of a gwc copy
(gzip of a deterministic ustar, plus a 64-byte footer:
magic, gzip and tar lengths, and the archive SHA-256).
The plain seed build embeds it by default on Linux
x86-64: `sh selfhost/seed-build.sh ./gwc` (or `make seed`)
builds the payload and embeds it in one step, so the
result needs no companion and no system cc at use time.
`--payload` (or `make seed-payload`) forces the embed,
`--no-payload` (or `make seed-plain`) forces the plain
gwc, and off Linux x86-64, with `GW_NO_PAYLOAD` set, or
with a payload build tool missing, the default build
names the reason and produces the plain gwc. The release
`gwc-seed` archive carries that single embedded `gwc`
file. At
build/run time an embedded gwc reads its own executable
(through the runtime self-exe helper below, no external
program), verifies the
footer and the archive SHA-256, inflates the gzip with a
pure-Gwejh-Code puff-style inflate in `gwc.gw` (the
emitter subset has no `gzip_decompress`; output goes
through `ptr_alloc`/`ptr_write_byte`, files are written
through extern `fopen`/`fwrite`), checks the gzip CRC-32
and ISIZE, and extracts the tar atomically -- a temporary
sibling directory renamed into the payload cache only
once complete and valid, under a directory named by the
archive SHA-256 with a `.gwc-payload-sha256` marker, so
concurrent first builds and a crashed extraction never
leave a half payload at the cache path, and a different
embedded payload never reuses another's extraction. The
cache is verified, not trusted: the payload carries
`MANIFEST.sha256` listing every payload file (written by
`payload-build.sh`, verified by `payload-embed.sh` before
archiving, so the footer archive SHA-256 covers it), and
gwc re-hashes every listed file on extraction, on every
cache reuse, and for a companion payload carrying a
manifest, before the payload compiler runs. A cache entry
that fails is noted, moved aside, and re-extracted from
the verified archive; a companion that fails its manifest
is not a payload at all. This verified extraction stands
in for a libtcc linked into gwc: libtcc compiles a source
string in-process but takes every other input -- musl
headers, crt objects, `libc.a`, `libtcc1.a` -- as a
pathname, with no in-memory filesystem or include
callback, so linking it would still extract `include/`
and `lib/`, and `gwc.gw` calling `tcc_*` externs would
break the cc-only seed build and gwc building itself
through the payload (measured; see
`gwc_payload_manifest_ok` in `gwc.gw`). The
extraction cache root is `$GW_GWC_PAYLOAD_CACHE`, else
`gwc-payload/` beside the build cache (`$GW_CACHE_DIR`,
else `$XDG_CACHE_HOME/gwejh-code-gwc`, else
`~/.cache/gwejh-code-gwc`), else a per-uid directory
under `$TMPDIR` or `/tmp`; `GW_NO_CACHE=1` disables only
the build cache, never this extraction. Re-embedding the
same payload reproduces the embedded gwc byte for byte
(the old archive is stripped first), and
`payload-embed.sh --strip` returns the plain gwc. When
`gwc build`/`run` uses a payload -- embedded, beside the
executable (located through the runtime self-exe helper:
`readlink` on `/proc/self/exe` on Linux,
`_NSGetExecutablePath` on macOS, `GetModuleFileNameA` on
Windows, realpath-canonicalised, with `argv[0]` resolution
-- slash form realpath'd, bare name searched on `PATH` --
as fallback, so no external `readlink` program is needed
and gwc spawning itself for checker subprocesses works
off Linux too), or at `$GW_GWC_PAYLOAD` --
it compiles the emitted C with that TinyCC against that musl
(`-nostdinc -nostdlib -static`), always producing a static
musl executable, with or without `--static`, and `build`
says so: `build ok: OUT (payload)`. The one exception is
`--release` with a system cc present: the cc compiles the
emitted C at `-O3` against the payload musl instead (still
a static musl executable, mirroring `gw --release`), and
`build` says `build ok: OUT (payload, cc -O3)`; with no
usable cc, or when the cc build fails, `--release` falls
back to the payload TinyCC with a note, so a lone gwc
still builds it, just unoptimized. An explicit
`$CC`/`$GW_MUSL_CC` wins over both payload forms,
`$GW_NO_PAYLOAD=1` disables both, an unusable
`$GW_GWC_PAYLOAD` is a hard error naming the variable,
and a corrupt embedded archive is noted on stderr and
falls back to the companion, then the system cc. A
program linking a non-libc extern library, or one using
the sqlite3 extern route (which dlopens libsqlite3 at
runtime), falls back to the system cc with a note
naming what the payload cannot provide, because a static
musl binary cannot load it. TinyCC itself does not
optimize, garbage-collect sections, or strip (`-O2`
only defines `__OPTIMIZE__`, `-s` is ignored, and
`-Wl,--gc-sections` is an error), so gwc does the size
work around it: runtime functions the program cannot
reach are pruned from the emitted C before TinyCC runs
(a hello program drops from 389472 to 51992 bytes), and
`--release` through the payload additionally strips the
result (35972 bytes for that hello). That pruned,
stripped TinyCC build is the `--release` fallback above;
with a system cc present the `-O3` cc build against the
payload musl is the optimizing route and needs no
pruning (section GC and `-s` do the size work). Two compat
pieces make the emitted runtime compile under TinyCC,
both in the payload,
not in the emitter: `include/gw-tcc-compat.h` implements
the `__builtin_*_overflow` checks and guards the x86-64
`sqrtsd` asm, and the payload's TinyCC is built with one
patch defining the `__data_start` linker symbol the GC
root scan needs (stock TinyCC defines only
`_etext`/`_edata`/`_end`). `check-payload.sh /path/to/gwc`
proves the pathways with failing cc/gcc/clang shims (and
a real cc for the `--release` optimizing route, plus a
cc that passes `--version` but fails the build for its
TinyCC fallback): one
embedded gwc file alone in an empty directory runs,
builds, and `--static`-builds the fixture (concurrent
first extractions included), the companion and named
payloads work, a corrupt embedded archive falls back to
the companion and a tampered one to the system cc, a
tampered extraction cache (compiler or header) is caught
against `MANIFEST.sha256` and re-extracted, a companion
failing its manifest is refused by embed and by name, and
re-embedding is byte-identical.

Builds and runs share a cache mirroring the `gw` CLI cache:
the key is the SHA-256 of the entry source plus every
transitively imported file (relative imports resolved
against the importer, `pkg:` searched upward through
`.gw-packages`, `std:` recorded by name because its source
is embedded in the `gwc` binary), the check/release/static
mode, and the backend identity (the cc name, or the
payload path plus the SHA-256 of its `tcc`). A hit skips
check, emit, and the backend. `build` is silent on
success, like `gw` -- a plain or cached build prints
nothing, and without `-o` it writes the input file name
without its extension in the current directory, also
like `gw`. The one exception is a payload build, which
still says `build ok: OUT (payload)` (or
`(payload, cached)`): the `gw` payload is embedded and
needs no announcement, but the companion directory is
worth proving, and `check-payload.sh` relies on the note.
Entries live in
`$GW_CACHE_DIR`, else `$XDG_CACHE_HOME/gwejh-code-gwc`, else
`~/.cache/gwejh-code-gwc`; `GW_NO_CACHE=1` disables the
cache. An entry is trusted only when it is over 4 KiB with
an ELF or Mach-O magic; anything else is a miss and is
rebuilt over. Storing is copy-to-temp plus rename, using
the `copy_file` / `make_dir` / `chmod_file` builtins, which
the emitter now lowers like the native runtime (binary copy
capped at 1 GiB, `make_dir` creates parents, mode
0..07777; `home_dir` is `$HOME` or `""` --
`emit-cases/69-file-builtins.gw` pins the behaviour against
`gw run`). The emitter also lowers `list_dir` (entry names
without `.` and `..`, `[]` when unreadable), `file_size`
(`some` stat size, `none` when missing), `file_mode`
(permission bits, `-1` when missing), `temp_dir` (`$TMPDIR`,
`/tmp` only when unset), and the lexical `path_stem` /
`path_is_within` helpers like the native runtime;
`emit-cases/120-list-dir-fs.gw` pins those against `gw run`.

The runtime a built program carries is not `runtime/gw.c`:
it is the template text in `emit/*.gw` (GC, containers,
subprocess and file helpers), generated into every emitted
C file. That makes the runtime source `.gw` source, and it
is verified, not assumed: `emit_program` stamps the first
line of the C with `/* gw-runtime: selfhost-gw/1
sha256:H bytes:N */`, where `H` is the SHA-256 of the exact
`N` header bytes that follow, and `gwc build`/`run`
recompute and refuse on a mismatch before cc runs.
`check-native.sh` recomputes it again from outside.

Bootstrap without Rust, from the checked-in seed (the
official path; `seed/README.md` has the provenance, trust
model, and refresh procedure):

```sh
sh selfhost/seed-build.sh ./gwc   # or: make seed
```

`seed-build.sh` verifies the seed's SHA-256 sums, builds it
with cc under failing `gw`/`cargo`/`rustc` shims, requires
the result to check `gwc.gw` and re-emit the seed C
byte-identically (so a stale seed fails loudly), then has it
build `gwc.gw` itself and re-proves the fixed point and the
fixture. CI runs the plain fixed-point proof as `make
seed-check` (`--no-payload`, so the payload is not built
twice) and the default build plus `check-payload.sh` for
the embed; the release workflow publishes the result as
the Linux x86-64 `gwc-seed` archive, its single `gwc`
file carrying the embedded payload (forced there with
`seed-build.sh --payload`, the same embed `make seed`
now does by default on Linux x86-64). The cc at
bootstrap time is now optional too: with a payload already
at hand, `seed-build.sh --no-cc --payload-dir DIR` (or
`--from-gwc GWC`, which extracts the payload embedded in an
existing gwc with `payload-extract.sh` first; or simply no
cc on `PATH` with a discoverable payload) compiles the seed
with the payload TinyCC under failing cc shims as well, and
the result self-builds through that payload, so no system
cc runs at any point. `gzip` is likewise optional: the seed
decompresses with `python3` or `perl` without it, and
`payload-embed.sh` archives with `python3` when GNU tar or
gzip is absent. `check-seed-no-cc.sh` (CI, `make
seed-no-cc-check`) proves the whole route in a restricted
`PATH` where cc, gzip, tar, make, and Rust do not exist.
What remains is the first payload: building one from
`vendor/` needs a system C compiler once, on the packager's
machine, or a release gwc to extract one from; every
bootstrap after that, and `gwc build`/`run` through the
embedded or companion payload, needs no cc. Only a plain
gwc -- `--no-payload`, or a default build off Linux
x86-64 / with `GW_NO_PAYLOAD` set / with a payload tool
missing, each named in the build log -- with no payload
beside it still falls back to a system cc at use time. The
emitted GC runtime's stack/data root scans are guarded
per platform (Linux `pthread_getattr_np` +
`__data_start`/`_end`, macOS `pthread_get_stackaddr_np` +
`getsectdata`, Windows `GetCurrentThreadStackLimits` +
writable PE sections; `selfhost/check-seed-xplat.sh`
probes each branch from the seed), and CI carries Linux
arm64 and macOS full seed-build jobs and a Windows
GC-probe plus POSIX-blocker inventory job, dispatchable
manually for runner verification. None has been verified
on a runner yet, and the runtime body is still POSIX, so
the seed path is proven on Linux x86-64 only, Windows
stays frontend-only, and the payload path stays Linux
x86-64.

Bootstrap without Rust, from an older `gwc` binary:

```sh
sh selfhost/check-native.sh /path/to/old-gwc
```

The old binary is any `gwc` built earlier (`seed-build.sh`
produces one from the checked-in seed, and the Rust stage 0
in `check-gwc.sh` remains as a fallback; after that this
script is the whole chain). It puts failing `gw`/`cargo`/
`rustc` shims first on `PATH`, so any Rust invocation fails
the run, then proves: the old `gwc` builds a new `gwc` from
`selfhost/gwc.gw` and the new one checks its own source; a
`--release` build runs and is stripped; a repeat build is
served from cache without invoking cc (counted through a
`CC` wrapper), while an imported-file edit, a corrupted
cache entry, and `GW_NO_CACHE=1` each rebuild; the runtime
marker verifies; and a `--release --static` build runs as a
statically linked binary (`GW_NATIVE_SKIP_STATIC=1` skips
only that step, loudly, on a host with no static libc).

## The Wasm backend

`wasm.gw` is the `.gw` counterpart of `gw wasm` for a wide
subset: `int` (i64), `float` (f64), `bool` (i32, printed as
1/0 through the host, as in the Rust backend), `str`, arrays
at any depth, records with methods and field defaults, enums,
`{str: V}` maps for any supported value type, optionals
(`T?`), results (`T!` and `(Ok, Err)!`), tuples, `match`,
`if let` / `if ok`, `try`, `??`, `?.`, destructuring lets,
and closures (fn types, lambdas, and named functions as
values), with functions, recursion, parameter defaults,
consts, if/else, while, for over `range(...)`, arrays, and
maps (including the index-pair form), break/continue,
choose, assignment to fields and map entries, and
the `print`, `len`, `sum`, `append`, `str`, `int`, `float`,
`abs`, `sqrt`, `floor`, `ceil`, `trunc`, `ok`, `err`,
`unwrap_or`, `is_none`, `map_get`, `map_has`, `map_del`,
`map_values`, `map_merge`, and `map_clear` builtins. Every
`examples/wasm*.gw` program (wasm through wasm12) emits and
runs with output byte-identical to `gw wasm`. Generics,
inheritance/interfaces/traits, local/`pkg:`/`std:` imports,
by-reference capture, inferred lambda returns, string
indexing/slicing, array slice/spread/comprehensions, rest
parameters with spread (a rest function or lambda as a
value is `fn(fixed..., [T]) -> ret`, called with the tail
as one array), async/await/channel with spawn on a
second host thread (below), assert/assert_eq/exit,
`sleep_ms`, a libc extern whitelist, `std:queue`, pure
`std:http` helpers/router, throw/catch/finally, `bytes`
values, `type_name`, general externs as `env.<name>` host
imports, `std:http` through host imports (`http_serve`
in-module over the tcp host), and the tcp/clock/fs
builtins as `env.<name>` host imports with native
signatures and failure values are also covered.
Channel `try_recv`/`recv_timeout`/`len` and `select_recv`
keep the native timeout, index, and closed-and-drained-throw
semantics under the channel lock (a recv waits for a
producer thread, a positive timeout reports none at its
deadline), `future.ready()`/`wait(ms)` read and block on
the Future state slot and never throw (await waits, then
rethrows a failed future, as natively), and a failed host
`read_file`/`read_bytes` throws a catchable gw exception
(`R007 cannot read file`) in the module, where native aborts
with that R007 line. The `ptr` builtins run over linear
memory: `ptr_alloc` is the native `calloc` over the bump
heap, `ptr_free` a no-op, the `ptr_read_*`/`ptr_write_*`
family moves the native widths at `ptr + offset`, and
`str_ptr`/`ptr_str` cross through a NUL-terminated copy,
and a `ptr` prints in the native forms (`ptr:0`/`ptr:0x..`
at the top level, its signed decimal address in a container
slot, an `assert_eq` line, or a thrown message, as a closure
does there, `<fn>` at the top level). `int(str)` follows the
native `gc_parse_int` exactly (an optional `-` then digits
only, no whitespace or `+`; invalid input and overflow abort
uncatchably with the exact native `file:line:column`
`R008`/`R001` line), and `float(str)` follows the native
`gc_parse_float` (strtod grammar -- decimal and hex floats,
`inf`/`infinity`/`nan`, an optional sign, no whitespace or
trailing junk -- converted exactly, round-to-nearest
ties-to-even with subnormals, by the merged parser in
`wasm/float-parse.gw`; invalid input and overflow abort
with the exact native `R008` line, and `parse_float_try`
is the recoverable form). A `Future`/`Channel` prints as
the native bare word `record` at the top level and in a
container slot. `std:time`, `std:uuid`, `std:base32`, and
`std:jsonpath` are inlined from the native sources
(jsonpath over the `Json` record and parser it carries,
with the native limits), and `std:https` keeps the native
validation and then returns a clear err, since the host
has no TLS service. `run_cmd`/`run_cmd_input` cross as the one
`env.run_cmd` host import (argv, stdin, timeout, output
cap) returning the `(int, str, str)` tuple; the `wat-run.py`
host runs the child without a shell in its own session,
draining both streams under the per-stream cap, killing
the process group at the deadline (`-1`, partial output
kept), and answering the native codes (127 exec failure,
-2 bad argv, 128 + signal). An async function or one with
parameter defaults as a value has the plain
`fn(params) -> ret` type, as natively: a call through the
value runs the body at once (no `Future` is built, a throw
propagates to the caller) and supplies every argument,
defaults included, while a direct call still builds the
`Future` or fills the defaults. `args` and
`env`/`env_get`/`env_has`/`env_set` cross as `env.<name>`
host imports answered from the host program arguments
(`wat-run.py FILE.wat -- args...`, mirroring
`gw run file.gw -- args...`) and process environment, with
the native rules: `env_get` falls back only when the
variable is unset (set but empty stays empty), `env_set`
writes the host environment so `run_cmd` children inherit
it and refuses an empty name or one holding `=` or a NUL,
and names and set values truncate at a NUL.The random/clock family crosses the same way:
`rand_int` (uniform on the inclusive range, the full i64
span included), `rand_float` (`[0, 1)`), `rand_bytes`,
`env`, `env_has`, `env_set`, `args`, and the clock-format
builtins `format_wib`/`format_utc7`, `date_parts`,
`parse_date` (the `int?` object itself, since any
millisecond count is a valid some), `duration_str`,
`iso8601`, and `epoch_from_parts` are `env.<name>` host
imports with the native semantics, while `choice` and
`shuffle` are emitted in-module over `env.rand_int` for
every element type (shuffle copies, as natively). Their
bounds failures -- `rand_int` with `lo > hi`, `choice` of
an empty array, a negative `rand_bytes` length -- throw a
catchable gw exception naming the native `R010`/`R008`
abort, like the host `read_file` failure. Host builtins
called inside a lambda resolve there exactly as at top
level -- they name no variable, so they are never captures,
while a user function of the same name still shadows them
and a local or parameter binding shadows a host/ptr
builtin of the same name, as natively. Effects and ownership lower
as checker contracts with no runtime shape, exactly as in
the Rust backend: a `needs` clause on a function, method,
or generic is accepted and dropped, a `provide` block is an
ordinary scoped block, and `move`/`borrow` emit the inner
value unchanged. An extern function as a value is refused
by name, which is parity rather than a subset gap: both
checkers refuse the program itself (`E205` unknown
variable; checker case `extern-fn-value`). The same holds
for an inlined builtin as a value (`base64_encode`,
`json_escape`, `chr`, and the rest of the prelude are
inlined as declarations to call, never as values; a user
function shadowing the name stays a value, case
46-host-builtin-shadow) and for a result on the left of
`??` (`E213`, a generic `T!` instantiated to a result
included: `??` unwraps an optional only); the invalid
forms live in `wasm-cases/reject-invalid/`, refused by
`gw run` and by the backend alike. Everything else
outside the subset is likewise refused by name, with
`error: wasm subset: ...` and exit 1. A
program that spawns imports a shared `env.memory` (maximum
65536 pages, the wasm32 limit) instead of defining one: the
heap pointer moves to the shared cell at address 0, seeded
by the exported `gw_thread_init` and bumped atomically
through `env.alloc_bump`, the exception globals stay
per-instance, and `env.spawn_thread` runs the exported
`gw_spawn_run` dispatcher on a second host instance over
the same memory, so a serve+client pair in one program
(spawn `http_serve`, then `http_get` it) runs as natively;
programs without spawn or an async call keep the plain
defined memory. Async function calls are non-eager, as
natively: the arguments are evaluated on the calling
thread and parked in a slot object, the body runs on the
second host thread through the same `gw_spawn_run`
dispatcher, the `Future` comes back pending
(`ready()`/`wait(0)` answer false while the body runs),
and a throw is captured for `await` to rethrow.
`fd_poll`/`fd_poll_write` cross as `env.fd_poll`/
`env.fd_poll_write` host imports over the tcp daemon
sockets with the native per-fd flags (`1` ready, `0` not
ready, `-1` unknown, closed, or out of range, duplicates
answered per entry, an empty list sleeping out its
timeout). `assert`/`assert_eq` cross as
`env.assert_fail` with the exact native assertion line
(entry file, line, column, `R011` prefix, an empty
message printing no colon or parentheses; stderr, exit
1) and `exit(code)` as `env.exit`, from any thread.
The module shape and host interface match the Rust backend:
imports `env.print_i64` / `env.print_str` (each `print`
argument is one host call), an exported memory, exported
functions, and an exported `main`, with the same
length-prefixed string and 8-byte-slot array layout, so the
two modules are interchangeable for a host. Records, tuples,
optionals, results, and closures are slot objects of the same
shape, an enum is its i32 ordinal, and a map is a header over
insertion-ordered key/value entries. Printing follows the
native forms exactly, including the container-slot forms (an
enum as its ordinal, an optional as `[41]`/`[]`, a result as
`[5]`/`[bad, bad]`, a tuple as the bare word `record`).
Only the runtime helpers a module uses are emitted, and
closure calls dispatch through a generated switch per fn
signature, so the module needs no table. Float printing is
the native `%.15g` form (plus `.0` on a bare integer),
computed exactly from the binary value; a float literal
itself crosses at its exact source spelling (the raw text
`parselib.gw` keeps beside the `%.15g` AST-dump text, as
the C emitter already emitted), so a last-bit spelling
such as `1.0000000000000002` keeps its bit and a
below-maximum spelling is not clamped to the maximum.
Fifteen measured supersets are accepted here and refused by
`gw wasm` (string interpolation, tuples, closures, generics,
inheritance, imports, capture, slicing/spread/comprehension,
rest parameters, async/channel, externs, `std:queue`, and
`std:http` helpers among them).

```sh
./gw run selfhost/wasm.gw -- file.gw > file.wat
./gwc emit-wasm file.gw > file.wat   # same backend, in gwc
sh selfhost/check-wasm.sh            # corpus proof, bounded
```

`check-wasm.sh` emits every program in `wasm-cases/` (plus
`examples/wasm.gw`) with both backends, assembles both WAT
modules with `wat-run.py` -- a small WAT assembler plus Node
host, because the lab box has Node but no wat2wasm -- runs
them under the identical host, and compares the output byte
for byte; the WAT text is not compared. The superset cases are compared against `gw run`
instead (and the script fails if `gw wasm` starts accepting
them), and the `reject/` cases must be valid for `gw run`
and refused clearly here.

## Running the parity check

The script calls `./gw` by that exact path, and it calls `cc` for
the emitter stage, so both must exist first. From the repository
root:

```sh
make build                 # produces target/release/gw
cp target/release/gw ./gw  # or: make portable, which installs ./gw
sh selfhost/check.sh
```

`check.sh` changes to the repository root itself, so it can also be
started from another directory as `sh path/to/selfhost/check.sh`. It
writes scratch files under `/tmp` (`gw-lexer-out.txt`,
`gw-ast-rust.txt`, `gw-check-import/`, and similar) and leaves them
there. It runs under `set -eu`: the first mismatch prints a diff or
a message naming the file and exits nonzero; later stages do not
run. A passing run in the current tree prints:

```text
selfhost lexer ok
selfhost parser ok (145 files match gw ast)
selfhost parser rejects 5 broken files, same as gw ast
selfhost checker ok (236 cases; subset agrees with gw check)
selfhost emit ok (C from emit.gw matches gw run output)
selfhost emit str? ok (some/none matches gw run, outside subset rejected)
```

The script's own messages are in Indonesian; the summary above is
the literal output. `check.sh` then runs the emit corpus
(`check-emit.sh`: 117 positive cases, 33 negative) and
`bootstrap.sh` (stage 1, the stage-2 fixed point, and stage-3
probes).
`sh selfhost/measure-parity.sh` instead measures every `examples/*.gw` file
without stopping at the first mismatch: emitter pass/reject/wrong plus
checker agreement, never executing the network/server/SDL examples.

## What the numbers mean

The counts are counts of inputs in `check.sh`, not a percentage of
the language and not a proof about programs the script never
touches.

**Lexer.** The token list for `fixture.gw` must match
`fixture-tokens.txt` exactly. The lexer must then tokenize its own
source (`lexer.gw`, checked for a `keyword:fn` line) and tokenize
every `examples/*.gw` file without an error token; for the examples
the output is discarded, so this stage proves the lexer survives
those files, not that every token in them is right.

**Parser: 145 files.** For each file, the output of `parser.gw` and
the output of `gw ast` must be byte-identical (`cmp`). The 145 are
the fixture, the 49 files in `examples/`, the 5 files in the two
example projects, `guide.gw` and `guide-mini.gw`, and the entry
`.gw` files in this directory plus the `checker/*.gw`,
`emit/*.gw`, `wasm/*.gw`, and `tools/*.gw` modules. Files under `game/` are added only
when they exist (that directory is gitignored and local). Five
further malformed inputs (an unfinished `let`, a parameter without
a type, an unclosed block, an unterminated string, a dangling
operator) must be rejected by both parsers; the wording of the two
errors is not compared. Adding a file to `examples/` raises the
parser count on its own, because the script globs that directory.

**Checker: 301 cases.** The cases break down as 83 accepted files + 181
error cases in `cases/` + 37 generated import/std/pkg cases:

- 83 programs both checkers must accept (73 listed files plus
  the 10 in `ok-cases/`), with `checker.gw`
  printing exactly `ok`. The list is written out in `check.sh` — it
  is not a glob. It covers the fixture, most of `examples/`, both
  guides, the entry points of the two example projects, and
  `lexer.gw`, `parser.gw`, `emit.gw`, `checker.gw` itself, `wasm.gw`,
  and `gwc.gw` (which also pulls in every `tools/*.gw` module), so
  the checker does check its own source. Library files that are
  only ever imported (`lexlib.gw`, `parselib.gw`, the project
  modules) are not on the list, because `gw check` does not treat
  them as standalone programs either.
- 181 rejected programs in `cases/`. Both checkers must reject
  each one, and both messages must contain the core text in the
  matching `.txt` file.
- 37 cases the script generates under `/tmp/gw-check-import/`:
  transitive relative imports with declarations merged across files
  and a file reached by two paths loaded once; a missing import, a
  type error inside an imported file, and assignment to an imported
  `const`, each rejected by both with the same core message; known
  and unknown `std:` modules; `std:` argument type, count, and
  method errors; correct and incorrect use of the newer `std:`
  modules through `std:deque`/`std:bitset`; a
  `pkg:` import resolved through `.gw-packages`
  and a missing package; a reversed subtype assignment; an unknown
  variable inside a lambda; and a typed `catch` binding used at the
  wrong type.

Import cycles agree too: both loaders load each file once and
accept the cycle, including cross-file mutual recursion. The
cases require the same
verdict from both checkers, and for rejected programs the same
core message as a substring — not the same full text, and not the
same position information.

**Emitter: the `emit-cases/` corpus.** `check.sh` itself emits C
for two programs (recursion/`while`/`for`/`print`, and a `str?`
program) plus one refusal, but the real evidence is
`check-emit.sh`: every program in `selfhost/emit-cases/*.gw`
(117 at the time of writing) is emitted, compiled with `cc`, and
diffed byte for byte against `gw run`, and every program in
`emit-cases/reject-invalid/` (33) must
be refused with a clear `error: emit subset:` message.

## Subset limits

### Lexer

Token rules follow the Rust lexer in `src/syntax.rs`, including
`0x` and `0o` literals, `_` digit separators, and float exponents.
The keyword list is the Rust list, so `record`, `enum`, `none`,
`ok`, `err`, and `try` lex as ordinary identifiers. Non-ASCII
input follows the Rust lexer: Unicode whitespace separates
tokens, names stay ASCII, any other non-ASCII character is an
`E_LEX` error naming the whole character, and a UTF-8 BOM at
the start of a file is stripped by the file loaders, and a file
that is not valid UTF-8 is an `E_IO` error, as in the Rust CLI.

### Parser

The parser covers the full surface grammar of one file: imports,
records with methods, enums, `const`, `extern`, functions with
grouped parameters, defaults, and rest parameters, lambdas,
template strings, comprehensions, `reduce`, pipes, `??`, `?.`,
spread, slices, `match`, `if let` / `if ok`, and destructuring.
Imports are recorded as nodes, not followed — the same behaviour
as `gw ast`, which is the output being matched. The Rust
parser's limit is mirrored exactly: nesting depth 48, counted
at the same points, so a deeply nested file is rejected at the
same token with the same diagnostic (`too much nesting`). Flat
chains (binary operators, calls, index, field, pipe, `??`,
concatenation) have no length limit in either parser; the
checker, C emitter, and Wasm backend walk a long chain's spine
iteratively in both implementations, so memory grows linearly
with the chain instead of with call-stack depth. The AST dump
of a chain still indents one level per link, so its output
grows quadratically by format definition. A template fragment is parsed by a sub-parser at offset
zero, as in Rust: a fragment error keeps its fragment-relative
position, while a successful fragment's nodes (and any lambda
it declares, whose name keeps the fragment-relative position)
are shifted to their file positions. Generic call and record
speculation also falls back exactly as in Rust, so a generic
record literal that fails partway, such as
`Box[int]{v: 1, "w": 2}`, reads as a variable indexed by `int`
followed by a map literal. Parse error wording does not always
match the Rust wording outside the cases `check.sh` pins down.

The tree itself is a plain structure: each `Node` is a kind string,
a text string, a list of children, the raw token text, and the
byte offset of its token (`pos`, mirroring the Rust AST
positions), and the checker and emitter read details such as
parameter types back out of the text. That
keeps the AST text and the internal tree the same thing, at the
cost of string parsing where a typed tree would carry fields.

### Checker

Checked: known variable and function names, literal and variable
types, binary and unary operators, `let` annotations, `if`,
`while`, and ternary conditions, argument and result types of
declared functions, array and map element types, record fields,
enum variants, `return` types, and assignment to a `const`,
including compound assignment and an imported `const`. Relative
imports are followed transitively, resolved against the importing
file, with function, `const`, record, enum, and `extern`
declarations merged across files. Known `std:` modules register
full signatures by parsing the module's inline source — the
single copy in `emit/std-*.gw`, dispatched by
`std-dispatch.gw` and shared with the emitter — so `std:`
arguments are checked like user functions, and a user
declaration colliding with a `std:` name is reported at the
`std:` declaration. `pkg:` imports resolve through
`.gw-packages` searched upward, as in the Rust compiler.
Inheritance, interfaces, and traits are checked through the
supertype chain, with inherited fields and methods looked up along
it. Closures are checked against a snapshot of the environment at
the point where the lifted lambda is referenced.

Not checked, stated plainly:

- Builtins outside the checker's table are known by name but typed
  `unknown`, and anything typed `unknown` passes. A method call on
  an `unknown` value is not checked at all. The checker can
  therefore accept programs `gw check` rejects; the checked cases are
  where the two are known to agree, not a bound on where they
  differ.
- Generic type parameters (a single capital letter) are treated as
  `unknown`. There is no monomorphisation and no check that two
  uses of a parameter agree.
- `optional` and `result` types are handled only at a basic level.
- There is no dead-code check. `match` exhaustiveness is
  checked by both checkers with the same message: every enum
  variant, `true`/`false`, `some(...)`/`none`, or
  `ok(...)`/`err(...)`, or an `else` arm with a body (an empty
  `else` covers nothing, because the AST cannot tell it from
  no `else`); other subjects always need the `else`.
- Mutability beyond assignment to a `const` is not checked; for
  example, a declaration that shadows a `const` name passes.
- Import paths are canonicalised lexically, so two symlinks to one
  file look like two files and load twice.
- The effects a `std:` function is inferred to have stay a
  hand-written summary (`std_effect_of` in
  `checker/env-lookup.gw`); signatures, record fields, and
  declaration origins are parsed from the inline sources, and
  `check-std-table.sh` proves those sources byte-identical to
  the Rust `STD_*` constants. A `std:` source declaring a kind
  the registration does not model yet (const, enum, interface,
  trait, top-level statements, a `needs` clause) is an internal
  error, never a silent skip.

### Emitter

The emitter covers most of the language the self-hosted sources
use: scalar, array, map, plain and generic records, enums,
interpolation, tuples, optionals, results, closures with
captures, exceptions, generics, async/spawn/channel, file and
`pkg:` imports, `std:` imports (math, path, text, color, xml,
queue, plus the inline source modules in `emit/std-sources.gw`:
set, csv, hash, fuzzy, stack, deque, dotenv, retry, validate,
semver, cache, heap, sql, and their sibling modules config, log,
ui, image, audio, glob, graph, unionfind, bitset, roman, money,
geo, units, ratelimit, diff, bloom, trie), FFI with `ptr`,
bytes, effects (`needs`/`provide`),
inheritance/interface/trait records, maps of scalar or
optional-scalar arrays, maps of optional/result scalars and
enums, arrays of optionals/results, boxed results of containers,
optional enum/array/bytes/record values, `?.` field/method
access on an optional record, and `?.` method access on an
optional Channel/Future (wrapped result, void rejected). A user-declared function shadows a
same-named non-reserved builtin, as in the Rust compiler, and a
function named like a C keyword (`double`) is emitted under a
prefixed C name. FFI libraries beyond libc/libm are recorded in
the emitted C as `/* gw-link: NAME */` markers; `gwc`, the
driver, and the check scripts add the matching `-lNAME` flag,
while a manual `cc` invocation must add it itself. The one
exception is `std:sql`: its sqlite3 externs resolve through
`dlopen` on the runtime soname (`libsqlite3.so.0`, falling back
to `libsqlite3.so`), because the `-lsqlite3` linker symlink
needs the `-dev` package while the soname is present wherever
SQLite runs. The full regex family (`regex_match`, `regex_find`,
`regex_find_all`, `regex_split`, `regex_replace`,
`regex_valid`) takes dynamic pattern, text, and flags over
an embedded native NFA/Pike core: leftmost-first matching,
lazy quantifiers, captures and `$n` replacement, inline
`(?ims)` flag scoping, `\d`-style classes, non-capturing
and named groups, `\b`/`\B`, `\A`/`\z`, and codepoint
`.`. Lookahead and backreferences are invalid patterns, as
native; an invalid pattern or flag behaves as native
(`false`/empty/unchanged per function).
It also covers variadic parameters and spread,
record destructuring, `format()`, JSON values and builtins,
encoding and WIB date helpers, `std:http` inline over `tcp_*`
builtins, `std:db`/`std:task`/`std:ai` inline (ai through its
transitive `std:https` import and the `https_request`
builtin over dlopened OpenSSL, verification always on), FFI object records by value, the GC/arena builtins
over the emitted mark-sweep heap, generic
tuple/fn-type/method-type/default/optional-record patterns,
float/bool throw/catch payloads, bool/float channels, float
`match`, spawn closures assigning captured variables, and maps
of optional records; every measured example now passes. The
exact
boundary is the corpus: `emit-cases/` for what works,
`emit-cases/reject/` and `emit-cases/reject-invalid/` for what
is refused with a clear `error: emit subset:` message.

The generated C carries its own runtime: a conservative
mark-sweep garbage collector (stack, data segment, and register
roots; collection refused only while a spawn/async worker runs
or after a foreign FFI thread has entered), because
string building otherwise leaks every intermediate concat and a
compiler-sized program exhausts memory. Strings are
`const char *` with length-prefixed NUL semantics: a NUL
byte in a literal, a `const`, a runtime-built string (for
example `chr(0)` joined into a str), or a `format()` result
records its byte length in a registry beside the allocation,
and concat, `len`, slice, contains, index, equality, print,
map keys, JSON, regex, and `bytes(...)` consult it, so NUL
strings survive assignment and those operations end to end.

## Bootstrap map and the fixed point

A fixed point is the point where the compiler, compiled by itself,
produces a compiler that compiles itself to the same output again.
For the emitter, this directory is there. The stages reached so
far:

| Stage | State |
|---|---|
| 0. Rust compiler (`src/`) | Builds `gw`; compiles and runs every `.gw` program, including all of this directory. The stage-1 bootstrap. |
| 1. Lexer in Gwejh Code | Done as a subset. Tokenizes its own source and every example; exact match on the fixture. |
| 2. Parser in Gwejh Code | Done for the surface grammar of one file. Byte-identical AST text against `gw ast` on the files `check.sh` lists, including its own source and the `emit/*.gw` modules. |
| 3. Checker in Gwejh Code | Done as a subset. Checks its own source and agrees with `gw check` on the cases above, with the holes listed under Checker. It also emits and runs through the emitter (bootstrap stage 3 probe). |
| 4. C emitter in Gwejh Code | Done for the subset above; the `emit-cases/` corpus matches `gw run` byte for byte through `cc`. |
| 5. Self-compilation | Done for the emitter: `emit.gw` (with `parselib.gw`/`lexlib.gw`) emits itself, `cc` builds compiler A, and A emits the same source again. |
| 6. Fixed point | Reached for the emitter: compiler B, built from A's output, emits C byte-identical to A's output (`bootstrap.sh` stage 2, hard-failing). |
| 7. Unified compiler | `gwc.gw` merges lexer, parser, checker, emitter, and driver into one program; A builds B from it (check + emit + `cc`, no Rust), and B/C emit byte-identical C for `gwc.gw` (`check-gwc.sh`, hard-failing). |

`lexlib.gw` builds its NUL character with `chr(0)` rather than
a `"\0"` literal, so the compiler sources contain no NUL `str`
literal and stage1.c matches stage2.c as well. Emitted
programs get length-prefixed NUL semantics for literal,
`const`, runtime-built, and `format()` strings alike.

What is not self-hosted: the Rust compiler remains the stage-1
bootstrap that produces the first compiler A (after that, `gwc`
rebuilds itself, `check-native.sh`), the native backend is
the embedded/companion payload or cc pathway above (the
embedded payload is an appended archive extracted to a
cache, not a compiler linked into gwc like the Rust
`gw` payload, and on the cc pathway static means musl
only with a musl cc present), the
runtime is the verified `emit/*.gw` template text rather
than `runtime/gw.c`, the standard library has no counterpart
directory, and the tools cover only part of their Rust
commands. The Wasm backend's
counterpart is the subset above, not the full Rust backend. The emitted compiler is still slower than the Rust runtime,
but chunk-list accumulation in the emitter, block-collected
lexer tokens, a memcpy `gw_join`, and a hash slot index for
map lookup cut it to roughly 41 s to emit `gwc.gw` and 18 s
to check it on the lab VPS (from 155 s and 111 s measured
just before, same session; one self-build stage took about
13 minutes after the 1.7.5 merge); the conservative GC scan
is now the dominant cost. The checker scripts' default per-stage bound
stays 1800 s (`GW_GWC_TIMEOUT_S` / `GW_NATIVE_TIMEOUT_S`) so
a loaded box does not flake the proof.
