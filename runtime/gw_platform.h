/* Platform abstraction for the native runtime: stages 1-2 of
 * the POSIX -> Win32 port.
 *
 * One header, header-only, C99, so runtime/gw.c can include it
 * wherever the backend writes the runtime sources, and the
 * self-hosted emitter can embed this same text later instead of
 * growing a second spelling. The POSIX branch is the behaviour
 * the runtime has today; the _WIN32 branch spells the same
 * operations with Winsock2 / Win32. MinGW provides winpthreads,
 * but nothing here relies on it, so MSVC stays possible.
 *
 * Stage 1 covered dynamic loading, sockets, threads with
 * mutex/cond, and subprocess spawn with pipes. Stage 2 adds
 * the rest of the runtime's OS surface: once/TLS, timed cond
 * waits, monotonic/wall time, CPU/page/stack queries, guard-
 * page stack allocation, secure random, environment and file
 * operations (stat/chmod/rename/mkdir/list/atomic write),
 * raw terminal, SIGPIPE guarding, host connect with timeouts,
 * a level-triggered readiness reactor (epoll on Linux,
 * poll/WSAPoll elsewhere), and a job object so killing a
 * Windows child kills its whole tree. runtime/gw.c now spells
 * every OS call through this header. Stage 3 adds the Win64
 * coroutine context switch in runtime/gw.c (TEB stack bounds
 * swapped with the registers) and the Windows cc route in
 * the Rust backend, so run/build no longer refuse Windows.
 * The remaining Windows gaps are outside this header: the
 * self-hosted emitter/seed still embed the POSIX spelling
 * (95 sites counted by
 * selfhost/check-seed-windows-inventory.sh), Windows aarch64
 * keeps thread-per-future, and no MinGW/Wine proof exists on
 * the build machine, so the _WIN32 branch is proven against
 * stub Win32 headers by tools/check-platform.sh, which also
 * compiles runtime/gw.c itself under _WIN32 against those
 * stubs. That is not a real .exe run. */
#ifndef GW_PLATFORM_H
#define GW_PLATFORM_H

/* POSIX feature exposure for the declarations below; harmless
 * when the including file already set them (runtime/gw.c
 * does), and tools/check-platform.sh also passes them on the
 * command line for test files that include libc headers
 * first. */
#if !defined(_WIN32)
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif
#ifndef _DEFAULT_SOURCE
#define _DEFAULT_SOURCE
#endif
#if defined(__APPLE__) && !defined(_DARWIN_C_SOURCE)
#define _DARWIN_C_SOURCE 1
#endif
#endif

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0600 /* WSAPoll, SRWLOCK, CONDITION_VARIABLE */
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#if defined(_MSC_VER)
#pragma comment(lib, "ws2_32.lib")
#endif
#else
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <netdb.h>
#include <netinet/in.h>
#include <poll.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <strings.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>
#if defined(__linux__)
#include <sys/epoll.h>
#include <sys/random.h>
#endif
#endif

#define GW_PLAT_INLINE static inline

typedef long long gw_plat_ssize;

/* Last OS error of the calling thread: errno on POSIX,
 * GetLastError on Windows. Socket calls report through
 * gw_plat_socket_error instead (WSAGetLastError on Windows). */
GW_PLAT_INLINE int gw_plat_last_error(void) {
#if defined(_WIN32)
    return (int)GetLastError();
#else
    return errno;
#endif
}

GW_PLAT_INLINE void gw_plat_sleep_ms(int ms) {
    if (ms <= 0) return;
#if defined(_WIN32)
    Sleep((DWORD)ms);
#else
    poll(NULL, 0, ms);
#endif
}

/* ---- dynamic loading ---- */

/* Load a shared library by name or path, resolving its symbols
 * now. NULL on failure; gw_plat_dl_error says why. A NULL name
 * opens the main program on POSIX; on Windows it opens the
 * executable module, whose exports are usually empty, so a
 * symbol lookup there normally fails. */
GW_PLAT_INLINE void *gw_plat_dl_open(const char *name) {
#if defined(_WIN32)
    if (!name) return (void *)GetModuleHandleA(NULL);
    return (void *)LoadLibraryA(name);
#else
    return dlopen(name, RTLD_NOW | RTLD_GLOBAL);
#endif
}

GW_PLAT_INLINE void *gw_plat_dl_sym(void *lib, const char *name) {
#if defined(_WIN32)
    if (!lib) return NULL;
    return (void *)GetProcAddress((HMODULE)lib, name);
#else
    if (!lib) return NULL;
    return dlsym(lib, name);
#endif
}

GW_PLAT_INLINE void gw_plat_dl_close(void *lib) {
    if (!lib) return;
#if defined(_WIN32)
    FreeLibrary((HMODULE)lib);
#else
    dlclose(lib);
#endif
}

/* Human-readable reason for the last dl failure on this thread,
 * or NULL when the platform has none. The string is owned by
 * the platform layer and invalidated by the next dl call. */
GW_PLAT_INLINE const char *gw_plat_dl_error(void) {
#if defined(_WIN32)
    static char buf[256];
    DWORD err = GetLastError();
    DWORD n;
    if (!err) return NULL;
    n = FormatMessageA(FORMAT_MESSAGE_FROM_SYSTEM |
                           FORMAT_MESSAGE_IGNORE_INSERTS,
                       NULL, err, 0, buf, sizeof buf, NULL);
    if (!n) return "dynamic load failed";
    while (n && (buf[n - 1] == '\n' || buf[n - 1] == '\r'))
        buf[--n] = '\0';
    return buf;
#else
    return dlerror();
#endif
}

/* ---- sockets ---- */

/* A socket handle: an fd on POSIX, a SOCKET on Windows, where
 * it is not interchangeable with a file fd. -1 is invalid on
 * both (INVALID_SOCKET is all bits set). */
typedef intptr_t gw_plat_socket;
#define GW_PLAT_INVALID_SOCKET ((gw_plat_socket)-1)

/* One-time Winsock startup; a no-op on POSIX. Call once from
 * the main thread before any socket use (gc_init does).
 * Returns 0 on success. */
GW_PLAT_INLINE int gw_plat_socket_init(void) {
#if defined(_WIN32)
    static SRWLOCK lock = SRWLOCK_INIT;
    static int started = 0;
    int rc = 0;
    AcquireSRWLockExclusive(&lock);
    if (!started) {
        WSADATA data;
        rc = WSAStartup(MAKEWORD(2, 2), &data);
        if (rc == 0) started = 1;
    }
    ReleaseSRWLockExclusive(&lock);
    return rc;
#else
    return 0;
#endif
}

GW_PLAT_INLINE gw_plat_socket gw_plat_socket_create(int family,
                                                    int type,
                                                    int protocol) {
#if defined(_WIN32)
    SOCKET s = socket(family, type, protocol);
    if (s == INVALID_SOCKET) return GW_PLAT_INVALID_SOCKET;
    return (gw_plat_socket)s;
#else
    return (gw_plat_socket)socket(family, type, protocol);
#endif
}

GW_PLAT_INLINE int gw_plat_socket_close(gw_plat_socket s) {
#if defined(_WIN32)
    return closesocket((SOCKET)s) == 0 ? 0 : -1;
#else
    return close((int)s);
#endif
}

GW_PLAT_INLINE int gw_plat_socket_set_nonblock(gw_plat_socket s,
                                               int on) {
#if defined(_WIN32)
    u_long mode = on ? 1 : 0;
    return ioctlsocket((SOCKET)s, FIONBIO, &mode) == 0 ? 0 : -1;
#else
    int flags = fcntl((int)s, F_GETFL, 0);
    if (flags < 0) return -1;
    flags = on ? (flags | O_NONBLOCK) : (flags & ~O_NONBLOCK);
    return fcntl((int)s, F_SETFL, flags);
#endif
}

GW_PLAT_INLINE int gw_plat_socket_error(void) {
#if defined(_WIN32)
    return WSAGetLastError();
#else
    return errno;
#endif
}

GW_PLAT_INLINE int gw_plat_socket_would_block(int err) {
#if defined(_WIN32)
    return err == WSAEWOULDBLOCK;
#else
    return err == EAGAIN || err == EWOULDBLOCK;
#endif
}

/* Send without raising SIGPIPE where the platform has it;
 * Windows never raises it. Returns bytes sent or -1. */
GW_PLAT_INLINE gw_plat_ssize gw_plat_socket_send(gw_plat_socket s,
                                                 const void *buf,
                                                 size_t len) {
#if defined(_WIN32)
    int n = send((SOCKET)s, (const char *)buf, (int)len, 0);
    return n == SOCKET_ERROR ? -1 : (gw_plat_ssize)n;
#else
    ssize_t n;
#ifdef MSG_NOSIGNAL
    n = send((int)s, buf, len, MSG_NOSIGNAL);
#else
    n = send((int)s, buf, len, 0);
#endif
    return n < 0 ? -1 : (gw_plat_ssize)n;
#endif
}

GW_PLAT_INLINE gw_plat_ssize gw_plat_socket_recv(gw_plat_socket s,
                                                 void *buf,
                                                 size_t len) {
#if defined(_WIN32)
    int n = recv((SOCKET)s, (char *)buf, (int)len, 0);
    return n == SOCKET_ERROR ? -1 : (gw_plat_ssize)n;
#else
    ssize_t n = recv((int)s, buf, len, 0);
    return n < 0 ? -1 : (gw_plat_ssize)n;
#endif
}

typedef struct {
    gw_plat_socket fd;
    short events;
    short revents;
} gw_plat_pollfd;

#if defined(_WIN32)
#define GW_PLAT_POLLIN POLLIN
#define GW_PLAT_POLLOUT POLLOUT
#define GW_PLAT_POLLERR POLLERR
#define GW_PLAT_POLLHUP POLLHUP
#define GW_PLAT_POLLNVAL POLLNVAL
#else
#define GW_PLAT_POLLIN POLLIN
#define GW_PLAT_POLLOUT POLLOUT
#define GW_PLAT_POLLERR POLLERR
#define GW_PLAT_POLLHUP POLLHUP
#define GW_PLAT_POLLNVAL POLLNVAL
#endif

