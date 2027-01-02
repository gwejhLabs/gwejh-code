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
claiming the build. The remaining stage is the native
seed release proof below; the Rust `gw` path remains the
full Windows path meanwhile
(`tools/check-windows-exe.sh`).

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
| **Total** | **89** | **87** | No counted site blocks a MinGW compile or link of the emitted runtime or the seed; the blocker left is functional (stage 4). The stage-3 threads raised the count from the stages 1-2 reading of 81. |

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

## Remaining stages, in order

5. **Seed release proof**: the seed C already
   cross-links and its `gwc.exe` already re-emits the
   seed byte-identically and checks programs through its
   checker subprocess under Wine
   (`GW_WINDOWS_EMIT_SEED=1` in CI); build/run there
   still need a Windows cc, which the cross Wine PATH
   does not provide. What remains is the native leg: a
   `seed-windows` CI job that builds the seed with the
   runner's MinGW gcc, runs the fixture, checks the
   fixed point and a build/run on a real Windows runner,
   plus the payload question (the embedded TinyCC/musl
   payload is Linux x86-64 only, so a Windows `gwc`
   needs a system cc beside it until that is answered).
   Only then is a Windows `gwc-seed` release archive
   honest.

Each stage lands in the `selfhost/emit/*.gw` templates,
then the seed is refreshed (`selfhost/update-seed.sh`)
so the fixed point and this inventory stay true.
