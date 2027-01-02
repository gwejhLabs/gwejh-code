# Windows seed: POSIX inventory and porting order

Status: stages 1-4 of the port are done and proven. The
self-hosted emitter's runtime (`selfhost/emit/*.gw`
templates) now spells headers, shims, and random bytes for
Windows, its TCP helpers go through a socket shim
(SOCKET handles, WSAPoll readiness, ioctlsocket
nonblocking, WSAGetLastError predicates), `run_cmd`
subprocesses are CreateProcess + anonymous pipes + a job
object, and dynamic loading is `gw_dl_open`/`gw_dl_sym`
(dlopen/dlsym on POSIX, LoadLibraryA/GetProcAddress on
Windows) behind the sqlite FFI shim and the libssl https
loader, all mirroring `runtime/gw_platform.h` and
`runtime/gw.c`, the Rust path's Win32 runtime.
`selfhost/check-windows-emit.sh` is the proof: it emits a
probe program (hello/GC, random, file and atomic write,
make_dir, rename-over-existing, JSON, TCP loopback echo,
reactor with a nonblocking socket, spawn/await), checks
the Linux build byte-identically against `gw run`,
cross-links the same emitted C with MinGW-w64 into a
PE32+ `.exe` (imports WS2_32/ADVAPI32/KERNEL32/msvcrt,
winpthreads static), and runs it under Wine with exact
stdout. A dynamic-loading probe proves stage 4: with
`GW_LIBSSL`/`GW_LIBSQLITE3` naming missing libraries both
platforms print the same named unavailable errors, and
with stub libraries built by the script from one C source
(a one-row sqlite3, a plaintext libssl over the connected
socket -- the loader, symbol set, and https plumbing, not
TLS crypto) sql round-trips a bound value and `https_get`
returns the stub server's body, byte-identical on Linux
(env-named `.so`) and under Wine (env-named `.dll`, and
again with no env, the stubs beside the `.exe` under the
default names `libssl-3-x64.dll`/`sqlite3.dll`; the https
name list is `libssl-3-x64.dll`, `libssl-3.dll`,
`libssl-1_1-x64.dll`, `libeay32.dll`, mirroring the Rust
runtime). A second probe spawns itself through `run_cmd`
(argv quoting, exit/stderr capture, missing/empty 127/-2,
stdin, caps, 200 KB drain/echo, environment, timeout
with partial output, grandchild tree kill) with stdout
byte-identical on Linux and under Wine. With
`GW_WINDOWS_EMIT_SEED=1` it also cross-links the
checked-in seed C into `gwc.exe` and has that emit
`selfhost/gwc.gw` byte-identically to the seed under
Wine (the fixed point holds on Windows) and check a good
program through its checker subprocess while refusing a
bad one. `gwc build`/`run` spawn a system cc (`gcc` by
default on Windows, with the winpthread/Winsock link
flags and a `.exe` default output; the Linux payload is
skipped there): with a Windows cc in the Wine PATH the
script builds and runs a program, and without one it
asserts the named gcc/127 spawn failure instead of
claiming the build. Stage 5, the native seed release
proof, is wired up below and runner-pending: until its
first green run on a real Windows runner, the Rust `gw`
path remains the proven full Windows path
(`tools/check-windows-exe.sh`) and no Windows seed
archive is claimed.

Linking an emitted program on Windows needs
`-pthread -Wl,-Bstatic -lwinpthread -Wl,-Bdynamic
-lws2_32 -ladvapi32` (plus `-lm`): the emitted runtime is
pthread-based, unlike the Rust runtime, and winpthreads
links statically so the `.exe` needs no extra DLL. MSVC
`cl` is not supported, as on the Rust path.

## The counted sites, before and after stages 1-4

`selfhost/check-seed-windows-inventory.sh` counts
call/include sites in the checked-in seed C. Roughly half
of every count is the emitter's runtime templates as
string literals inside `gwc` (the runtime spelled again
as text), and a site behind a `_WIN32` guard still counts,
because the POSIX branch remains for POSIX builds. The
total is therefore the surface a reader must account for,
not a blocker count; the table groups it and says what
each group does on Windows now. Stage 3 raised the total
again: the drain/feed reader threads are three more
`pthread_create` sites, counted twice each (template
literal plus emitted runtime). Counts are word-boundary
call sites: the earlier fixed-string count read the same
pre-port seed as 95 because it also matched `gw_tcp_poll(`
as `poll(` and `closesocket(` as `socket(`.

