#!/bin/sh
# Prove runtime/gw_platform.h, the stage 1-2 POSIX -> Win32
# abstraction layer (dlopen, sockets, threads, subprocesses,
# once/TLS, time, files, terminal, reactor, job objects):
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
#      Windows toolchain accepts it. runtime/gw.c itself is
#      also compiled (not linked or run) under _WIN32 against
#      the same stubs, and natively with the tools/native.sh
#      flags, so a POSIX call creeping back into the runtime
#      fails here.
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
run_bounded "$cc" -std=c99 -D_GNU_SOURCE \
    -D_POSIX_C_SOURCE=200809L -Wall -Wextra -Werror -O2 \
    -Iruntime runtime/gw_platform_test.c \
    -o "$work/gw_platform_test" -pthread -ldl
run_bounded "$work/gw_platform_test"
echo "check-platform native ok ($cc)"
# The whole runtime compiles natively with the native.sh flags
# (plain -O2 trips a pre-existing assembler CFI issue in the
# regex section, unrelated to the platform layer).
run_bounded "$cc" -std=c99 -Os -Wall -Wextra -Werror \
    -fno-pie -fno-pic -ffunction-sections -fdata-sections \
    -fno-asynchronous-unwind-tables \
    -Iruntime -c runtime/gw.c -o "$work/gw-native.o"
echo "check-platform gw.c native compile ok"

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
#define AF_UNSPEC 0
#define AF_INET 2
#define SOCK_STREAM 1
#define SOL_SOCKET 0xffff
#define SO_REUSEADDR 0x0004
#define SO_RCVTIMEO 0x1006
#define SO_SNDTIMEO 0x1005
#define SO_ERROR 0x1007
#define INADDR_ANY 0UL
#define WSAEINTR 10004
#define WSAEINPROGRESS 10036
struct in_addr { unsigned long s_addr; };
struct sockaddr { unsigned short sa_family; char sa_data[14]; };
struct sockaddr_in {
    short sin_family;
    unsigned short sin_port;
    struct in_addr sin_addr;
    char sin_zero[8];
};
struct addrinfo {
    int ai_flags, ai_family, ai_socktype, ai_protocol;
    size_t ai_addrlen;
    char *ai_canonname;
    struct sockaddr *ai_addr;
    struct addrinfo *ai_next;
};
int getaddrinfo(const char *, const char *,
                const struct addrinfo *, struct addrinfo **);
void freeaddrinfo(struct addrinfo *);
int bind(SOCKET, const struct sockaddr *, int);
int listen(SOCKET, int);
SOCKET accept(SOCKET, struct sockaddr *, int *);
int connect(SOCKET, const struct sockaddr *, int);
int setsockopt(SOCKET, int, int, const char *, int);
int getsockopt(SOCKET, int, int, char *, int *);
int getsockname(SOCKET, struct sockaddr *, int *);
unsigned short htons(unsigned short);
unsigned short ntohs(unsigned short);
unsigned long htonl(unsigned long);
unsigned long ntohl(unsigned long);
void WSASetLastError(int);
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
typedef void *PVOID;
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
/* Stage 2 surface. */
typedef uintptr_t ULONG_PTR;
typedef unsigned long *PULONG_PTR;
#define ERROR_TIMEOUT 1460UL
#define ERROR_BROKEN_PIPE 109UL
#define ERROR_ALREADY_EXISTS 183UL
#define ERROR_FILE_EXISTS 80UL
#define INVALID_FILE_ATTRIBUTES 0xffffffffUL
#define INVALID_HANDLE_VALUE ((HANDLE)-1)
#define CREATE_SUSPENDED 0x4UL
#define TLS_OUT_OF_INDEXES 0xffffffffUL
#define STD_INPUT_HANDLE ((DWORD)-10)
#define ENABLE_PROCESSED_INPUT 0x1UL
#define ENABLE_LINE_INPUT 0x2UL
#define ENABLE_ECHO_INPUT 0x4UL
#define ENABLE_VIRTUAL_TERMINAL_INPUT 0x200UL
#define FILE_ATTRIBUTE_READONLY 0x1UL
#define FILE_ATTRIBUTE_DIRECTORY 0x10UL
#define FILE_ATTRIBUTE_NORMAL 0x80UL
#define GENERIC_WRITE 0x40000000UL
#define CREATE_NEW 1UL
#define MOVEFILE_REPLACE_EXISTING 0x1UL
#define MOVEFILE_WRITE_THROUGH 0x8UL
#define MEM_COMMIT 0x1000UL
#define MEM_RESERVE 0x2000UL
#define MEM_RELEASE 0x8000UL
#define PAGE_NOACCESS 0x1UL
#define PAGE_READWRITE 0x4UL
#define JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE 0x2000UL
#define JobObjectExtendedLimitInformation 9
#define GetFileExInfoStandard 0
typedef struct { void *ptr; } INIT_ONCE;
#define INIT_ONCE_STATIC_INIT { 0 }
typedef INIT_ONCE *PINIT_ONCE;
typedef BOOL (WINAPI *PINIT_ONCE_FN)(PINIT_ONCE, void *,
                                     void **);