/* poll() over sockets only. A negative fd is skipped with
 * revents 0, as POSIX poll does; WSAPoll rejects it, so the
 * Windows branch compacts the array first. timeout_ms < 0
 * waits forever. Returns the ready count or -1. */
GW_PLAT_INLINE int gw_plat_socket_poll(gw_plat_pollfd *fds, int n,
                                       int timeout_ms) {
    int i, ready;
    if (n <= 0) {
        if (timeout_ms < 0)
            for (;;) gw_plat_sleep_ms(1000);
        gw_plat_sleep_ms(timeout_ms);
        return 0;
    }
#if defined(_WIN32)
    {
        WSAPOLLFD *wfds =
            (WSAPOLLFD *)malloc(sizeof(WSAPOLLFD) * (size_t)n);
        int *map = (int *)malloc(sizeof(int) * (size_t)n);
        int m = 0;
        if (!wfds || !map) {
            free(wfds);
            free(map);
            return -1;
        }
        for (i = 0; i < n; i++) {
            fds[i].revents = 0;
            if (fds[i].fd == GW_PLAT_INVALID_SOCKET) continue;
            wfds[m].fd = (SOCKET)fds[i].fd;
            wfds[m].events = fds[i].events;
            wfds[m].revents = 0;
            map[m] = i;
            m++;
        }
        if (m == 0) {
            if (timeout_ms < 0)
                for (;;) gw_plat_sleep_ms(1000);
            gw_plat_sleep_ms(timeout_ms);
            free(wfds);
            free(map);
            return 0;
        }
        ready = WSAPoll(wfds, (ULONG)m, timeout_ms);
        if (ready > 0)
            for (i = 0; i < m; i++)
                fds[map[i]].revents = wfds[i].revents;
        free(wfds);
        free(map);
        return ready == SOCKET_ERROR ? -1 : ready;
    }
#else
    {
        struct pollfd *pfds =
            (struct pollfd *)malloc(sizeof(struct pollfd) * (size_t)n);
        if (!pfds) return -1;
        for (i = 0; i < n; i++) {
            pfds[i].fd = (int)fds[i].fd;
            pfds[i].events = fds[i].events;
            pfds[i].revents = 0;
        }
        ready = poll(pfds, (nfds_t)n, timeout_ms);
        if (ready > 0)
            for (i = 0; i < n; i++) fds[i].revents = pfds[i].revents;
        free(pfds);
        return ready;
    }
#endif
}

/* ---- threads, mutexes, condition variables ---- */

typedef struct {
#if defined(_WIN32)
    void *handle; /* HANDLE */
    unsigned long id;
#else
    pthread_t thread;
    int started;
#endif
} gw_plat_thread;

typedef void *(*gw_plat_thread_fn)(void *arg);

#if defined(_WIN32)
struct gw_plat_thread_start {
    gw_plat_thread_fn fn;
    void *arg;
};
static DWORD WINAPI gw_plat_thread_trampoline(LPVOID p) {
    struct gw_plat_thread_start start =
        *(struct gw_plat_thread_start *)p;
    free(p);
    start.fn(start.arg);
    return 0;
}
#endif

/* Start a thread running fn(arg); its return value is dropped
 * (join only waits). Returns 0 on success. */
GW_PLAT_INLINE int gw_plat_thread_create(gw_plat_thread *t,
                                         gw_plat_thread_fn fn,
                                         void *arg) {
#if defined(_WIN32)
    struct gw_plat_thread_start *start =
        (struct gw_plat_thread_start *)malloc(sizeof *start);
    HANDLE h;
    DWORD id = 0;
    if (!start) return -1;
    start->fn = fn;
    start->arg = arg;
    h = CreateThread(NULL, 0, gw_plat_thread_trampoline, start, 0,
                     &id);
    if (!h) {
        free(start);
        return -1;
    }
    t->handle = h;
    t->id = (unsigned long)id;
    return 0;
#else
    t->started = 0;
    if (pthread_create(&t->thread, NULL, fn, arg) != 0) return -1;
    t->started = 1;
    return 0;
#endif
}

GW_PLAT_INLINE int gw_plat_thread_join(gw_plat_thread *t) {
#if defined(_WIN32)
    DWORD rc;
    if (!t->handle) return -1;
    rc = WaitForSingleObject((HANDLE)t->handle, INFINITE);
    CloseHandle((HANDLE)t->handle);
    t->handle = NULL;
    return rc == WAIT_OBJECT_0 ? 0 : -1;
#else
    if (!t->started) return -1;
    t->started = 0;
    return pthread_join(t->thread, NULL) == 0 ? 0 : -1;
#endif
}

GW_PLAT_INLINE int gw_plat_thread_detach(gw_plat_thread *t) {
#if defined(_WIN32)
    if (!t->handle) return -1;
    CloseHandle((HANDLE)t->handle);
    t->handle = NULL;
    return 0;
#else
    if (!t->started) return -1;
    t->started = 0;
    return pthread_detach(t->thread) == 0 ? 0 : -1;
#endif
}

GW_PLAT_INLINE int gw_plat_thread_is_self(const gw_plat_thread *t) {
#if defined(_WIN32)
    return t->handle &&
           t->id == (unsigned long)GetCurrentThreadId();
#else
    return t->started && pthread_equal(pthread_self(), t->thread);
#endif
}

#if defined(_WIN32)
typedef SRWLOCK gw_plat_mutex;
#define GW_PLAT_MUTEX_INIT SRWLOCK_INIT
typedef CONDITION_VARIABLE gw_plat_cond;
#define GW_PLAT_COND_INIT CONDITION_VARIABLE_INIT
#else
typedef pthread_mutex_t gw_plat_mutex;
#define GW_PLAT_MUTEX_INIT PTHREAD_MUTEX_INITIALIZER
typedef pthread_cond_t gw_plat_cond;
#define GW_PLAT_COND_INIT PTHREAD_COND_INITIALIZER
#endif

GW_PLAT_INLINE void gw_plat_mutex_init(gw_plat_mutex *m) {
#if defined(_WIN32)
    InitializeSRWLock(m);
#else
    pthread_mutex_init(m, NULL);
#endif
}

GW_PLAT_INLINE void gw_plat_mutex_destroy(gw_plat_mutex *m) {
#if defined(_WIN32)
    (void)m; /* SRWLOCK needs no teardown */
#else
    pthread_mutex_destroy(m);
#endif
}

GW_PLAT_INLINE void gw_plat_mutex_lock(gw_plat_mutex *m) {
#if defined(_WIN32)
    AcquireSRWLockExclusive(m);
#else
    pthread_mutex_lock(m);
#endif
}

GW_PLAT_INLINE int gw_plat_mutex_trylock(gw_plat_mutex *m) {
#if defined(_WIN32)
    return TryAcquireSRWLockExclusive(m) ? 0 : -1;
#else
    return pthread_mutex_trylock(m) == 0 ? 0 : -1;
#endif
}

GW_PLAT_INLINE void gw_plat_mutex_unlock(gw_plat_mutex *m) {
#if defined(_WIN32)
    ReleaseSRWLockExclusive(m);
#else
    pthread_mutex_unlock(m);
#endif
}

GW_PLAT_INLINE void gw_plat_cond_init(gw_plat_cond *c) {
#if defined(_WIN32)
    InitializeConditionVariable(c);
#else
    pthread_cond_init(c, NULL);
#endif
}

GW_PLAT_INLINE void gw_plat_cond_destroy(gw_plat_cond *c) {
#if defined(_WIN32)
    (void)c; /* CONDITION_VARIABLE needs no teardown */
#else
    pthread_cond_destroy(c);
#endif
}

/* Wait on c, releasing m meanwhile; m is held again on return.
 * Spurious wakeups are possible, as with pthread_cond_wait. */
GW_PLAT_INLINE void gw_plat_cond_wait(gw_plat_cond *c,
                                      gw_plat_mutex *m) {
#if defined(_WIN32)
    SleepConditionVariableSRW(c, m, INFINITE, 0);
#else
    pthread_cond_wait(c, m);
#endif
}

/* Timed wait: 0 when signalled (or spuriously woken), 1 on
 * timeout. timeout_ms <= 0 polls once. */
GW_PLAT_INLINE int gw_plat_cond_timedwait_ms(gw_plat_cond *c,
                                             gw_plat_mutex *m,
                                             long long timeout_ms) {
#if defined(_WIN32)
    DWORD wait = timeout_ms <= 0 ? 0
                 : timeout_ms > 2147483647LL ? 2147483647UL
                                             : (DWORD)timeout_ms;
    if (SleepConditionVariableSRW(c, m, wait, 0)) return 0;
    return GetLastError() == ERROR_TIMEOUT ? 1 : 0;
#else
    struct timespec ts;
    int rc;
    if (timeout_ms < 0) timeout_ms = 0;
    if (timeout_ms > 1000000000000LL)
        timeout_ms = 1000000000000LL;
    clock_gettime(CLOCK_REALTIME, &ts);
    ts.tv_sec += (time_t)(timeout_ms / 1000);
    ts.tv_nsec += (long)(timeout_ms % 1000) * 1000000L;
    if (ts.tv_nsec >= 1000000000L) {
        ts.tv_nsec -= 1000000000L;
        ts.tv_sec += 1;
    }
    rc = pthread_cond_timedwait(c, m, &ts);
    return rc == ETIMEDOUT ? 1 : 0;
#endif
}

GW_PLAT_INLINE void gw_plat_cond_signal(gw_plat_cond *c) {
#if defined(_WIN32)
    WakeConditionVariable(c);
#else
    pthread_cond_signal(c);
#endif
}

GW_PLAT_INLINE void gw_plat_cond_broadcast(gw_plat_cond *c) {
#if defined(_WIN32)
    WakeAllConditionVariable(c);
#else
    pthread_cond_broadcast(c);
#endif
}


/* ---- stage 2: once, TLS, time, machine, memory ---- */

#if defined(_WIN32)
typedef INIT_ONCE gw_plat_once;
#define GW_PLAT_ONCE_INIT INIT_ONCE_STATIC_INIT
#else
typedef pthread_once_t gw_plat_once;
#define GW_PLAT_ONCE_INIT PTHREAD_ONCE_INIT
#endif

/* Run fn exactly once across threads. fn takes no argument and
 * must not call gw_plat_once_call on the same object. */
