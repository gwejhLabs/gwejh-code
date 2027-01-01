#!/bin/sh
# Prove runtime/gw_platform.h, the stage-1 POSIX -> Win32
# abstraction layer (dlopen, sockets, threads, subprocesses):
#
#   1. Native: compile runtime/gw_platform_test.c with $CC
#      (default cc) under -Wall -Wextra -Werror and run it.
#      It dlopens, runs two threads over a mutex+cond, echoes
#      over a loopback socket through the wrappers, and spawns
#      itself with pipes, a wait timeout, and a kill.
#   2. Windows branch: with a MinGW cross compiler
#      (x86_64-w64-mingw32-gcc) the same test is cross-compiled
#      to a .exe and run under Wine when Wine is present;
#      compile-only otherwise, and said so. Without MinGW the
#      _WIN32 branch is compiled and run against stub Win32
#      headers with the real API signatures (the
#      check-seed-xplat.sh pattern): the stubs fail every call
#      gracefully and record the CreateProcess command line,
#      so the quoting rules are asserted exactly. That proves
#      the branch compiles and its logic runs, not that a real
#      Windows toolchain accepts the whole runtime; the rest
#      of runtime/gw.c is still POSIX (see the header comment
#      in gw_platform.h for the remaining list).
#
# Usage: sh tools/check-platform.sh
set -eu
cd "$(dirname "$0")/.."

cc=${CC:-cc}
command -v "$cc" > /dev/null 2>&1 || {
    echo "check-platform FAIL: cc '$cc' not found (set CC)" >&2
    exit 1
}