BOOL InitOnceExecuteOnce(PINIT_ONCE, PINIT_ONCE_FN, void *,
                         void **);
DWORD TlsAlloc(void);
void *TlsGetValue(DWORD);
BOOL TlsSetValue(DWORD, void *);
BOOL SwitchToThread(void);
typedef union {
    struct { DWORD LowPart; long HighPart; };
    long long QuadPart;
} LARGE_INTEGER;
typedef union {
    struct { DWORD LowPart; DWORD HighPart; };
    unsigned long long QuadPart;
} ULARGE_INTEGER;
unsigned long long GetTickCount64(void);
BOOL QueryPerformanceFrequency(LARGE_INTEGER *);
BOOL QueryPerformanceCounter(LARGE_INTEGER *);
typedef struct { DWORD dwLowDateTime, dwHighDateTime; } FILETIME;
void GetSystemTimeAsFileTime(FILETIME *);
typedef struct {
    DWORD dwPageSize;
    DWORD dwNumberOfProcessors;
} SYSTEM_INFO;
void GetSystemInfo(SYSTEM_INFO *);
void *VirtualAlloc(void *, size_t, DWORD, DWORD);
BOOL VirtualProtect(void *, size_t, DWORD, DWORD *);
BOOL VirtualFree(void *, size_t, DWORD);
typedef struct {
    void *BaseAddress;
    void *AllocationBase;
    DWORD AllocationProtect;
    size_t RegionSize;
    DWORD State, Protect, Type;
} MEMORY_BASIC_INFORMATION;
size_t VirtualQuery(const void *, MEMORY_BASIC_INFORMATION *,
                    size_t);
void GetCurrentThreadStackLimits(ULONG_PTR *, ULONG_PTR *);
int SystemFunction036(void *, unsigned long);
int _strnicmp(const char *, const char *, size_t);
int _putenv(const char *);
DWORD GetCurrentProcessId(void);
DWORD GetCurrentDirectoryA(DWORD, LPSTR);
void SetLastError(DWORD);
typedef struct {
    DWORD dwFileAttributes;
    FILETIME ftCreationTime, ftLastAccessTime, ftLastWriteTime;
    DWORD nFileSizeHigh, nFileSizeLow;
} WIN32_FILE_ATTRIBUTE_DATA;
BOOL GetFileAttributesExA(LPCSTR, int,
                          WIN32_FILE_ATTRIBUTE_DATA *);
DWORD GetFileAttributesA(LPCSTR);
BOOL SetFileAttributesA(LPCSTR, DWORD);
BOOL DeleteFileA(LPCSTR);
BOOL MoveFileExA(LPCSTR, LPCSTR, DWORD);
BOOL CreateDirectoryA(LPCSTR, void *);
typedef struct {
    DWORD dwFileAttributes;
    FILETIME ftCreationTime, ftLastAccessTime, ftLastWriteTime;
    DWORD nFileSizeHigh, nFileSizeLow;
    DWORD dwReserved0, dwReserved1;
    char cFileName[260];
    char cAlternateFileName[14];
} WIN32_FIND_DATAA;
HANDLE FindFirstFileA(LPCSTR, WIN32_FIND_DATAA *);
BOOL FindNextFileA(HANDLE, WIN32_FIND_DATAA *);
BOOL FindClose(HANDLE);
HANDLE CreateFileA(LPCSTR, DWORD, DWORD, void *, DWORD, DWORD,
                   HANDLE);