#if defined(_WIN32)
static BOOL WINAPI gw_plat_once_trampoline(PINIT_ONCE once,
                                           PVOID param,
                                           PVOID *context) {
    (void)once;
    (void)context;
    ((void (*)(void))param)();
    return TRUE;
}
#endif
GW_PLAT_INLINE void gw_plat_once_call(gw_plat_once *once,
                                      void (*fn)(void)) {
#if defined(_WIN32)
    InitOnceExecuteOnce(once, gw_plat_once_trampoline,
                        (void *)fn, NULL);
#else
    pthread_once(once, fn);
#endif
}

#if defined(_WIN32)
/* Thread-local storage. The destructor runs at thread exit on
 * POSIX; Windows TLS has no per-slot destructor, so the value
 * is simply leaked at thread exit there (the runtime's one
 * TLS value is a small per-worker state block). */
typedef struct { DWORD slot; } gw_plat_tls;
#else
typedef struct { pthread_key_t key; } gw_plat_tls;
#endif

GW_PLAT_INLINE int gw_plat_tls_create(gw_plat_tls *tls,
                                      void (*destructor)(void *)) {
#if defined(_WIN32)
    (void)destructor;
    tls->slot = TlsAlloc();
    return tls->slot == TLS_OUT_OF_INDEXES ? -1 : 0;
#else
    return pthread_key_create(&tls->key, destructor) == 0 ? 0 : -1;
#endif
}

GW_PLAT_INLINE void *gw_plat_tls_get(const gw_plat_tls *tls) {
#if defined(_WIN32)
    return TlsGetValue(tls->slot);
#else
    return pthread_getspecific(tls->key);
#endif
}

GW_PLAT_INLINE int gw_plat_tls_set(const gw_plat_tls *tls,
                                   void *value) {
#if defined(_WIN32)
    return TlsSetValue(tls->slot, value) ? 0 : -1;
#else
    return pthread_setspecific(tls->key, value) == 0 ? 0 : -1;
#endif
}

/* Identity of the calling thread, comparable across calls.
 * 0 is never a real id on either platform here. */
GW_PLAT_INLINE unsigned long long gw_plat_thread_id(void) {
#if defined(_WIN32)
    return (unsigned long long)GetCurrentThreadId();
#else
    return (unsigned long long)(uintptr_t)pthread_self();
#endif
}

GW_PLAT_INLINE void gw_plat_yield(void) {
#if defined(_WIN32)
    SwitchToThread();
#else
    sched_yield();
#endif
}

/* Monotonic milliseconds (deadlines) and wall-clock
 * milliseconds since the Unix epoch. */
GW_PLAT_INLINE long long gw_plat_now_ms(void) {
#if defined(_WIN32)
    static LARGE_INTEGER freq;
    static SRWLOCK lock = SRWLOCK_INIT;
    LARGE_INTEGER now;
    if (!freq.QuadPart) {
        AcquireSRWLockExclusive(&lock);
        if (!freq.QuadPart) QueryPerformanceFrequency(&freq);
        ReleaseSRWLockExclusive(&lock);
    }
    QueryPerformanceCounter(&now);
    if (!freq.QuadPart) return (long long)GetTickCount64();
    return (long long)(now.QuadPart / (freq.QuadPart / 1000));
#else
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (long long)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
#endif
}

GW_PLAT_INLINE long long gw_plat_wall_ms(void) {
#if defined(_WIN32)
    FILETIME ft;
    ULARGE_INTEGER v;
    GetSystemTimeAsFileTime(&ft);
    v.LowPart = ft.dwLowDateTime;
    v.HighPart = ft.dwHighDateTime;
    /* 100 ns ticks since 1601 -> ms since 1970. */
    return (long long)(v.QuadPart / 10000ULL) -
           11644473600000LL;
#else
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    return (long long)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
#endif
}

/* Sleep at least ms milliseconds (chunked past the int range
 * of the stage-1 helper). */
GW_PLAT_INLINE void gw_plat_sleep_ms_ll(long long ms) {
    while (ms > 0) {
        int chunk = ms > 3600000 ? 3600000 : (int)ms;
        gw_plat_sleep_ms(chunk);
        ms -= chunk;
    }
}

GW_PLAT_INLINE long gw_plat_cpu_count(void) {
#if defined(_WIN32)
    SYSTEM_INFO info;
    GetSystemInfo(&info);
    return info.dwNumberOfProcessors
               ? (long)info.dwNumberOfProcessors
               : 1;
#else
    long n = 0;
#if defined(__linux__)
    cpu_set_t set;
    if (sched_getaffinity(0, sizeof set, &set) == 0)
        n = CPU_COUNT(&set);
#endif
    if (n <= 0) n = sysconf(_SC_NPROCESSORS_ONLN);
    return n > 0 ? n : 1;
#endif
}

GW_PLAT_INLINE long gw_plat_page_size(void) {
#if defined(_WIN32)
    SYSTEM_INFO info;
    GetSystemInfo(&info);
    return info.dwPageSize ? (long)info.dwPageSize : 4096;
#else
    long page = sysconf(_SC_PAGESIZE);
    return page > 0 ? page : 4096;
#endif
}

/* Reserve size bytes of usable stack preceded by one guard
 * page (no access). Returns the base of the whole mapping
 * (guard page first); the usable stack is base + page_size.
 * NULL on failure. gw_plat_stack_free takes the same size. */
