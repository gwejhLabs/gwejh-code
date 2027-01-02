# Windows seed: POSIX inventory and porting order

Status: stages 1-2 of the port are done and proven. The
self-hosted emitter's runtime (`selfhost/emit/*.gw`
templates) now spells headers, shims, and random bytes for
Windows, and its TCP helpers go through a socket shim
(SOCKET handles, WSAPoll readiness, ioctlsocket
nonblocking, WSAGetLastError predicates) mirroring
`runtime/gw_platform.h`, the Rust path's Win32 runtime.
`selfhost/check-windows-emit.sh` is the proof: it emits a
probe program (hello/GC, random, file and atomic write,
make_dir, rename-over-existing, JSON, TCP loopback echo,
reactor with a nonblocking socket, spawn/await), checks
the Linux build byte-identically against `gw run`,
cross-links the same emitted C with MinGW-w64 into a
PE32+ `.exe` (imports WS2_32/ADVAPI32/KERNEL32/msvcrt,
winpthreads static), and runs it under Wine with exact
stdout. With `GW_WINDOWS_EMIT_SEED=1` it also cross-links
the checked-in seed C into `gwc.exe` and has that emit
`selfhost/gwc.gw` byte-identically to the seed under
Wine: the fixed point holds on Windows, so `gwc emit`
is real there. What is not ported is
named, not hidden: `run_cmd` subprocesses (stage 3) and
dlopen FFI/libssl (stage 4) return named errors on
Windows, and because `gwc` check/build/run spawn
subprocesses, they fail with the stage-3 message on
Windows until that stage lands; `gwc emit` is in-process
and works. The Rust `gw` path remains the full Windows
path meanwhile (`tools/check-windows-exe.sh`).

Linking an emitted program on Windows needs
`-pthread -Wl,-Bstatic -lwinpthread -Wl,-Bdynamic
-lws2_32 -ladvapi32` (plus `-lm`): the emitted runtime is
pthread-based, unlike the Rust runtime, and winpthreads
links statically so the `.exe` needs no extra DLL. MSVC
`cl` is not supported, as on the Rust path.

## The counted sites, before and after stages 1-2

`selfhost/check-seed-windows-inventory.sh` counts
call/include sites in the checked-in seed C. Roughly half
of every count is the emitter's runtime templates as
string literals inside `gwc` (the runtime spelled again
as text), and a site behind a `_WIN32` guard still counts,
because the POSIX branch remains for POSIX builds. The
total is therefore the surface a reader must account for,
not a blocker count; the table groups it and says what
each group does on Windows now. Counts are word-boundary
call sites: the earlier fixed-string count read the same
pre-port seed as 95 because it also matched `gw_tcp_poll(`
as `poll(` and `closesocket(` as `socket(`.

| Group | Before | After | On Windows now |
|---|---:|---:|---|
| Subprocess | fork 2, execvp 2, waitpid 4, pipe 6, kill 4 | same | Guarded out; `gw_run_cmd` returns code -2, "run_cmd unavailable on Windows yet (subprocess port pending)". Stage 3. |
| Readiness | poll 8, fcntl 22 | poll 4, fcntl 20 | TCP readiness is WSAPoll and nonblocking is ioctlsocket through the shim; the remaining poll is the shim's POSIX branch plus the run_cmd drain, the remaining fcntl is the shim's POSIX branch plus run_cmd. |
| Sockets | socket 6, setsockopt 8 | socket 4, setsockopt 8 | One shim spelling through a native-handle typedef (SOCKET on Windows, fd on POSIX), WSAStartup once, closesocket/recv/send semantics, sign-only handle validity. The other socket/setsockopt sites are the guarded https body. |
| Dynamic loading | dlopen 6, dlsym 3 | same | Guarded out; https and the sqlite FFI shim return their named unavailable errors. Stage 4. |
| Threads | pthread_create 4 | same | winpthreads, linked statically; spawn is thread-per-future because coroutines are compiled out on Windows. |
| Headers | unistd/poll/dlfcn/sys-wait/sys-socket/arpa-inet/netdb, 2 each | same | All but unistd are behind `#ifndef _WIN32`; winsock2.h/ws2tcpip.h/windows.h are included first on Windows. MinGW provides unistd.h. |
| **Total** | **89** | **81** | No counted site blocks a MinGW compile or link of the emitted runtime or the seed; the blockers left are functional (stages 3-4). |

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
emit are byte-exact instead of CRLF-translated. The
`setenv`/`unsetenv`/`getuid` externs `gwc` itself uses
are provided on Windows (`_putenv_s`, uid 0 for the
per-user payload cache name). MinGW already provided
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

3. **Subprocess**: `gw_run_cmd` needs CreateProcess +
   anonymous pipes + WaitForSingleObject, with the
   timeout kill going through a job object so the whole
   tree dies, mirroring `runtime/gw_platform.h`. The
   pipe drain cannot poll pipe handles on Windows; it
   needs reader threads or overlapped I/O. This is the
   largest remaining piece and the one `gwc`
   check/build/run depend on, so it blocks a Windows
   `gwc` that builds programs, not just emits them.
4. **Dynamic loading**: dlopen/dlsym ->
   LoadLibraryA/GetProcAddress for the FFI shim (sqlite)
   first, then a Windows libssl name list for https
   instead of the current stub error.
5. **Seed release proof**: the seed C already
   cross-links and its `gwc.exe` already re-emits the
   seed byte-identically under Wine
   (`GW_WINDOWS_EMIT_SEED=1` in CI). What remains is the
   native leg: a `seed-windows` CI job that builds the
   seed with the runner's MinGW gcc, runs the fixture,
   and checks the fixed point on a real Windows runner,
   plus the payload question (the embedded TinyCC/musl
   payload is Linux x86-64 only, so a Windows `gwc`
   needs a system cc beside it until that is answered).
   Only then is a Windows `gwc-seed` release archive
   honest.

Each stage lands in the `selfhost/emit/*.gw` templates,
then the seed is refreshed (`selfhost/update-seed.sh`)
so the fixed point and this inventory stay true.