BOOL FlushFileBuffers(HANDLE);
HANDLE GetStdHandle(DWORD);
BOOL GetConsoleMode(HANDLE, DWORD *);
BOOL SetConsoleMode(HANDLE, DWORD);
HANDLE CreateJobObjectA(void *, LPCSTR);
typedef struct {
    long long PerProcessUserTimeLimit, PerJobUserTimeLimit;
    DWORD LimitFlags;
    size_t MinimumWorkingSetSize, MaximumWorkingSetSize;
    DWORD ActiveProcessLimit;
    ULONG_PTR Affinity;
    DWORD PriorityClass, SchedulingClass;
} JOBOBJECT_BASIC_LIMIT_INFORMATION;
typedef struct {
    unsigned long long ReadOperationCount, WriteOperationCount,
        OtherOperationCount, ReadTransferCount,
        WriteTransferCount, OtherTransferCount;
} IO_COUNTERS;
typedef struct {
    JOBOBJECT_BASIC_LIMIT_INFORMATION BasicLimitInformation;
    IO_COUNTERS IoInfo;
    size_t ProcessMemoryLimit, JobMemoryLimit,
        PeakProcessMemoryUsed, PeakJobMemoryUsed;
} JOBOBJECT_EXTENDED_LIMIT_INFORMATION;
BOOL SetInformationJobObject(HANDLE, int, void *, DWORD);
BOOL AssignProcessToJobObject(HANDLE, HANDLE);
BOOL TerminateJobObject(HANDLE, unsigned int);
DWORD ResumeThread(HANDLE);
BOOL CancelIoEx(HANDLE, void *);
extern int gw_stub_job_assigned;
extern int gw_stub_job_terminated;
extern int gw_stub_cancelled;
#endif
EOF
cat > "$work/stub.c" <<'EOF'
#define _GNU_SOURCE
#include <stdlib.h>
#include <string.h>
#include <strings.h>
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
int gw_stub_job_assigned;
int gw_stub_job_terminated;
int gw_stub_cancelled;
void SetLastError(DWORD e) { last_error = e; }
BOOL InitOnceExecuteOnce(PINIT_ONCE once, PINIT_ONCE_FN fn,
                         void *param, void **ctx) {
    if (once->ptr) return TRUE;
    once->ptr = (void *)1;
    return fn(once, param, ctx);
}
static void *tls_value;
DWORD TlsAlloc(void) { return 7; }
void *TlsGetValue(DWORD slot) { (void)slot; return tls_value; }
BOOL TlsSetValue(DWORD slot, void *v) {
    (void)slot; tls_value = v; return TRUE;
}
BOOL SwitchToThread(void) { return TRUE; }
unsigned long long GetTickCount64(void) { return 1000000; }
BOOL QueryPerformanceFrequency(LARGE_INTEGER *f) {
    f->QuadPart = 10000000; return TRUE;
}
BOOL QueryPerformanceCounter(LARGE_INTEGER *c) {
    static long long ticks = 100000000000LL;
    c->QuadPart = ticks += 100000;
    return TRUE;
}
void GetSystemTimeAsFileTime(FILETIME *ft) {
    unsigned long long v =
        (1700000000000ULL + 11644473600000ULL) * 10000ULL;
    ft->dwLowDateTime = (DWORD)v;
    ft->dwHighDateTime = (DWORD)(v >> 32);
}
void GetSystemInfo(SYSTEM_INFO *info) {
    info->dwPageSize = 4096;
    info->dwNumberOfProcessors = 8;
}
void *VirtualAlloc(void *addr, size_t size, DWORD type,
                   DWORD protect) {
    (void)addr; (void)type; (void)protect;
    return malloc(size);
}
BOOL VirtualProtect(void *addr, size_t size, DWORD protect,
                    DWORD *old) {
    (void)addr; (void)size; (void)protect; *old = 0;
    return TRUE;
}
BOOL VirtualFree(void *addr, size_t size, DWORD type) {
    (void)size; (void)type; free(addr); return TRUE;
}
size_t VirtualQuery(const void *addr,
                    MEMORY_BASIC_INFORMATION *mbi, size_t len) {
    (void)len;
    mbi->BaseAddress = (void *)addr;
    mbi->AllocationBase = (char *)addr - 65536;
    return sizeof *mbi;
}
void GetCurrentThreadStackLimits(ULONG_PTR *low,
                                 ULONG_PTR *high) {
    static char stack[1048576];
    *low = (ULONG_PTR)stack;
    *high = (ULONG_PTR)(stack + sizeof stack);
}
int SystemFunction036(void *buf, unsigned long len) {
    static unsigned char seed = 17;
    unsigned char *p = buf;
    unsigned long i;
    for (i = 0; i < len; i++) p[i] = seed += 31;
    return 1;
}
int _strnicmp(const char *a, const char *b, size_t n) {
    return strncasecmp(a, b, n);
}
int _putenv(const char *pair) {
    char *copy = strdup(pair);
    char *eq = strchr(copy, '=');
    int rc;
    if (!eq) { free(copy); return -1; }
    *eq = '\0';
    rc = setenv(copy, eq + 1, 1);
    free(copy);
    return rc;
}
DWORD GetCurrentProcessId(void) { return 1234; }
DWORD GetCurrentDirectoryA(DWORD cap, LPSTR buf) {
    const char *cwd = "C:\\stub";
    size_t n = strlen(cwd);
    if (n + 1 > cap) return (DWORD)(n + 1);
    memcpy(buf, cwd, n + 1);
    return (DWORD)n;
}
BOOL GetFileAttributesExA(LPCSTR path, int level,
                          WIN32_FILE_ATTRIBUTE_DATA *data) {
    (void)level;
    if (strstr(path, "missing")) return FALSE;
    memset(data, 0, sizeof *data);
    data->dwFileAttributes = strstr(path, ".dir")
                                 ? FILE_ATTRIBUTE_DIRECTORY
                                 : FILE_ATTRIBUTE_NORMAL;
    data->nFileSizeLow = 5;
    return TRUE;
}
DWORD GetFileAttributesA(LPCSTR path) {
    if (strstr(path, "missing"))
        return INVALID_FILE_ATTRIBUTES;
    return FILE_ATTRIBUTE_NORMAL;
}
BOOL SetFileAttributesA(LPCSTR p, DWORD a) {
    (void)p; (void)a; return TRUE;
}
BOOL DeleteFileA(LPCSTR p) { (void)p; return TRUE; }
BOOL MoveFileExA(LPCSTR a, LPCSTR b, DWORD f) {
    (void)a; (void)b; (void)f; return TRUE;
}
BOOL CreateDirectoryA(LPCSTR path, void *sa) {
    (void)sa;
    if (strstr(path, "exists")) {
        last_error = ERROR_ALREADY_EXISTS;
        return FALSE;
    }
    return TRUE;
}
static int find_step;
HANDLE FindFirstFileA(LPCSTR pattern, WIN32_FIND_DATAA *data) {
    (void)pattern;
    find_step = 0;
    memset(data, 0, sizeof *data);
    strcpy(data->cFileName, ".");
    return (HANDLE)9;
}
BOOL FindNextFileA(HANDLE h, WIN32_FIND_DATAA *data) {
    (void)h;
    memset(data, 0, sizeof *data);
    if (find_step == 0) strcpy(data->cFileName, "a.txt");
    else if (find_step == 1) strcpy(data->cFileName, "b.txt");
    else return FALSE;
    find_step++;
    return TRUE;
}
BOOL FindClose(HANDLE h) { (void)h; return TRUE; }
HANDLE CreateFileA(LPCSTR path, DWORD access, DWORD share,
                   void *sa, DWORD creation, DWORD attrs,
                   HANDLE templ) {
    (void)path; (void)access; (void)share; (void)sa;
    (void)creation; (void)attrs; (void)templ;
    return (HANDLE)11;
}
BOOL FlushFileBuffers(HANDLE h) { (void)h; return TRUE; }
HANDLE GetStdHandle(DWORD which) { (void)which; return (HANDLE)12; }
BOOL GetConsoleMode(HANDLE h, DWORD *mode) {
    (void)h; (void)mode; return FALSE;
}
BOOL SetConsoleMode(HANDLE h, DWORD mode) {
    (void)h; (void)mode; return TRUE;
}
HANDLE CreateJobObjectA(void *sa, LPCSTR name) {
    (void)sa; (void)name; return (HANDLE)13;
}
BOOL SetInformationJobObject(HANDLE job, int cls, void *info,
                             DWORD len) {
    (void)job; (void)cls; (void)info; (void)len; return TRUE;
}
BOOL AssignProcessToJobObject(HANDLE job, HANDLE proc) {
    (void)job; (void)proc; gw_stub_job_assigned++; return TRUE;
}
BOOL TerminateJobObject(HANDLE job, unsigned int code) {
    (void)job; (void)code; gw_stub_job_terminated++; return TRUE;
}
DWORD ResumeThread(HANDLE h) { (void)h; return 1; }
BOOL CancelIoEx(HANDLE h, void *ov) {
    (void)h; (void)ov; gw_stub_cancelled++; return TRUE;
}
int WSAStartup(WORD v, WSADATA *d) { (void)v; (void)d; return 0; }
int WSAGetLastError(void) { return WSAEWOULDBLOCK; }
SOCKET socket(int f, int t, int p) {
    (void)f; (void)t; (void)p; return (SOCKET)99;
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
    ULONG i;
    (void)ms;
    for (i = 0; i < n; i++) fds[i].revents = fds[i].events;
    return (int)n;
}
unsigned short htons(unsigned short v) {
    return (unsigned short)((v << 8) | (v >> 8));
}
unsigned short ntohs(unsigned short v) { return htons(v); }
unsigned long htonl(unsigned long v) {
    return ((v & 0xffUL) << 24) | ((v & 0xff00UL) << 8) |
           ((v >> 8) & 0xff00UL) | ((v >> 24) & 0xffUL);
}
unsigned long ntohl(unsigned long v) { return htonl(v); }
void WSASetLastError(int e) { (void)e; }
int getaddrinfo(const char *host, const char *service,
                const struct addrinfo *hints,
                struct addrinfo **out) {
    struct addrinfo *ai = calloc(1, sizeof *ai);
    struct sockaddr_in *addr = calloc(1, sizeof *addr);
    (void)host; (void)hints;
    if (!ai || !addr) { free(ai); free(addr); return 1; }
    addr->sin_family = AF_INET;
    addr->sin_port = htons((unsigned short)atoi(service));
    addr->sin_addr.s_addr = htonl(0x7f000001UL);
    ai->ai_family = AF_INET;
    ai->ai_socktype = SOCK_STREAM;
    ai->ai_addrlen = sizeof *addr;
    ai->ai_addr = (struct sockaddr *)addr;
    *out = ai;
    return 0;
}
void freeaddrinfo(struct addrinfo *ai) {
    while (ai) {
        struct addrinfo *next = ai->ai_next;
        free(ai->ai_addr);
        free(ai);
        ai = next;
    }
}
int bind(SOCKET s, const struct sockaddr *a, int len) {
    (void)s; (void)a; (void)len; return 0;
}
int listen(SOCKET s, int backlog) {
    (void)s; (void)backlog; return 0;
}
SOCKET accept(SOCKET s, struct sockaddr *a, int *len) {
    (void)s; (void)a; (void)len; return (SOCKET)100;
}
int connect(SOCKET s, const struct sockaddr *a, int len) {
    (void)s; (void)a; (void)len; return 0;
}
int setsockopt(SOCKET s, int level, int name, const char *v,
               int len) {
    (void)s; (void)level; (void)name; (void)v; (void)len;
    return 0;
}
int getsockopt(SOCKET s, int level, int name, char *v,
               int *len) {
    (void)s; (void)level; (void)name; (void)len;
    *(int *)v = 0;
    return 0;
}
int getsockname(SOCKET s, struct sockaddr *a, int *len) {
    struct sockaddr_in *addr = (struct sockaddr_in *)a;
    (void)s; (void)len;
    memset(addr, 0, sizeof *addr);
    addr->sin_family = AF_INET;
    addr->sin_port = htons(4321);
    return 0;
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
static int once_count;
static void noop_once(void) { once_count++; }
int gw_stub_list_cb(const char *name, void *ctx) {
    (void)name;
    (*(int *)ctx)++;
    return 0;
}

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
    CHECK(gw_plat_socket_create(2, 1, 0) !=
              GW_PLAT_INVALID_SOCKET,
          "socket stub is valid");
    CHECK(gw_plat_socket_would_block(gw_plat_socket_error()),
          "would_block maps WSAEWOULDBLOCK");
    pfd.fd = 123;
    pfd.events = GW_PLAT_POLLIN;
    pfd.revents = 0;
    CHECK(gw_plat_socket_poll(&pfd, 1, 0) == 1 &&
              (pfd.revents & GW_PLAT_POLLIN),
          "WSAPoll stub ready");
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

    {
        /* Stage 2 surface against the stubs. */
        static gw_plat_once once = GW_PLAT_ONCE_INIT;
        gw_plat_tls tls;
        gw_plat_file_info info;
        gw_plat_term term;
        gw_plat_sigpipe_guard guard;
        gw_plat_reactor reactor;
        gw_plat_socket ready_fds[2];
        int ready_flags[2];
        unsigned char random_buf[16];
        char cwd[64];
        int listed = 0;
        extern int gw_stub_list_cb(const char *, void *);
        gw_plat_once_call(&once, noop_once);
        gw_plat_once_call(&once, noop_once);
        CHECK(once_count == 1, "once stub runs once");
        CHECK(gw_plat_tls_create(&tls, NULL) == 0, "tls stub");
        CHECK(gw_plat_tls_set(&tls, (void *)42) == 0 &&
                  gw_plat_tls_get(&tls) == (void *)42,
              "tls stub roundtrip");
        CHECK(gw_plat_thread_id() == 42, "thread id stub");
        gw_plat_yield();
        gw_plat_mutex_lock(&mutex);
        CHECK(gw_plat_cond_timedwait_ms(&cond, &mutex, 5) == 0,
              "cond timedwait stub");
        gw_plat_mutex_unlock(&mutex);
        CHECK(gw_plat_now_ms() > 0, "now_ms stub");
        CHECK(gw_plat_wall_ms() == 1700000000000LL,
              "wall_ms stub");
        CHECK(gw_plat_cpu_count() == 8, "cpu_count stub");
        CHECK(gw_plat_page_size() == 4096, "page_size stub");
        {
            void *stack = gw_plat_stack_alloc(65536);
            CHECK(stack != NULL, "stack alloc stub");
            gw_plat_stack_free(stack, 65536);
        }
        CHECK(gw_plat_stack_top(1) != 1, "stack_top stub");
        CHECK(gw_plat_stack_depth_limit() == 1024,
              "stack depth stub");
        CHECK(gw_plat_random_bytes(random_buf,
                                   sizeof random_buf) == 0 &&
                  random_buf[0] != random_buf[1],
              "random stub");
        CHECK(gw_plat_strncasecmp("Chunked", "chunked", 7) == 0,
              "strncasecmp stub");
        CHECK(gw_plat_getpid() == 1234, "getpid stub");
        CHECK(gw_plat_env_set("GW_STUB_ENV", "x") == 0,
              "env_set stub");
        CHECK(gw_plat_cwd(cwd, sizeof cwd) == 0 &&
                  cwd[0] == 'C',
              "cwd stub");
        CHECK(gw_plat_file_stat("file.txt", &info) == 0 &&
                  info.is_file && info.size == 5 &&
                  info.mode == 0666,
              "file_stat stub");
        CHECK(gw_plat_file_stat("x.dir", &info) == 0 &&
                  info.is_dir,
              "file_stat dir stub");
        CHECK(gw_plat_file_stat("missing", &info) == -1,
              "file_stat missing stub");
        CHECK(gw_plat_chmod("file.txt", 0600) == 0, "chmod stub");
        CHECK(gw_plat_delete_file("file.txt") == 0,
              "delete stub");
        CHECK(gw_plat_rename_file("a", "b") == 0, "rename stub");
        CHECK(gw_plat_mkdir_one("newdir") == 0, "mkdir stub");
        CHECK(gw_plat_mkdir_one("exists") == 1,
              "mkdir exists stub");
        CHECK(gw_plat_list_dir(".", gw_stub_list_cb, &listed) ==
                      2 &&
                  listed == 2,
              "list_dir stub skips dot entries");
        CHECK(gw_plat_write_atomic("out.txt", "hi", 2, 0644,
                                   1) == 0,
              "write_atomic stub");
        memset(&term, 0, sizeof term);
        CHECK(gw_plat_term_raw(&term, 1) == 0,
              "term_raw stub not a console");
        CHECK(gw_plat_term_read_key(cwd, 1, 0) == 0,
              "term_read_key stub EOF");
        gw_plat_sigpipe_ignore(&guard);
        gw_plat_sigpipe_restore(&guard);
        CHECK(gw_plat_socket_bind_any(99, 0) == 0, "bind stub");
        CHECK(gw_plat_socket_listen(99, 4) == 0, "listen stub");
        CHECK(gw_plat_socket_local_port(99) == 4321,
              "local_port stub");
        CHECK(gw_plat_socket_accept(99) == 100, "accept stub");
        CHECK(gw_plat_tcp_connect("127.0.0.1", 80, 1000, -1) ==
                  99,
              "tcp_connect stub");
        CHECK(gw_plat_socket_send_dontwait(99, "x", 1) == 1,
              "send_dontwait stub");
        CHECK(gw_plat_socket_recv_dontwait(99, cwd, 1) == -1 &&
                  gw_plat_socket_would_block(
                      gw_plat_socket_error()),
              "recv_dontwait stub would-block");
        CHECK(gw_plat_reactor_init(&reactor) == 0,
              "reactor init stub");
        CHECK(gw_plat_reactor_ctl(&reactor, 99, 1, 0) == 0,
              "reactor add stub");
        CHECK(gw_plat_reactor_wait(&reactor, 0, ready_fds,
                                   ready_flags, 2) == 1 &&
                  ready_fds[0] == 99 &&
                  (ready_flags[0] & 1) && (ready_flags[0] & 2),
              "reactor wait stub");
        CHECK(gw_plat_reactor_ctl(&reactor, 99, 0, 2) == 0,
              "reactor del stub");
        gw_plat_reactor_destroy(&reactor);
        CHECK(gw_plat_pipe_cancel(99) == 0, "pipe_cancel stub");
    }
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
    CHECK(gw_stub_job_assigned == 1, "spawn assigned to job");
    CHECK(gw_plat_process_kill(&proc) == 0, "kill stub");
    CHECK(gw_stub_job_terminated == 1,
          "kill terminated the job tree");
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
# The whole runtime under _WIN32 against the stubs: compile
# only, with the native.sh flags. This is the stage-2 proof
# that no POSIX spelling remains in runtime/gw.c.
run_bounded "$cc" -std=c99 -Os -Wall -Wextra -Werror \
    -fno-pie -fno-pic -ffunction-sections -fdata-sections \
    -fno-asynchronous-unwind-tables \
    -D_WIN32 -I"$work/stubs" -Iruntime \
    -c runtime/gw.c -o "$work/gw-win32-stub.o"
echo "check-platform gw.c _WIN32 stub compile ok"
echo "check-platform ok: native run passed; _WIN32 branch" \
     "compiled and ran against stub Win32 headers" \
     "(no MinGW on this machine, so no real .exe proof)"