GW_PLAT_INLINE void *gw_plat_stack_alloc(size_t size) {
    size_t page = (size_t)gw_plat_page_size();
#if defined(_WIN32)
    char *base = (char *)VirtualAlloc(NULL, size + page,
                                      MEM_RESERVE | MEM_COMMIT,
                                      PAGE_NOACCESS);
    DWORD old = 0;
    if (!base) return NULL;
    if (!VirtualProtect(base + page, size, PAGE_READWRITE,
                        &old)) {
        VirtualFree(base, 0, MEM_RELEASE);
        return NULL;
    }
    return base;
#else
    void *base = mmap(NULL, size + page, PROT_NONE,
                      MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (base == MAP_FAILED) return NULL;
    if (mprotect((char *)base + page, size,
                 PROT_READ | PROT_WRITE) != 0) {
        munmap(base, size + page);
        return NULL;
    }
    return base;
#endif
}

GW_PLAT_INLINE void gw_plat_stack_free(void *base, size_t size) {
    size_t page = (size_t)gw_plat_page_size();
    if (!base) return;
#if defined(_WIN32)
    (void)size;
    (void)page;
    VirtualFree(base, 0, MEM_RELEASE);
#else
    munmap(base, size + page);
#endif
}

/* Top (highest address) of the calling thread's stack, for
 * the GC root scan; fallback when the platform cannot say. */
GW_PLAT_INLINE uintptr_t gw_plat_stack_top(uintptr_t fallback) {
#if defined(_WIN32)
    ULONG_PTR low = 0, high = 0;
    GetCurrentThreadStackLimits(&low, &high);
    return high ? (uintptr_t)high : fallback;
#elif defined(__APPLE__)
    void *top = pthread_get_stackaddr_np(pthread_self());
    return top ? (uintptr_t)top : fallback;
#else
    pthread_attr_t attr;
    uintptr_t top = fallback;
    if (pthread_getattr_np(pthread_self(), &attr) == 0) {
        void *addr = NULL;
        size_t size = 0;
        if (pthread_attr_getstack(&attr, &addr, &size) == 0 &&
            addr && size)
            top = (uintptr_t)addr + size;
        pthread_attr_destroy(&attr);
    }
    return top;
#endif
}

/* Raise the main stack soft limit where the platform allows
 * and return the matching call-depth budget (1 KiB per
 * activation, capped at 100000), or -1 to keep the caller's
 * default. Windows cannot grow the main stack after start:
 * the budget is the reserved stack size, so deep recursion
 * fails cleanly instead of overflowing a 1 MiB default. */
GW_PLAT_INLINE long long gw_plat_stack_depth_limit(void) {
#if defined(_WIN32)
    ULONG_PTR low = 0, high = 0;
    MEMORY_BASIC_INFORMATION mbi;
    char here;
    GetCurrentThreadStackLimits(&low, &high);
    if (high > low) {
        long long depth = (long long)(high - low) / 1024;
        if (depth > 100000) depth = 100000;
        return depth > 0 ? depth : -1;
    }
    if (VirtualQuery(&here, &mbi, sizeof mbi) &&
        mbi.AllocationBase) {
        long long depth =
            (long long)((uintptr_t)&here -
                        (uintptr_t)mbi.AllocationBase) /
            1024;
        if (depth > 100000) depth = 100000;
        return depth > 0 ? depth : -1;
    }
    return -1;
#else
    struct rlimit rl;
    const rlim_t want = 256 * 1024 * 1024;
    long long limit;
    if (getrlimit(RLIMIT_STACK, &rl) != 0) return -1;
    if (rl.rlim_cur < want) {
        rlim_t old = rl.rlim_cur;
        rl.rlim_cur = rl.rlim_max == RLIM_INFINITY ||
                              rl.rlim_max > want
                          ? want
                          : rl.rlim_max;
        if (setrlimit(RLIMIT_STACK, &rl) == 0)
            getrlimit(RLIMIT_STACK, &rl);
        else
            rl.rlim_cur = old;
    }
    limit = rl.rlim_cur == RLIM_INFINITY
                ? 100000
                : (long long)(rl.rlim_cur / 1024);
    return limit > 100000 ? 100000 : limit;
#endif
}

/* Fill buf with cryptographically secure random bytes.
 * Returns 0 on success. */
GW_PLAT_INLINE int gw_plat_random_bytes(void *buf, size_t len) {
    unsigned char *p = (unsigned char *)buf;
#if defined(_WIN32)
    /* RtlGenRandom (SystemFunction036, advapi32): no extra
     * link dependency beyond the default system libraries. */
    extern int SystemFunction036(void *, unsigned long);
    while (len > 0) {
        unsigned long chunk =
            len > 0x40000000UL ? 0x40000000UL
                               : (unsigned long)len;
        if (!SystemFunction036(p, chunk)) return -1;
        p += chunk;
        len -= chunk;
    }
    return 0;
#else
    size_t got = 0;
#if defined(__linux__)
    while (got < len) {
        ssize_t n = getrandom(p + got, len - got, 0);
        if (n > 0) {
            got += (size_t)n;
            continue;
        }
        if (n < 0 && errno == EINTR) continue;
        break; /* fall through to /dev/urandom */
    }
    if (got == len) return 0;
    got = 0;
#endif
    {
        int fd = open("/dev/urandom", O_RDONLY);
        if (fd < 0) return -1;
        while (got < len) {
            ssize_t n = read(fd, p + got, len - got);
            if (n > 0) {
                got += (size_t)n;
                continue;
            }
            if (n < 0 && errno == EINTR) continue;
            close(fd);
            return -1;
        }
        close(fd);
    }
    return 0;
#endif
}

GW_PLAT_INLINE int gw_plat_strncasecmp(const char *a,
                                       const char *b, size_t n) {
#if defined(_WIN32)
    return _strnicmp(a, b, n);
#else
    return strncasecmp(a, b, n);
#endif
}

/* ---- environment, process identity ---- */

GW_PLAT_INLINE long long gw_plat_getpid(void) {
#if defined(_WIN32)
    return (long long)GetCurrentProcessId();
#else
    return (long long)getpid();
#endif
}

GW_PLAT_INLINE int gw_plat_env_set(const char *name,
                                   const char *value) {
#if defined(_WIN32)
    /* _putenv keeps the CRT environ (what getenv reads) and
     * the OS block in step; SetEnvironmentVariableA alone
     * would leave getenv stale. */
    size_t cap = strlen(name) + strlen(value) + 2;
    char *pair = (char *)malloc(cap);
    int rc;
    if (!pair) return -1;
    snprintf(pair, cap, "%s=%s", name, value);
    rc = _putenv(pair);
    free(pair);
    return rc == 0 ? 0 : -1;
#else
    return setenv(name, value, 1) == 0 ? 0 : -1;
#endif
}

GW_PLAT_INLINE int gw_plat_env_unset(const char *name) {
#if defined(_WIN32)
    /* _putenv with an empty value deletes the variable. */
    size_t cap = strlen(name) + 2;
    char *pair = (char *)malloc(cap);
    int rc;
    if (!pair) return -1;
    snprintf(pair, cap, "%s=", name);
    rc = _putenv(pair);
    free(pair);
    return rc == 0 ? 0 : -1;
#else
    return unsetenv(name) == 0 ? 0 : -1;
#endif
}

/* Current directory into buf; 0 on success. */
GW_PLAT_INLINE int gw_plat_cwd(char *buf, size_t cap) {
#if defined(_WIN32)
    DWORD n = GetCurrentDirectoryA((DWORD)cap, buf);
    return n && n < cap ? 0 : -1;
#else
    return getcwd(buf, cap) ? 0 : -1;
#endif
}

/* ---- files and directories ---- */

typedef struct {
    int exists;
    int is_dir;
    int is_file;
    long long size;
    /* POSIX permission bits where they exist; synthesized
     * from the read-only attribute on Windows (0444/0666,
     * 0777 for a directory). */
    int mode;
} gw_plat_file_info;

GW_PLAT_INLINE int gw_plat_file_stat(const char *path,
                                     gw_plat_file_info *info) {
    memset(info, 0, sizeof *info);
    info->mode = -1;
#if defined(_WIN32)
    {
        WIN32_FILE_ATTRIBUTE_DATA data;
        if (!GetFileAttributesExA(path, GetFileExInfoStandard,
                                  &data))
            return -1;
        info->exists = 1;
        info->is_dir =
            (data.dwFileAttributes &
             FILE_ATTRIBUTE_DIRECTORY) != 0;
        info->is_file = !info->is_dir;
        info->size =
            ((long long)data.nFileSizeHigh << 32) |
            (long long)data.nFileSizeLow;
        info->mode = info->is_dir
                         ? 0777
                         : (data.dwFileAttributes &
                            FILE_ATTRIBUTE_READONLY)
                               ? 0444
                               : 0666;
        return 0;
    }
#else
    {
        struct stat st;
        if (stat(path, &st) != 0) return -1;
        info->exists = 1;
        info->is_dir = S_ISDIR(st.st_mode) != 0;
        info->is_file = S_ISREG(st.st_mode) != 0;
        info->size = (long long)st.st_size;
        info->mode = (int)(st.st_mode & 07777);
        return 0;
    }
#endif
}

GW_PLAT_INLINE int gw_plat_file_exists(const char *path) {
    gw_plat_file_info info;
    return gw_plat_file_stat(path, &info) == 0 && info.exists;
}

GW_PLAT_INLINE int gw_plat_chmod(const char *path, int mode) {
#if defined(_WIN32)
    DWORD attrs = GetFileAttributesA(path);
    if (attrs == INVALID_FILE_ATTRIBUTES) return -1;
    if (mode & 0222)
        attrs &= ~(DWORD)FILE_ATTRIBUTE_READONLY;
    else
        attrs |= FILE_ATTRIBUTE_READONLY;
    return SetFileAttributesA(path, attrs) ? 0 : -1;
#else
    return chmod(path, (mode_t)mode) == 0 ? 0 : -1;
#endif
}

GW_PLAT_INLINE int gw_plat_delete_file(const char *path) {
#if defined(_WIN32)
    return DeleteFileA(path) ? 0 : -1;
#else
    return unlink(path) == 0 ? 0 : -1;
#endif
}

/* Rename, replacing an existing destination file. */
GW_PLAT_INLINE int gw_plat_rename_file(const char *from,
                                       const char *to) {
#if defined(_WIN32)
    return MoveFileExA(from, to,
                       MOVEFILE_REPLACE_EXISTING |
                           MOVEFILE_WRITE_THROUGH)
               ? 0
               : -1;
#else
    return rename(from, to) == 0 ? 0 : -1;
#endif
}

/* Create one directory level. Returns 0 when created, 1 when
 * something already exists there, -1 on failure. */
GW_PLAT_INLINE int gw_plat_mkdir_one(const char *path) {
#if defined(_WIN32)
    if (CreateDirectoryA(path, NULL)) return 0;
    return GetLastError() == ERROR_ALREADY_EXISTS ? 1 : -1;
#else
    if (mkdir(path, 0777) == 0) return 0;
    return errno == EEXIST ? 1 : -1;
#endif
}

/* Call cb(name, ctx) for every entry except "." and "..";
 * cb returns nonzero to stop early. Returns the number of
 * entries visited, or -1 when the directory cannot be read. */
GW_PLAT_INLINE int gw_plat_list_dir(
    const char *path, int (*cb)(const char *name, void *ctx),
    void *ctx) {
    int count = 0;
#if defined(_WIN32)
    size_t cap = strlen(path) + 8;
    char *pattern = (char *)malloc(cap);
    WIN32_FIND_DATAA data;
    HANDLE find;
    if (!pattern) return -1;
    snprintf(pattern, cap, "%s%s*", path,
             path[0] && (path[strlen(path) - 1] == '/' ||
                         path[strlen(path) - 1] == '\\')
                 ? ""
                 : "\\");
    find = FindFirstFileA(pattern, &data);
    free(pattern);
    if (find == INVALID_HANDLE_VALUE) return -1;
    for (;;) {
        if (strcmp(data.cFileName, ".") != 0 &&
            strcmp(data.cFileName, "..") != 0) {
            count++;
            if (cb(data.cFileName, ctx)) break;
        }
        if (!FindNextFileA(find, &data)) break;
    }
    FindClose(find);
    return count;
#else
    DIR *dir = opendir(path);
    struct dirent *entry;
    if (!dir) return -1;
    while ((entry = readdir(dir)) != NULL) {
        if (strcmp(entry->d_name, ".") == 0 ||
            strcmp(entry->d_name, "..") == 0)
            continue;
        count++;
        if (cb(entry->d_name, ctx)) break;
    }
    closedir(dir);
    return count;
#endif
}

/* Write data to path atomically: a unique temp file beside
 * the target, flushed to disk, then renamed over it, so a
 * crash never leaves a torn target. mode is the POSIX
 * permission set (read-only bit only on Windows). counter
 * seeds the temp name uniqueness. Returns 0 on success. */
GW_PLAT_INLINE int gw_plat_write_atomic(const char *path,
                                        const void *data,
                                        size_t len, int mode,
                                        long long counter) {
    size_t cap = strlen(path) + 64;
    char *temp = (char *)malloc(cap);
    int attempt, ok = 0;
    if (!temp) return -1;
#if defined(_WIN32)
    {
        HANDLE file = INVALID_HANDLE_VALUE;
        for (attempt = 0; attempt < 100; attempt++) {
            snprintf(temp, cap, "%s.tmp.%lld.%lld", path,
                     gw_plat_getpid(), counter + attempt);
            file = CreateFileA(temp, GENERIC_WRITE, 0, NULL,
                               CREATE_NEW,
                               FILE_ATTRIBUTE_NORMAL, NULL);
            if (file != INVALID_HANDLE_VALUE) break;
            if (GetLastError() != ERROR_FILE_EXISTS) break;
        }
        if (file == INVALID_HANDLE_VALUE) {
            free(temp);
            return -1;
        }
        ok = 1;
        {
            const char *p = (const char *)data;
            size_t done = 0;
            while (done < len) {
                DWORD chunk = len - done > 0x40000000
                                  ? 0x40000000
                                  : (DWORD)(len - done);
                DWORD wrote = 0;
                if (!WriteFile(file, p + done, chunk, &wrote,
                               NULL) ||
                    wrote == 0) {
                    ok = 0;
                    break;
                }
                done += wrote;
            }
        }
        if (ok && !FlushFileBuffers(file)) ok = 0;
        if (!CloseHandle(file)) ok = 0;
        if (!ok || gw_plat_rename_file(temp, path) != 0) {
            DeleteFileA(temp);
            free(temp);
            return -1;
        }
        free(temp);
        if (!(mode & 0222)) gw_plat_chmod(path, mode);
        return 0;
    }
#else
    {
        int fd = -1;
        for (attempt = 0; attempt < 100; attempt++) {
            snprintf(temp, cap, "%s.tmp.%lld.%lld", path,
                     gw_plat_getpid(), counter + attempt);
            fd = open(temp, O_WRONLY | O_CREAT | O_EXCL, 0600);
            if (fd >= 0 || errno != EEXIST) break;
        }
        if (fd < 0) {
            free(temp);
            return -1;
        }
        ok = 1;
        {
            const char *p = (const char *)data;
            size_t done = 0;
            while (done < len) {
                ssize_t wrote = write(fd, p + done, len - done);
                if (wrote > 0) {
                    done += (size_t)wrote;
                    continue;
                }
                if (wrote < 0 && errno == EINTR) continue;
                ok = 0;
                break;
            }
        }
        if (ok && fchmod(fd, (mode_t)mode) != 0) ok = 0;
        if (ok && fsync(fd) != 0) ok = 0;
        if (close(fd) != 0) ok = 0;
        if (!ok || rename(temp, path) != 0) {
            unlink(temp);
            free(temp);
            return -1;
        }
        free(temp);
        /* Durability of the rename itself; best effort. */
        {
            char *copy = (char *)malloc(strlen(path) + 1);
            if (copy) {
                char *slash;
                const char *dir = ".";
                strcpy(copy, path);
                slash = strrchr(copy, '/');
                if (slash == copy) dir = "/";
                else if (slash) {
                    *slash = 0;
                    dir = copy;
                }
                {
                    int dfd = open(dir, O_RDONLY);
                    if (dfd >= 0) {
                        fsync(dfd);
                        close(dfd);
                    }
                }
                free(copy);
            }
        }
        return 0;
    }
#endif
}

/* ---- raw terminal ---- */

typedef struct {
#if defined(_WIN32)
    unsigned long saved_mode;
    int saved_valid;
#else
    struct termios saved;
#endif
    int raw_on;
} gw_plat_term;

GW_PLAT_INLINE void gw_plat_term_restore(gw_plat_term *term) {
    if (!term->raw_on) return;
#if defined(_WIN32)
    if (term->saved_valid)
        SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE),
                       (DWORD)term->saved_mode);