| Group | Before | After | On Windows now |
|---|---:|---:|---|
| Subprocess | fork 2, execvp 2, waitpid 4, pipe 6, kill 4 | same | The POSIX branch; Windows is CreateProcessA on a CommandLineToArgvW-quoted command line, anonymous pipes drained/fed by reader/writer threads, WaitForSingleObject under one deadline, and a job object (created suspended, kill-on-close, cleared before release) so the timeout kill ends the whole tree. A program that cannot start gives 127, empty argv -2, a timeout -1 with partial output, like POSIX; there is no 128 + signal case. |
| Readiness | poll 8, fcntl 22 | poll 4, fcntl 20 | TCP readiness is WSAPoll and nonblocking is ioctlsocket through the shim; the remaining poll/fcntl are the shim's POSIX branch plus the POSIX run_cmd drain. Windows pipe HANDLEs cannot be polled, so the drain is threads, not poll. |
| Sockets | socket 6, setsockopt 8 | socket 4, setsockopt 8 | One shim spelling through a native-handle typedef (SOCKET on Windows, fd on POSIX), WSAStartup once, closesocket/recv/send semantics, sign-only handle validity. The other socket/setsockopt sites are the guarded https body. |
| Dynamic loading | dlopen 6, dlsym 3 | dlopen 2, dlsym 2 | One shim spelling (`gw_dl_open`/`gw_dl_sym`: dlopen/dlsym on POSIX, LoadLibraryA/GetProcAddress on Windows) for the sqlite FFI shim and the https libssl loader, each with its platform name list; a missing library gives the same named error on both. The two counted sites are the shim's POSIX branch, as template literal plus emitted runtime. |
| Threads | pthread_create 4 | pthread_create 10 | winpthreads, linked statically; spawn is thread-per-future because coroutines are compiled out on Windows, and the Windows run_cmd drain/feed are three more threads (counted as template literal plus emitted runtime). The drain buffers use the real C allocator, so a reader thread never latches the GC foreign-thread flag. |
| Headers | unistd/poll/dlfcn/sys-wait/sys-socket/arpa-inet/netdb, 2 each | same | All but unistd are behind `#ifndef _WIN32`; winsock2.h/ws2tcpip.h/windows.h are included first on Windows. MinGW provides unistd.h. |
| **Total** | **89** | **82** | No counted site blocks a MinGW compile or link of the emitted runtime or the seed, and no feature is guarded out on Windows any more; what remains is the stage-5 native release proof, wired up and runner-pending. The stage-3 threads raised the count from the stages 1-2 reading of 81 to 87; stage 4's one dl shim brought it to 82. |

Also ported, from the previously uncounted list:
`/dev/urandom` reads are now `gw_random_bytes`
(RtlGenRandom/SystemFunction036 from advapi32 on
Windows); `realpath` is `gw_realpath` (`_fullpath` plus
an existence check, so a missing PATH candidate still
fails); `mkdir` arity, `fsync` (`_commit`), `fchmod`
(no-op, with the read-only bit applied after the atomic
rename, mirroring the native runtime), and
rename-over-existing (`MoveFileExA` with
REPLACE_EXISTING) are shims; `home_dir` falls back to
`USERPROFILE`, `temp_dir` to `TEMP`/`TMP`, `make_dir`
splits on backslash, and the standard streams are set to
binary mode in main so printed output and redirected
emit are byte-exact instead of CRLF-translated. The `setenv`/`unsetenv`/`getuid` externs `gwc` itself uses
are provided on Windows (`_putenv_s`, uid 0 for the
per-user payload cache name), and the driver helpers
`gwejh_gw_is_windows`/`gwejh_gw_write_stderr` let `gwc`
pick the Windows cc/link/output spellings and write
diagnostics to the real stderr (appending to
`/dev/stderr` missed the redirected pipe under MinGW). MinGW already provided
`clock_gettime`, `nanosleep`, dirent, the stat family,
and `getaddrinfo`; `sysconf`/`mmap`/`mprotect` sit in
the coroutine branch, which is compiled out on Windows.

Already guarded before this port, still true: the GC
root scan (`GetCurrentThreadStackLimits` + writable PE
sections), `GetModuleFileNameA` exe path and `;` PATH
splitting, and epoll as a Linux-only reactor branch
(the reactor falls back to the shim poll elsewhere,
WSAPoll on Windows).

## Stage 5: native seed release proof (runner-pending)