work=$(mktemp -d "${TMPDIR:-/tmp}/gw-platform.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

run_bounded() {
    if command -v timeout > /dev/null 2>&1; then
        timeout -k 5 120 "$@"
    else
        "$@"
    fi
}

# 1. Native build and run.
run_bounded "$cc" -std=c99 -Wall -Wextra -Werror -O2 \
    -Iruntime runtime/gw_platform_test.c \
    -o "$work/gw_platform_test" -pthread -ldl
run_bounded "$work/gw_platform_test"
echo "check-platform native ok ($cc)"

# 2. Windows branch.
mingw=$(command -v x86_64-w64-mingw32-gcc || true)
if [ -n "$mingw" ]; then
    run_bounded "$mingw" -std=c99 -Wall -Wextra -Werror -O2 \
        -Iruntime runtime/gw_platform_test.c \
        -o "$work/gw_platform_test.exe" -lws2_32
    echo "check-platform mingw compile ok ($mingw)"
    if command -v wine > /dev/null 2>&1; then
        run_bounded wine "$work/gw_platform_test.exe"
        echo "check-platform mingw+wine run ok"
    else
        echo "check-platform: no wine; the .exe was not run"
    fi
    exit 0
fi

echo "check-platform: no MinGW cross compiler;" \
     "checking the _WIN32 branch against stub Win32 headers"
mkdir "$work/stubs"
cat > "$work/stubs/winsock2.h" <<'EOF'
/* Stub Winsock2: real signatures, failing implementations
   (in the generated stub.c). Only what gw_platform.h uses. */
#ifndef GW_STUB_WINSOCK2_H
#define GW_STUB_WINSOCK2_H
#include <stdint.h>
typedef uintptr_t SOCKET;
typedef unsigned long DWORD;
typedef unsigned short WORD;
typedef unsigned long ULONG;
typedef unsigned long u_long;
typedef int INT;
#define INVALID_SOCKET ((SOCKET)~0)
#define SOCKET_ERROR (-1)
#define MAKEWORD(a, b) ((WORD)(((a) & 0xff) | (((b) & 0xff) << 8)))
#define FIONBIO 0x8004667eL
#define WSAEWOULDBLOCK 10035
#define POLLRDNORM 0x0100
#define POLLRDBAND 0x0200
#define POLLIN (POLLRDNORM | POLLRDBAND)
#define POLLOUT 0x0010
#define POLLERR 0x0001
#define POLLHUP 0x0002
#define POLLNVAL 0x0004
typedef struct { WORD wVersion; WORD wHighVersion; char pad[512]; }
    WSADATA;
typedef struct { SOCKET fd; short events; short revents; } WSAPOLLFD;
int WSAStartup(WORD, WSADATA *);
int WSAGetLastError(void);
SOCKET socket(int, int, int);
int closesocket(SOCKET);
int ioctlsocket(SOCKET, long, unsigned long *);
int send(SOCKET, const char *, int, int);
int recv(SOCKET, char *, int, int);
int WSAPoll(WSAPOLLFD *, ULONG, INT);
#endif
EOF
cat > "$work/stubs/ws2tcpip.h" <<'EOF'
#ifndef GW_STUB_WS2TCPIP_H
#define GW_STUB_WS2TCPIP_H
#include <winsock2.h>
#endif
EOF
cat > "$work/stubs/windows.h" <<'EOF'
/* Stub Win32: real signatures, failing implementations. */
#ifndef GW_STUB_WINDOWS_H
#define GW_STUB_WINDOWS_H
#include <stddef.h>
#include <stdint.h>
typedef unsigned long DWORD;
typedef int BOOL;
typedef void *HANDLE;
typedef void *HMODULE;
typedef void *LPVOID;
typedef const char *LPCSTR;
typedef char *LPSTR;
typedef intptr_t (*FARPROC)(void);
#define WINAPI
#define TRUE 1
#define FALSE 0
#define INFINITE 0xffffffffUL
#define WAIT_OBJECT_0 0UL
#define WAIT_TIMEOUT 258UL
#define HANDLE_FLAG_INHERIT 1UL
#define STARTF_USESTDHANDLES 0x100UL
#define CREATE_NEW_PROCESS_GROUP 0x200UL
#define FORMAT_MESSAGE_FROM_SYSTEM 0x1000UL
#define FORMAT_MESSAGE_IGNORE_INSERTS 0x200UL
typedef struct { void *ptr; } SRWLOCK;
#define SRWLOCK_INIT { 0 }
typedef struct { void *ptr; } CONDITION_VARIABLE;
#define CONDITION_VARIABLE_INIT { 0 }
typedef struct {
    DWORD nLength;
    void *lpSecurityDescriptor;
    BOOL bInheritHandle;
} SECURITY_ATTRIBUTES;
typedef struct {
    DWORD cb;
    LPSTR lpReserved;
    LPSTR lpDesktop;
    LPSTR lpTitle;
    DWORD dwFlags;
    HANDLE hStdInput;
    HANDLE hStdOutput;
    HANDLE hStdError;
} STARTUPINFOA;
typedef struct {
    HANDLE hProcess;
    HANDLE hThread;
    DWORD dwProcessId;
    DWORD dwThreadId;
} PROCESS_INFORMATION;
/* The command line the last stub CreateProcessA received. */
extern char gw_stub_last_cmdline[4096];
DWORD GetLastError(void);
DWORD FormatMessageA(DWORD, const void *, DWORD, DWORD, LPSTR,
                     DWORD, void *);
void Sleep(DWORD);
HMODULE GetModuleHandleA(LPCSTR);
HMODULE LoadLibraryA(LPCSTR);
FARPROC GetProcAddress(HMODULE, LPCSTR);
BOOL FreeLibrary(HMODULE);
HANDLE CreateThread(void *, size_t, DWORD (WINAPI *)(LPVOID),
                    LPVOID, DWORD, DWORD *);
DWORD WaitForSingleObject(HANDLE, DWORD);
BOOL CloseHandle(HANDLE);
DWORD GetCurrentThreadId(void);
void InitializeSRWLock(SRWLOCK *);
void AcquireSRWLockExclusive(SRWLOCK *);
BOOL TryAcquireSRWLockExclusive(SRWLOCK *);
void ReleaseSRWLockExclusive(SRWLOCK *);
void InitializeConditionVariable(CONDITION_VARIABLE *);
BOOL SleepConditionVariableSRW(CONDITION_VARIABLE *, SRWLOCK *,
                               DWORD, unsigned long);
void WakeConditionVariable(CONDITION_VARIABLE *);
void WakeAllConditionVariable(CONDITION_VARIABLE *);
BOOL CreatePipe(HANDLE *, HANDLE *, SECURITY_ATTRIBUTES *, DWORD);
BOOL SetHandleInformation(HANDLE, DWORD, DWORD);
BOOL CreateProcessA(LPCSTR, LPSTR, void *, void *, BOOL, DWORD,
                    void *, LPCSTR, STARTUPINFOA *,
                    PROCESS_INFORMATION *);
BOOL TerminateProcess(HANDLE, unsigned int);
BOOL GetExitCodeProcess(HANDLE, DWORD *);
BOOL ReadFile(HANDLE, void *, DWORD, DWORD *, void *);
BOOL WriteFile(HANDLE, const void *, DWORD, DWORD *, void *);
#endif
EOF
cat > "$work/stub.c" <<'EOF'
#include <string.h>
#include <winsock2.h>
#include <windows.h>
char gw_stub_last_cmdline[4096];
static DWORD last_error = 126; /* ERROR_MOD_NOT_FOUND */
DWORD GetLastError(void) { return last_error; }
DWORD FormatMessageA(DWORD f, const void *s, DWORD e, DWORD l,
                     LPSTR buf, DWORD cap, void *args) {
    const char *msg = "stub: module not found\r\n";
    size_t n = strlen(msg);
    (void)f; (void)s; (void)e; (void)l; (void)args;
    if (n >= cap) n = cap - 1;
    memcpy(buf, msg, n);
    buf[n] = '\0';
    return (DWORD)n;
}
void Sleep(DWORD ms) { (void)ms; }
HMODULE GetModuleHandleA(LPCSTR n) { (void)n; return (HMODULE)1; }
HMODULE LoadLibraryA(LPCSTR n) { (void)n; return NULL; }
FARPROC GetProcAddress(HMODULE m, LPCSTR n) {
    (void)m; (void)n; return NULL;
}
BOOL FreeLibrary(HMODULE m) { (void)m; return TRUE; }
HANDLE CreateThread(void *a, size_t s, DWORD (*fn)(LPVOID),
                    LPVOID p, DWORD f, DWORD *id) {
    (void)a; (void)s; (void)fn; (void)p; (void)f; (void)id;
    return NULL;
}
DWORD WaitForSingleObject(HANDLE h, DWORD ms) {
    (void)h; (void)ms; return WAIT_OBJECT_0;
}
BOOL CloseHandle(HANDLE h) { (void)h; return TRUE; }
DWORD GetCurrentThreadId(void) { return 42; }
void InitializeSRWLock(SRWLOCK *m) { m->ptr = NULL; }
void AcquireSRWLockExclusive(SRWLOCK *m) { (void)m; }
BOOL TryAcquireSRWLockExclusive(SRWLOCK *m) { (void)m; return TRUE; }
void ReleaseSRWLockExclusive(SRWLOCK *m) { (void)m; }
void InitializeConditionVariable(CONDITION_VARIABLE *c) {
    c->ptr = NULL;
}
BOOL SleepConditionVariableSRW(CONDITION_VARIABLE *c, SRWLOCK *m,
                               DWORD ms, unsigned long f) {
    (void)c; (void)m; (void)ms; (void)f; return TRUE;
}
void WakeConditionVariable(CONDITION_VARIABLE *c) { (void)c; }
void WakeAllConditionVariable(CONDITION_VARIABLE *c) { (void)c; }
BOOL CreatePipe(HANDLE *read_end, HANDLE *write_end,
                SECURITY_ATTRIBUTES *sa, DWORD size) {
    (void)sa; (void)size;
    *read_end = (HANDLE)2;
    *write_end = (HANDLE)3;
    return TRUE;
}
BOOL SetHandleInformation(HANDLE h, DWORD mask, DWORD flags) {
    (void)h; (void)mask; (void)flags; return TRUE;
}
BOOL CreateProcessA(LPCSTR app, LPSTR cmd, void *pa, void *ta,
                    BOOL inherit, DWORD flags, void *env,
                    LPCSTR cwd, STARTUPINFOA *si,
                    PROCESS_INFORMATION *pi) {
    (void)app; (void)pa; (void)ta; (void)inherit; (void)flags;
    (void)env; (void)cwd; (void)si;
    strncpy(gw_stub_last_cmdline, cmd,
            sizeof gw_stub_last_cmdline - 1);
    pi->hProcess = (HANDLE)4;
    pi->hThread = (HANDLE)5;
    pi->dwProcessId = 1234;
    pi->dwThreadId = 1235;
    return TRUE;
}
BOOL TerminateProcess(HANDLE h, unsigned int code) {
    (void)h; (void)code; return TRUE;
}
BOOL GetExitCodeProcess(HANDLE h, DWORD *code) {
    (void)h; *code = 7; return TRUE;
}
BOOL ReadFile(HANDLE h, void *buf, DWORD len, DWORD *n, void *ov) {
    (void)h; (void)buf; (void)len; (void)ov; *n = 0; return TRUE;
}
BOOL WriteFile(HANDLE h, const void *buf, DWORD len, DWORD *n,
               void *ov) {
    (void)h; (void)buf; (void)ov; *n = len; return TRUE;
}
int WSAStartup(WORD v, WSADATA *d) { (void)v; (void)d; return 0; }
int WSAGetLastError(void) { return WSAEWOULDBLOCK; }
SOCKET socket(int f, int t, int p) {
    (void)f; (void)t; (void)p; return INVALID_SOCKET;
}
int closesocket(SOCKET s) { (void)s; return 0; }
int ioctlsocket(SOCKET s, long cmd, unsigned long *arg) {
    (void)s; (void)cmd; (void)arg; return 0;
}
int send(SOCKET s, const char *b, int n, int f) {
    (void)s; (void)b; (void)f; return n;
}
int recv(SOCKET s, char *b, int n, int f) {
    (void)s; (void)b; (void)n; (void)f; return SOCKET_ERROR;
}
int WSAPoll(WSAPOLLFD *fds, ULONG n, INT ms) {
    (void)fds; (void)n; (void)ms; return 0;
}
EOF
cat > "$work/probe.c" <<'EOF'
#include <stdio.h>
#include <string.h>
#include "gw_platform.h"

static int failures;
#define CHECK(cond, msg)                                       \
    do {                                                       \
        if (!(cond)) {                                         \
            fprintf(stderr, "FAIL %s\n", msg);                 \
            failures++;                                        \
        }                                                      \
    } while (0)

static void *noop_main(void *arg) { return arg; }

int main(void) {
    gw_plat_thread thread;
    gw_plat_mutex mutex = GW_PLAT_MUTEX_INIT;
    gw_plat_cond cond = GW_PLAT_COND_INIT;
    gw_plat_process proc;
    gw_plat_pipes pipes;
    gw_plat_pollfd pfd;
    char *argv[6];
    const char *want =
        "prog \"a b\" \"say \\\"hi\\\"\" back\\ \"\"";

    CHECK(gw_plat_socket_init() == 0, "WSAStartup stub");
    CHECK(gw_plat_dl_open("no-such.dll") == NULL,
          "LoadLibraryA failure is NULL");
    CHECK(gw_plat_dl_error() != NULL, "dl_error text");
    CHECK(gw_plat_dl_sym(NULL, "x") == NULL, "dl_sym NULL lib");
    CHECK(gw_plat_socket_create(2, 1, 0) ==
              GW_PLAT_INVALID_SOCKET,
          "socket failure is invalid");
    CHECK(gw_plat_socket_would_block(gw_plat_socket_error()),
          "would_block maps WSAEWOULDBLOCK");
    pfd.fd = 123;
    pfd.events = GW_PLAT_POLLIN;
    pfd.revents = 0;
    CHECK(gw_plat_socket_poll(&pfd, 1, 0) == 0, "WSAPoll stub");
    CHECK(gw_plat_thread_create(&thread, noop_main, NULL) == -1,
          "CreateThread failure is -1");
    gw_plat_mutex_init(&mutex);
    gw_plat_mutex_lock(&mutex);
    gw_plat_cond_init(&cond);
    gw_plat_cond_wait(&cond, &mutex);
    gw_plat_cond_signal(&cond);
    gw_plat_cond_broadcast(&cond);
    gw_plat_mutex_unlock(&mutex);
    CHECK(gw_plat_mutex_trylock(&mutex) == 0, "trylock stub");
    gw_plat_mutex_unlock(&mutex);
    gw_plat_cond_destroy(&cond);
    gw_plat_mutex_destroy(&mutex);

    argv[0] = "prog";
    argv[1] = "a b";
    argv[2] = "say \"hi\"";
    argv[3] = "back\\";
    argv[4] = "";
    argv[5] = NULL;
    CHECK(gw_plat_spawn(argv, 1, &proc, &pipes) == 0,
          "spawn through stub CreateProcessA");
    if (strcmp(gw_stub_last_cmdline, want) != 0) {
        fprintf(stderr, "FAIL cmdline: got [%s] want [%s]\n",
                gw_stub_last_cmdline, want);
        failures++;
    }
    CHECK(gw_plat_pipe_write(pipes.in_fd, "x", 1) == 1,
          "pipe write stub");
    CHECK(gw_plat_pipe_read(pipes.out_fd, argv, 1) == 0,
          "pipe read EOF stub");
    gw_plat_pipe_close(pipes.in_fd);
    gw_plat_pipe_close(pipes.out_fd);
    gw_plat_pipe_close(pipes.err_fd);
    CHECK(gw_plat_process_kill(&proc) == 0, "kill stub");
    CHECK(gw_plat_process_wait(&proc, 1000) == 1 &&
              proc.exit_code == 7,
          "wait stub exit code");
    gw_plat_process_close(&proc);
    gw_plat_sleep_ms(1);
    if (failures) return 1;
    printf("gw_platform win32-stub probe ok\n");
    return 0;
}
EOF
run_bounded "$cc" -std=c99 -Wall -Wextra -Werror -O2 \
    -D_WIN32 -I"$work/stubs" -Iruntime \
    "$work/probe.c" "$work/stub.c" -o "$work/probe"
run_bounded "$work/probe"
echo "check-platform ok: native run passed; _WIN32 branch" \
     "compiled and ran against stub Win32 headers" \
     "(no MinGW on this machine, so no real .exe proof)"