#else
    tcsetattr(STDIN_FILENO, TCSANOW, &term->saved);
#endif
    term->raw_on = 0;
}

/* Switch stdin to raw mode (no echo, no line buffering, no
 * signal keys; arrow keys as ESC [ A/B/C/D where the console
 * supports virtual-terminal input) or back. Returns 1 on
 * success, 0 when stdin is not a terminal. The caller
 * registers its own atexit restore. */
GW_PLAT_INLINE int gw_plat_term_raw(gw_plat_term *term, int on) {
    if (!on) {
        gw_plat_term_restore(term);
        return 1;
    }
    if (term->raw_on) return 1;
#if defined(_WIN32)
    {
        HANDLE in = GetStdHandle(STD_INPUT_HANDLE);
        DWORD mode = 0, raw;
        if (!in || in == INVALID_HANDLE_VALUE ||
            !GetConsoleMode(in, &mode))
            return 0;
        term->saved_mode = mode;
        term->saved_valid = 1;
        raw = mode & ~(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT |
                       ENABLE_PROCESSED_INPUT);
        raw |= ENABLE_VIRTUAL_TERMINAL_INPUT;
        if (!SetConsoleMode(in, raw)) {
            /* Older console without VT input: raw without it
             * still gives single-key reads (arrows arrive as
             * console key records, not escape bytes). */
            raw &= ~(DWORD)ENABLE_VIRTUAL_TERMINAL_INPUT;
            if (!SetConsoleMode(in, raw)) return 0;
        }
        term->raw_on = 1;
        return 1;
    }
#else
    {
        struct termios raw;
        if (!isatty(STDIN_FILENO)) return 0;
        if (tcgetattr(STDIN_FILENO, &term->saved) != 0)
            return 0;
        raw = term->saved;
        raw.c_iflag &= ~(BRKINT | ICRNL | INPCK | ISTRIP | IXON);
        raw.c_oflag &= ~OPOST;
        raw.c_cflag |= CS8;
        raw.c_lflag &= ~(ECHO | ICANON | IEXTEN | ISIG);
        raw.c_cc[VMIN] = 0;
        raw.c_cc[VTIME] = 0;
        if (tcsetattr(STDIN_FILENO, TCSANOW, &raw) != 0)
            return 0;
        term->raw_on = 1;
        return 1;
    }
#endif
}

/* Wait up to timeout_ms for stdin bytes and read what is
 * there. Returns the byte count, 0 on timeout or EOF. */
GW_PLAT_INLINE int gw_plat_term_read_key(void *buf, size_t cap,
                                         long long timeout_ms) {
    if (timeout_ms < 0) timeout_ms = 0;
#if defined(_WIN32)
    {
        HANDLE in = GetStdHandle(STD_INPUT_HANDLE);
        DWORD wait = timeout_ms > 2147483647LL
                         ? 2147483647UL
                         : (DWORD)timeout_ms;
        DWORD n = 0;
        if (!in || in == INVALID_HANDLE_VALUE) return 0;
        if (WaitForSingleObject(in, wait) != WAIT_OBJECT_0)
            return 0;
        if (!ReadFile(in, buf,
                      cap > 0x40000000 ? 0x40000000
                                       : (DWORD)cap,
                      &n, NULL))
            return 0;
        return (int)n;
    }
#else
    {
        struct pollfd pfd;
        ssize_t n;
        pfd.fd = STDIN_FILENO;
        pfd.events = POLLIN;
        pfd.revents = 0;
        if (poll(&pfd, 1,
                 timeout_ms > 2147483647LL
                     ? 2147483647
                     : (int)timeout_ms) <= 0 ||
            !(pfd.revents & POLLIN))
            return 0;
        n = read(STDIN_FILENO, buf, cap);
        return n > 0 ? (int)n : 0;
    }
#endif
}

/* ---- SIGPIPE guard ---- */

typedef struct {
#if defined(_WIN32)
    int active;
#else
    struct sigaction old_action;
    int active;
#endif
} gw_plat_sigpipe_guard;

/* Ignore SIGPIPE until gw_plat_sigpipe_restore; a no-op on
 * Windows, which has no SIGPIPE. Spawned children keep the
 * default disposition either way (see gw_plat_spawn). */
GW_PLAT_INLINE void gw_plat_sigpipe_ignore(
    gw_plat_sigpipe_guard *guard) {
    guard->active = 0;
#if !defined(_WIN32)
    {
        struct sigaction ignore;
        memset(&ignore, 0, sizeof ignore);
        ignore.sa_handler = SIG_IGN;
        sigemptyset(&ignore.sa_mask);
        guard->active =
            sigaction(SIGPIPE, &ignore, &guard->old_action) ==
            0;
    }
#endif
}

GW_PLAT_INLINE void gw_plat_sigpipe_restore(
    gw_plat_sigpipe_guard *guard) {
#if !defined(_WIN32)
    if (guard->active)
        sigaction(SIGPIPE, &guard->old_action, NULL);
#endif
    guard->active = 0;
}

/* ---- sockets, stage 2 ---- */

GW_PLAT_INLINE int gw_plat_socket_error_interrupt(int err) {
#if defined(_WIN32)
    return err == WSAEINTR;
#else
    return err == EINTR;
#endif
}

GW_PLAT_INLINE int gw_plat_socket_error_in_progress(int err) {
#if defined(_WIN32)
    return err == WSAEWOULDBLOCK || err == WSAEINPROGRESS;
#else
    return err == EINPROGRESS;
#endif
}

/* Ask the OS not to raise SIGPIPE on this socket (macOS
 * SO_NOSIGPIPE); a no-op where sends already suppress it. */
GW_PLAT_INLINE void gw_plat_socket_no_sigpipe(gw_plat_socket s) {
#if defined(SO_NOSIGPIPE) && !defined(_WIN32)
    int yes = 1;
    setsockopt((int)s, SOL_SOCKET, SO_NOSIGPIPE, &yes,
               sizeof yes);
#else
    (void)s;
#endif
}

GW_PLAT_INLINE int gw_plat_socket_set_reuseaddr(
    gw_plat_socket s) {
    int yes = 1;
#if defined(_WIN32)
    return setsockopt((SOCKET)s, SOL_SOCKET, SO_REUSEADDR,
                      (const char *)&yes, sizeof yes) == 0
               ? 0
               : -1;
#else
    return setsockopt((int)s, SOL_SOCKET, SO_REUSEADDR, &yes,
                      sizeof yes) == 0
               ? 0
               : -1;
#endif
}

/* Receive/send timeouts in milliseconds (both directions). */
GW_PLAT_INLINE int gw_plat_socket_set_timeouts(gw_plat_socket s,
                                               long long ms) {
#if defined(_WIN32)
    DWORD value = ms < 0 ? 0
                  : ms > 2147483647LL ? 2147483647UL
                                      : (DWORD)ms;
    int a = setsockopt((SOCKET)s, SOL_SOCKET, SO_RCVTIMEO,
                       (const char *)&value, sizeof value);
    int b = setsockopt((SOCKET)s, SOL_SOCKET, SO_SNDTIMEO,
                       (const char *)&value, sizeof value);
    return a == 0 && b == 0 ? 0 : -1;
#else
    struct timeval tv;
    int a, b;
    if (ms < 0) ms = 0;
    tv.tv_sec = (time_t)(ms / 1000);
    tv.tv_usec = (suseconds_t)(ms % 1000) * 1000;
    a = setsockopt((int)s, SOL_SOCKET, SO_RCVTIMEO, &tv,
                   sizeof tv);
    b = setsockopt((int)s, SOL_SOCKET, SO_SNDTIMEO, &tv,
                   sizeof tv);
    return a == 0 && b == 0 ? 0 : -1;
#endif
}

GW_PLAT_INLINE int gw_plat_socket_bind_any(gw_plat_socket s,
                                           int port) {
    struct sockaddr_in addr;
    memset(&addr, 0, sizeof addr);
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(INADDR_ANY);
    addr.sin_port = htons((unsigned short)port);
#if defined(_WIN32)
    return bind((SOCKET)s, (struct sockaddr *)&addr,
                sizeof addr) == 0
               ? 0
               : -1;
#else
    return bind((int)s, (struct sockaddr *)&addr,
                sizeof addr) == 0
               ? 0
               : -1;
#endif
}