The native leg is wired up; its first green run is the
proof, not this file. `seed-build.sh` no longer refuses
native Windows: under Git Bash/MSYS2 it builds the plain
`gwc.exe` with a system cc (MinGW-w64 `gcc` by default,
`clang` through `CC`, MSVC `cl` refused by name), links
the seed with the same flags `gwc` passes for an emitted
program (`-std=c99`, winpthreads static, `-lws2_32
-ladvapi32`), and runs the same gates as on Linux: the
seed-built `gwc.exe` checks `selfhost/gwc.gw` and
re-emits the seed byte-identically, builds itself, the
new `gwc.exe` re-emits byte-identically again, and the
fixture checks, builds, and runs printing 12503, with
failing `gw`/`cargo`/`rustc` shims first on `PATH` so no
Rust can slip in. Paths handed to `gwc.exe` (its `-o`
output, `GW_CACHE_DIR`) are spelled with `cygpath -w`,
because a Git Bash `/tmp` path inside an environment
variable is not a path a native `.exe` can open.

The `seed-windows` CI job runs exactly that on
`windows-latest` with the runner's MinGW gcc
(`CC=gcc sh selfhost/seed-build.sh ./gwc.exe
--no-payload`), then uses the produced `gwc.exe` the way
a user would: check/run/build the fixture and
`examples/stock.gw` through that gcc with exact stdout,
assert the PE imports carry no `libwinpthread-1.dll`,
probe the GC root scan, and recount this inventory. The
plain `gwc.exe` is packaged as a CI artifact
(`gwc-seed-windows-x86_64.zip`, seed and SHA-256 sums
included) only after those steps pass in the same job.

The release workflow carries the matching
`windows-x86_64-gwc-seed` leg under the same gate as the
arm64/macOS seed legs, fail-closed: packaging follows
the fixed-point proof and fixture smoke on that
release's Windows runner, and the release job needs
every leg, so a red Windows leg blocks the release
instead of publishing an unverified archive. An archive
in a release is therefore the runner evidence; until
the first green `seed-windows` run (and, for the
archive, the first release whose Windows leg passed),
Windows seed stays runner-pending and is not claimed.

## Payload on Windows: system cc, for now

There is no Windows payload, and `seed-build.sh` says so
by name: `--payload`, `--no-cc`, and `--from-gwc` refuse
on Windows, the default build there is the plain
`gwc.exe`, and its `build`/`run` use a system cc at use
time (MinGW-w64 `gcc` or `clang`). Do not read the Linux
payload story across: the embedded/companion
TinyCC/musl payload is Linux x86-64 only.

The options were weighed, not assumed:

- **System cc (chosen).** The runner and a typical
  MinGW-w64 install already provide `gcc`; `gwc` spawns
  it with the link flags above and produces a normal
  dynamic `.exe` needing no extra DLL. The cost is real:
  a Windows user must install MinGW-w64 or clang before
  `gwc build`/`run` work, where the Linux x86-64 `gwc`
  needs nothing beside itself.
- **TinyCC Windows payload (not a drop-in).** TinyCC
  itself targets Windows PE, but the emitted C includes
  `windows.h`, `winsock2.h`, `pthread.h`, `unistd.h`,
  and `dirent.h` and links winpthreads statically plus
  `ws2_32`/`advapi32`. TinyCC's bundled Win32 headers
  and import definitions cover only part of that
  surface and none of winpthreads, so a payload would
  have to ship MinGW headers, crt objects, import
  libraries, and a static winpthreads beside `tcc.exe`
  -- most of a MinGW sysroot, with its licensing and
  size, driven by a compiler whose PE linker does not
  take the `-Wl,-Bstatic` spelling the link relies on.
  The vendored TinyCC is also an old snapshot
  (0.9.27, see `vendor/README.md`). This becomes
  plausible only after the emitted runtime drops
  pthread on Windows (Win32 threads/locks instead) or a
  maintained TinyCC fork proves the full emitted
  surface; neither has happened, so no TinyCC Windows
  payload is claimed or shipped.
- **Bundled MinGW gcc subset (rejected for now).**
  Shipping the compiler that already works means
  redistributing GCC binaries and their sources under
  the GPL, at a size that dwarfs `gwc.exe`, to save the
  user one install. Not worth it while the system-cc
  route is the documented one.

So the honest Windows shape matches Linux arm64 and
macOS: plain seed-built compiler, system cc for
`build`/`run`, payload only on Linux x86-64.

Each stage lands in the `selfhost/emit/*.gw` templates,
then the seed is refreshed (`selfhost/update-seed.sh`)
so the fixed point and this inventory stay true.