GW_PLAT_INLINE int gw_plat_socket_listen(gw_plat_socket s,
                                         int backlog) {
#if defined(_WIN32)
    return listen((SOCKET)s, backlog) == 0 ? 0 : -1;
#else
    return listen((int)s, backlog) == 0 ? 0 : -1;
#endif
}

GW_PLAT_INLINE gw_plat_socket gw_plat_socket_accept(
    gw_plat_socket s) {
#if defined(_WIN32)
    SOCKET client = accept((SOCKET)s, NULL, NULL);
    return client == INVALID_SOCKET ? GW_PLAT_INVALID_SOCKET
                                    : (gw_plat_socket)client;
#else
    int client = accept((int)s, NULL, NULL);
    return client < 0 ? GW_PLAT_INVALID_SOCKET
                      : (gw_plat_socket)client;
#endif
}

/* Local port of a bound socket, or -1. */
GW_PLAT_INLINE int gw_plat_socket_local_port(gw_plat_socket s) {
    struct sockaddr_in addr;
#if defined(_WIN32)
    int size = sizeof addr;
    if (getsockname((SOCKET)s, (struct sockaddr *)&addr,
                    &size) != 0)
        return -1;
#else
    socklen_t size = sizeof addr;
    if (getsockname((int)s, (struct sockaddr *)&addr, &size) !=
        0)
        return -1;
#endif
    return ntohs(addr.sin_port);
}

/* One nonblocking send/recv attempt on a socket whose mode
 * the caller does not control: MSG_DONTWAIT where it exists,
 * a nonblocking toggle around the call where it does not
 * (macOS, Windows). -1 with gw_plat_socket_error set on
 * failure, including would-block. */
GW_PLAT_INLINE gw_plat_ssize gw_plat_socket_send_dontwait(
    gw_plat_socket s, const void *buf, size_t len) {
#if defined(_WIN32)
    gw_plat_ssize n;
    int err;
    gw_plat_socket_set_nonblock(s, 1);
    n = gw_plat_socket_send(s, buf, len);
    err = gw_plat_socket_error();
    gw_plat_socket_set_nonblock(s, 0);
    if (n < 0) WSASetLastError(err);
    return n;
#elif defined(MSG_DONTWAIT)
    ssize_t n = send((int)s, buf, len,
                     MSG_DONTWAIT |
#ifdef MSG_NOSIGNAL
                         MSG_NOSIGNAL
#else
                         0
#endif
    );
    return n < 0 ? -1 : (gw_plat_ssize)n;
#else
    int flags = fcntl((int)s, F_GETFL, 0);
    ssize_t n;
    int saved;
    if (flags >= 0 && !(flags & O_NONBLOCK))
        fcntl((int)s, F_SETFL, flags | O_NONBLOCK);
    n = gw_plat_socket_send(s, buf, len);
    saved = errno;
    if (flags >= 0 && !(flags & O_NONBLOCK))
        fcntl((int)s, F_SETFL, flags);
    errno = saved;
    return n;
#endif
}

GW_PLAT_INLINE gw_plat_ssize gw_plat_socket_recv_dontwait(
    gw_plat_socket s, void *buf, size_t len) {
#if defined(_WIN32)
    gw_plat_ssize n;
    int err;
    gw_plat_socket_set_nonblock(s, 1);
    n = gw_plat_socket_recv(s, buf, len);
    err = gw_plat_socket_error();
    gw_plat_socket_set_nonblock(s, 0);
    if (n < 0) WSASetLastError(err);
    return n;
#elif defined(MSG_DONTWAIT)
    ssize_t n = recv((int)s, buf, len, MSG_DONTWAIT);
    return n < 0 ? -1 : (gw_plat_ssize)n;
#else
    int flags = fcntl((int)s, F_GETFL, 0);
    ssize_t n;
    int saved;
    if (flags >= 0 && !(flags & O_NONBLOCK))
        fcntl((int)s, F_SETFL, flags | O_NONBLOCK);
    n = gw_plat_socket_recv(s, buf, len);
    saved = errno;
    if (flags >= 0 && !(flags & O_NONBLOCK))
        fcntl((int)s, F_SETFL, flags);
    errno = saved;
    return n;
#endif
}

/* Resolve host:port and connect to the first address that
 * accepts. connect_timeout_ms < 0 connects blocking;
 * otherwise the whole attempt is bounded by that deadline
 * and the socket is returned blocking again. io_timeout_ms
 * >= 0 sets receive/send timeouts on the connected socket.
 * GW_PLAT_INVALID_SOCKET on failure. */
GW_PLAT_INLINE gw_plat_socket gw_plat_tcp_connect(
    const char *host, int port, long long connect_timeout_ms,
    long long io_timeout_ms) {
    char port_text[16];
    struct addrinfo hints, *addrs = NULL, *ai;
    gw_plat_socket result = GW_PLAT_INVALID_SOCKET;
    long long deadline = connect_timeout_ms < 0
                             ? -1
                             : gw_plat_now_ms() +
                                   connect_timeout_ms;
    snprintf(port_text, sizeof port_text, "%d", port);
    memset(&hints, 0, sizeof hints);
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_family = AF_UNSPEC;
    if (getaddrinfo(host, port_text, &hints, &addrs) != 0)
        return GW_PLAT_INVALID_SOCKET;
    for (ai = addrs; ai; ai = ai->ai_next) {
        gw_plat_socket s = gw_plat_socket_create(
            ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        int connected;
        if (s == GW_PLAT_INVALID_SOCKET) continue;
        gw_plat_socket_no_sigpipe(s);
        if (io_timeout_ms >= 0)
            gw_plat_socket_set_timeouts(s, io_timeout_ms);
        if (connect_timeout_ms >= 0)
            gw_plat_socket_set_nonblock(s, 1);
#if defined(_WIN32)
        connected =
            connect((SOCKET)s, ai->ai_addr,
                    (int)ai->ai_addrlen) == 0;
#else
        connected =
            connect((int)s, ai->ai_addr, ai->ai_addrlen) == 0;
#endif
        if (!connected && connect_timeout_ms >= 0 &&
            gw_plat_socket_error_in_progress(
                gw_plat_socket_error())) {
            gw_plat_pollfd pfd;
            long long wait = deadline - gw_plat_now_ms();
            pfd.fd = s;
            pfd.events = GW_PLAT_POLLOUT;
            pfd.revents = 0;
            if (wait >= 0 &&
                gw_plat_socket_poll(
                    &pfd, 1,
                    wait > 2147483647LL ? 2147483647
                                         : (int)wait) > 0 &&
                !(pfd.revents & (GW_PLAT_POLLERR |
                                 GW_PLAT_POLLHUP |
                                 GW_PLAT_POLLNVAL))) {
                int error = 0;
#if defined(_WIN32)
                int size = sizeof error;
                connected =
                    getsockopt((SOCKET)s, SOL_SOCKET, SO_ERROR,
                               (char *)&error, &size) == 0 &&
                    error == 0;
#else
                socklen_t size = sizeof error;
                connected =
                    getsockopt((int)s, SOL_SOCKET, SO_ERROR,
                               &error, &size) == 0 &&
                    error == 0;
#endif
            }
        }
        if (connected) {
            if (connect_timeout_ms >= 0)
                gw_plat_socket_set_nonblock(s, 0);
            result = s;
            break;
        }
        gw_plat_socket_close(s);
        if (deadline >= 0 && gw_plat_now_ms() >= deadline)
            break;
    }
    freeaddrinfo(addrs);
    return result;
}

/* ---- readiness reactor ----
 * Level-triggered readiness over a registered socket set:
 * epoll on Linux, poll/WSAPoll over a snapshot elsewhere, so
 * a task doing one bounded chunk per wakeup is re-notified
 * while data remains. One owner thread at a time; do not
 * add/remove/close while another thread waits. */

typedef struct {
    gw_plat_socket fd;
    int want_write;
} gw_plat_reactor_entry;

typedef struct {
    int epfd; /* Linux epoll fd, -1 elsewhere */
    gw_plat_reactor_entry *entries;
    size_t len;
    size_t cap;
} gw_plat_reactor;

GW_PLAT_INLINE int gw_plat_reactor_init(gw_plat_reactor *r) {
    r->epfd = -1;
    r->entries = NULL;
    r->len = 0;
    r->cap = 0;
#if defined(__linux__) && !defined(_WIN32)
    r->epfd = epoll_create1(EPOLL_CLOEXEC);
    if (r->epfd < 0) return -1;
#endif
    return 0;
}

GW_PLAT_INLINE void gw_plat_reactor_destroy(gw_plat_reactor *r) {
#if defined(__linux__) && !defined(_WIN32)
    if (r->epfd >= 0) close(r->epfd);
#endif
    r->epfd = -1;
    free(r->entries);
    r->entries = NULL;
    r->len = 0;
    r->cap = 0;
}

/* op: 0 add, 1 modify want_write, 2 delete. */
GW_PLAT_INLINE int gw_plat_reactor_ctl(gw_plat_reactor *r,
                                       gw_plat_socket fd,
                                       int want_write, int op) {
    size_t i;
    gw_plat_reactor_entry *entry = NULL;
    for (i = 0; i < r->len; i++)
        if (r->entries[i].fd == fd) entry = &r->entries[i];
    if (op == 0 && entry) return -1;
    if (op != 0 && !entry) return -1;
#if defined(__linux__) && !defined(_WIN32)
    {
        struct epoll_event event;
        int ctl = op == 0 ? EPOLL_CTL_ADD
                  : op == 1 ? EPOLL_CTL_MOD
                            : EPOLL_CTL_DEL;
        memset(&event, 0, sizeof event);
        event.events = EPOLLIN | EPOLLRDHUP |
                       (want_write ? EPOLLOUT : 0);
        event.data.fd = (int)fd;
        if (epoll_ctl(r->epfd, ctl, (int)fd, &event) != 0)
            return -1;
    }
#endif
    if (op == 0) {
        if (r->len == r->cap) {
            size_t cap = r->cap ? r->cap * 2 : 64;
            gw_plat_reactor_entry *grown =
                (gw_plat_reactor_entry *)realloc(
                    r->entries, cap * sizeof *grown);
            if (!grown) {
#if defined(__linux__) && !defined(_WIN32)
                epoll_ctl(r->epfd, EPOLL_CTL_DEL, (int)fd,
                          NULL);
#endif
                return -1;
            }
            r->entries = grown;
            r->cap = cap;
        }
        r->entries[r->len].fd = fd;
        r->entries[r->len].want_write = want_write != 0;
        r->len++;
    } else if (op == 1) {
        entry->want_write = want_write != 0;
    } else {
        *entry = r->entries[r->len - 1];
        r->len--;
    }
    return 0;
}

/* Wait for readiness; fills up to max (fd, flags) pairs,
 * flags 1 readable, 2 writable, 4 error/hangup (with 1 set
 * when a peer half-close still has to be read to EOF).
 * timeout_ms < 0 waits forever. Returns the ready count,
 * 0 on timeout, -1 on error. */
GW_PLAT_INLINE int gw_plat_reactor_wait(gw_plat_reactor *r,
                                        long long timeout_ms,
                                        gw_plat_socket *out_fds,
                                        int *out_flags, int max) {
    long long deadline =
        timeout_ms < 0 ? -1 : gw_plat_now_ms() + timeout_ms;
    if (max <= 0) return 0;
#if defined(__linux__) && !defined(_WIN32)
    {
        struct epoll_event events[512];
        int want = max < 512 ? max : 512;
        int ready, i;
        for (;;) {
            long long wait =
                timeout_ms < 0 ? -1
                               : deadline - gw_plat_now_ms();
            if (timeout_ms >= 0 && wait < 0) wait = 0;
            ready = epoll_wait(
                r->epfd, events, want,
                wait > 2147483647LL ? 2147483647 : (int)wait);
            if (ready >= 0 || errno != EINTR) break;
            if (timeout_ms >= 0 &&
                gw_plat_now_ms() >= deadline) {
                ready = 0;
                break;
            }
        }
        if (ready <= 0) return ready < 0 ? -1 : 0;
        for (i = 0; i < ready; i++) {
            unsigned got = events[i].events;
            int flags = 0;
            if (got & (EPOLLIN | EPOLLPRI | EPOLLRDHUP))
                flags |= 1;
            if (got & EPOLLOUT) flags |= 2;
            if (got & (EPOLLERR | EPOLLHUP | EPOLLRDHUP))
                flags |= 4;
            out_fds[i] = events[i].data.fd;
            out_flags[i] = flags;
        }
        return ready;
    }
#else
    {
        size_t count = r->len, i;
        gw_plat_pollfd *pfds;
        int ready, at = 0;
        if (!count) {
            if (timeout_ms > 0)
                gw_plat_sleep_ms_ll(timeout_ms);
            return 0;
        }
        pfds = (gw_plat_pollfd *)malloc(count * sizeof *pfds);
        if (!pfds) return -1;
        for (i = 0; i < count; i++) {
            pfds[i].fd = r->entries[i].fd;
            pfds[i].events =
                GW_PLAT_POLLIN |
                (r->entries[i].want_write ? GW_PLAT_POLLOUT
                                          : 0);
            pfds[i].revents = 0;
        }
        for (;;) {
            long long wait =
                timeout_ms < 0 ? -1
                               : deadline - gw_plat_now_ms();
            if (timeout_ms >= 0 && wait < 0) wait = 0;
            ready = gw_plat_socket_poll(
                pfds, (int)count,
                wait > 2147483647LL ? 2147483647 : (int)wait);
            if (ready >= 0 ||
                !gw_plat_socket_error_interrupt(
                    gw_plat_socket_error()))
                break;
            if (timeout_ms >= 0 &&
                gw_plat_now_ms() >= deadline) {
                ready = 0;
                break;
            }
        }
        if (ready > 0) {
            for (i = 0; i < count && at < max; i++) {
                int flags = 0;
                if (!pfds[i].revents) continue;
                if (pfds[i].revents &
                    (GW_PLAT_POLLIN | GW_PLAT_POLLHUP))
                    flags |= 1;
                if (pfds[i].revents & GW_PLAT_POLLOUT)
                    flags |= 2;
                if (pfds[i].revents & (GW_PLAT_POLLERR |
                                       GW_PLAT_POLLHUP |
                                       GW_PLAT_POLLNVAL))
                    flags |= 4;
                out_fds[at] = pfds[i].fd;
                out_flags[at] = flags;
                at++;
            }
            ready = at;
        }
        free(pfds);
        return ready < 0 ? -1 : ready;
    }
#endif
}

/* ---- subprocesses ---- */

typedef struct {
#if defined(_WIN32)
    void *handle; /* HANDLE */
    void *job;    /* job object HANDLE, or NULL */
    unsigned long pid;
#else
    pid_t pid;
#endif
    int exited;
    /* Exit code, or 128 + signal on POSIX. Meaningful once
     * gw_plat_process_wait has returned 1. */
    int exit_code;
} gw_plat_process;

/* Parent ends of the child's stdin/stdout/stderr pipes, or
 * GW_PLAT_INVALID_SOCKET for each stream not piped. On POSIX
 * these are fds; on Windows HANDLEs. Read/write/close them
 * through gw_plat_pipe_*; they are not sockets and cannot be
 * polled on Windows. */
typedef struct {
    gw_plat_socket in_fd;
    gw_plat_socket out_fd;
    gw_plat_socket err_fd;
} gw_plat_pipes;

GW_PLAT_INLINE gw_plat_ssize gw_plat_pipe_read(gw_plat_socket fd,
                                               void *buf,
                                               size_t len) {
#if defined(_WIN32)
    DWORD n = 0;
    if (!ReadFile((HANDLE)fd, buf, (DWORD)len, &n, NULL))
        return GetLastError() == ERROR_BROKEN_PIPE ? 0 : -1;
    return (gw_plat_ssize)n;
#else
    ssize_t n = read((int)fd, buf, len);
    return n < 0 ? -1 : (gw_plat_ssize)n;
#endif
}

GW_PLAT_INLINE gw_plat_ssize gw_plat_pipe_write(gw_plat_socket fd,
                                                const void *buf,
                                                size_t len) {
#if defined(_WIN32)
    DWORD n = 0;
    if (!WriteFile((HANDLE)fd, buf, (DWORD)len, &n, NULL))
        return -1;
    return (gw_plat_ssize)n;
#else
    ssize_t n = write((int)fd, buf, len);
    return n < 0 ? -1 : (gw_plat_ssize)n;
#endif
}

/* Cancel a blocking pipe read/write from another thread
 * (Windows CancelIoEx); a no-op on POSIX, where closing the
 * fd under a reader is not needed by the drain loop. */
GW_PLAT_INLINE int gw_plat_pipe_cancel(gw_plat_socket fd) {
    if (fd == GW_PLAT_INVALID_SOCKET) return 0;
#if defined(_WIN32)
    return CancelIoEx((HANDLE)fd, NULL) ? 0 : -1;
#else
    (void)fd;
    return 0;
#endif
}

GW_PLAT_INLINE int gw_plat_pipe_close(gw_plat_socket fd) {
    if (fd == GW_PLAT_INVALID_SOCKET) return 0;
#if defined(_WIN32)
    return CloseHandle((HANDLE)fd) ? 0 : -1;
#else
    return close((int)fd);
#endif
}

#if defined(_WIN32)
/* Append one argv item to a Windows command line, quoting by
 * the CommandLineToArgvW rules: quote when the item is empty
 * or holds a space, tab, or quote; double backslashes before
 * a quote or the closing quote. Returns the new length, or
 * -1 when cap would overflow. */
static int gw_plat_cmdline_append(char *buf, size_t cap, size_t len,
                                  const char *arg, int first) {
    size_t i;
    int quote = arg[0] == '\0';
    for (i = 0; arg[i]; i++)
        if (arg[i] == ' ' || arg[i] == '\t' || arg[i] == '"')
            quote = 1;
    if (!first) {
        if (len + 1 >= cap) return -1;
        buf[len++] = ' ';
    }
    if (!quote) {
        size_t n = strlen(arg);
        if (len + n >= cap) return -1;
        memcpy(buf + len, arg, n);
        return (int)(len + n);
    }
    if (len + 1 >= cap) return -1;
    buf[len++] = '"';
    for (i = 0;; i++) {
        size_t slashes = 0;
        while (arg[i] == '\\') {
            slashes++;
            i++;
        }
        if (arg[i] == '\0') {
            size_t k;
            for (k = 0; k < slashes * 2; k++) {
                if (len + 1 >= cap) return -1;
                buf[len++] = '\\';
            }
            break;
        }
        if (arg[i] == '"') {
            size_t k;
            for (k = 0; k < slashes * 2 + 1; k++) {
                if (len + 1 >= cap) return -1;
                buf[len++] = '\\';
            }
            if (len + 1 >= cap) return -1;
            buf[len++] = '"';
        } else {
            size_t k;
            for (k = 0; k < slashes; k++) {
                if (len + 1 >= cap) return -1;
                buf[len++] = '\\';
            }
            if (len + 1 >= cap) return -1;
            buf[len++] = arg[i];
        }
    }
    if (len + 1 >= cap) return -1;
    buf[len++] = '"';
    return (int)len;
}
#endif

/* Spawn argv (NULL-terminated, argv[0] searched on PATH) with
 * no shell. With want_pipes, the child's stdin/stdout/stderr
 * are pipes whose parent ends land in *pipes; otherwise the
 * child inherits this process's streams. On POSIX the child
 * gets its own session, so kill reaches its whole group; on
 * Windows it is created suspended, assigned to a job object
 * with kill-on-close, then resumed, so kill ends its whole
 * tree (when job creation fails, kill ends only the child).
 * A failed exec on
 * POSIX exits the child with 127, indistinguishable from the
 * program doing so, as gc_run_cmd has always reported; on
 * Windows CreateProcess reports it directly, so spawn
 * returns 1 for that same cannot-execute class (not found,
 * bad exe format, access denied, empty name) and the caller
 * reports 127. Returns 0 on success, -1 on other failures. */
GW_PLAT_INLINE int gw_plat_spawn(char *const argv[], int want_pipes,
                                 gw_plat_process *proc,
                                 gw_plat_pipes *pipes) {
    pipes->in_fd = GW_PLAT_INVALID_SOCKET;
    pipes->out_fd = GW_PLAT_INVALID_SOCKET;
    pipes->err_fd = GW_PLAT_INVALID_SOCKET;
    proc->exited = 0;
    proc->exit_code = -1;
#if defined(_WIN32)
    proc->handle = NULL;
    proc->job = NULL;
    proc->pid = 0;
#else
    proc->pid = -1;
#endif
#if defined(_WIN32)
    {
        HANDLE child_in = NULL, child_out = NULL, child_err = NULL;
        HANDLE parent_in = NULL, parent_out = NULL,
               parent_err = NULL;
        SECURITY_ATTRIBUTES sa;
        STARTUPINFOA si;
        PROCESS_INFORMATION pi;
        char *cmdline;
        size_t cap = 1, len = 0;
        int i, ok;
        for (i = 0; argv[i]; i++) cap += strlen(argv[i]) * 2 + 4;
        cmdline = (char *)malloc(cap);
        if (!cmdline) return -1;
        for (i = 0; argv[i]; i++) {
            int next = gw_plat_cmdline_append(cmdline, cap, len,
                                              argv[i], i == 0);
            if (next < 0) {
                free(cmdline);
                return -1;
            }
            len = (size_t)next;
        }
        cmdline[len] = '\0';
        memset(&sa, 0, sizeof sa);
        sa.nLength = sizeof sa;
        sa.bInheritHandle = TRUE;
        if (want_pipes) {
            if (!CreatePipe(&child_in, &parent_in, &sa, 0) ||
                !CreatePipe(&parent_out, &child_out, &sa, 0) ||
                !CreatePipe(&parent_err, &child_err, &sa, 0)) {
                if (child_in) CloseHandle(child_in);
                if (parent_in) CloseHandle(parent_in);
                if (child_out) CloseHandle(child_out);
                if (parent_out) CloseHandle(parent_out);
                if (child_err) CloseHandle(child_err);
                if (parent_err) CloseHandle(parent_err);
                free(cmdline);
                return -1;
            }
            SetHandleInformation(parent_in, HANDLE_FLAG_INHERIT, 0);
            SetHandleInformation(parent_out, HANDLE_FLAG_INHERIT, 0);
            SetHandleInformation(parent_err, HANDLE_FLAG_INHERIT, 0);
        }
        memset(&si, 0, sizeof si);
        si.cb = sizeof si;
        if (want_pipes) {
            si.dwFlags = STARTF_USESTDHANDLES;
            si.hStdInput = child_in;
            si.hStdOutput = child_out;
            si.hStdError = child_err;
        }
        memset(&pi, 0, sizeof pi);
        ok = argv[0][0] != '\0' &&
             CreateProcessA(NULL, cmdline, NULL, NULL,
                            want_pipes ? TRUE : FALSE,
                            CREATE_NEW_PROCESS_GROUP |
                                CREATE_SUSPENDED,
                            NULL, NULL,
                            &si, &pi);
        {
            DWORD err = ok ? 0 : GetLastError();
            free(cmdline);
            if (child_in) CloseHandle(child_in);
            if (child_out) CloseHandle(child_out);
            if (child_err) CloseHandle(child_err);
            if (!ok) {
                if (parent_in) CloseHandle(parent_in);
                if (parent_out) CloseHandle(parent_out);
                if (parent_err) CloseHandle(parent_err);
                /* Cannot execute: 2/3 not found, 5 access
                   denied, 123 invalid name, 193 bad exe
                   format, 206 name too long, 267 bad
                   directory, or the empty name above. */
                if (argv[0][0] == '\0' || err == 2 ||
                    err == 3 || err == 5 || err == 123 ||
                    err == 193 || err == 206 || err == 267)
                    return 1;
                return -1;
            }
        }
        {
            /* Job object before the child runs, so no
             * descendant can escape the tree kill. Failure
             * degrades to child-only kill, never to a failed
             * spawn. */
            HANDLE job = CreateJobObjectA(NULL, NULL);
            if (job) {
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits;
                memset(&limits, 0, sizeof limits);
                limits.BasicLimitInformation.LimitFlags =
                    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if (SetInformationJobObject(
                        job, JobObjectExtendedLimitInformation,
                        &limits, sizeof limits) &&
                    AssignProcessToJobObject(job, pi.hProcess))
                    proc->job = job;
                else
                    CloseHandle(job);
            }
        }
        ResumeThread(pi.hThread);
        CloseHandle(pi.hThread);
        proc->handle = pi.hProcess;
        proc->pid = (unsigned long)pi.dwProcessId;
        pipes->in_fd = (gw_plat_socket)parent_in;
        pipes->out_fd = (gw_plat_socket)parent_out;
        pipes->err_fd = (gw_plat_socket)parent_err;
        if (!want_pipes) {
            pipes->in_fd = GW_PLAT_INVALID_SOCKET;
            pipes->out_fd = GW_PLAT_INVALID_SOCKET;
            pipes->err_fd = GW_PLAT_INVALID_SOCKET;
        }
        return 0;
    }
#else
    {
        int in_pipe[2] = {-1, -1}, out_pipe[2] = {-1, -1},
            err_pipe[2] = {-1, -1};
        pid_t pid;
        if (want_pipes &&
            (pipe(in_pipe) || pipe(out_pipe) || pipe(err_pipe))) {
            if (in_pipe[0] >= 0) close(in_pipe[0]);
            if (in_pipe[1] >= 0) close(in_pipe[1]);
            if (out_pipe[0] >= 0) close(out_pipe[0]);
            if (out_pipe[1] >= 0) close(out_pipe[1]);
            if (err_pipe[0] >= 0) close(err_pipe[0]);
            if (err_pipe[1] >= 0) close(err_pipe[1]);
            return -1;
        }
        pid = fork();
        if (pid < 0) {
            if (want_pipes) {
                close(in_pipe[0]);
                close(in_pipe[1]);
                close(out_pipe[0]);
                close(out_pipe[1]);
                close(err_pipe[0]);
                close(err_pipe[1]);
            }
            return -1;
        }
        if (pid == 0) {
            /* The parent may ignore SIGPIPE while feeding the
             * child; the executed program keeps the default. */
            signal(SIGPIPE, SIG_DFL);
            setsid();
            if (want_pipes) {
                dup2(in_pipe[0], 0);
                dup2(out_pipe[1], 1);
                dup2(err_pipe[1], 2);
                close(in_pipe[0]);
                close(in_pipe[1]);
                close(out_pipe[0]);
                close(out_pipe[1]);
                close(err_pipe[0]);
                close(err_pipe[1]);
            }
            execvp(argv[0], argv);
            _exit(127);
        }
        proc->pid = pid;
        if (want_pipes) {
            close(in_pipe[0]);
            close(out_pipe[1]);
            close(err_pipe[1]);
            pipes->in_fd = in_pipe[1];
            pipes->out_fd = out_pipe[0];
            pipes->err_fd = err_pipe[0];
        }
        return 0;
    }
#endif
}

/* Wait up to timeout_ms for the child to exit (negative waits
 * forever). Returns 1 once exited, with exit_code set, 0 on
 * timeout, -1 on error. Safe to call again after it returns
 * 1. */
GW_PLAT_INLINE int gw_plat_process_wait(gw_plat_process *proc,
                                        int timeout_ms) {
    if (proc->exited) return 1;
#if defined(_WIN32)
    {
        DWORD rc = WaitForSingleObject(
            (HANDLE)proc->handle,
            timeout_ms < 0 ? INFINITE : (DWORD)timeout_ms);
        DWORD code = 0;
        if (rc == WAIT_TIMEOUT) return 0;
        if (rc != WAIT_OBJECT_0) return -1;
        if (!GetExitCodeProcess((HANDLE)proc->handle, &code))
            return -1;
        proc->exited = 1;
        proc->exit_code = (int)code;
        return 1;
    }
#else
    {
        int waited = 0;
        for (;;) {
            int status = 0;
            pid_t reaped = waitpid(proc->pid, &status,
                                   timeout_ms < 0 ? 0 : WNOHANG);
            if (reaped == proc->pid) {
                proc->exited = 1;
                if (WIFEXITED(status))
                    proc->exit_code = WEXITSTATUS(status);
                else if (WIFSIGNALED(status))
                    proc->exit_code = 128 + WTERMSIG(status);
                else
                    proc->exit_code = -1;
                return 1;
            }
            if (reaped < 0 && errno != EINTR) return -1;
            if (timeout_ms >= 0 && waited >= timeout_ms) return 0;
            gw_plat_sleep_ms(5);
            waited += 5;
        }
    }
#endif
}

/* End the child now: SIGKILL to its process group on POSIX
 * (spawn made it a session leader), TerminateJobObject on
 * Windows (the whole tree; TerminateProcess when no job).
 * The caller still waits to reap it. Returns 0 when the
 * kill was sent. */
GW_PLAT_INLINE int gw_plat_process_kill(gw_plat_process *proc) {
    if (proc->exited) return 0;
#if defined(_WIN32)
    if (proc->job)
        return TerminateJobObject((HANDLE)proc->job, 1) ? 0
                                                        : -1;
    return TerminateProcess((HANDLE)proc->handle, 1) ? 0 : -1;
#else
    if (kill(-proc->pid, SIGKILL) == 0) return 0;
    return kill(proc->pid, SIGKILL) == 0 ? 0 : -1;
#endif
}

/* Release the process handle. On POSIX the child is reaped by
 * waiting, so this only forgets the pid. */
GW_PLAT_INLINE void gw_plat_process_close(gw_plat_process *proc) {
#if defined(_WIN32)
    if (proc->job) {
        /* Clear kill-on-close first: releasing the handle
         * must not kill a child the caller chose to leave
         * running, matching the POSIX forget-the-pid rule. */
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits;
        memset(&limits, 0, sizeof limits);
        SetInformationJobObject(
            (HANDLE)proc->job,
            JobObjectExtendedLimitInformation, &limits,
            sizeof limits);
        CloseHandle((HANDLE)proc->job);
        proc->job = NULL;
    }
    if (proc->handle) CloseHandle((HANDLE)proc->handle);
    proc->handle = NULL;
#else
    proc->pid = -1;
#endif
}

#endif /* GW_PLATFORM_H */
