/* Platform abstraction for the native runtime: stage 1 of the
 * POSIX -> Win32 port.
 *
 * One header, header-only, C99, so runtime/gw.c can include it
 * wherever the backend writes the runtime sources, and the
 * self-hosted emitter can embed this same text later instead of
 * growing a second spelling. The POSIX branch is the behaviour
 * the runtime has today; the _WIN32 branch spells the same
 * operations with Winsock2 / Win32. MinGW provides winpthreads,
 * but nothing here relies on it, so MSVC stays possible.
 *
 * Covered: dynamic loading (dlopen), sockets (create / close /
 * nonblocking / send / recv / poll), threads with mutex and
 * condition variables, and subprocess spawn with pipes, wait
 * with a timeout, and kill.
 *
 * Not covered yet, and still POSIX in runtime/gw.c: the GC stack
 * scan, pthread_once / thread-local keys, epoll, termios,
 * directory walking, signals, and the poll-based drain loop in
 * gc_run_cmd (Windows pipe ends are HANDLEs, not pollable fds;
 * that loop needs an overlapped or reader-thread design).
 * Programs therefore still do not build on Windows; this header
 * is the layer those remaining pieces move onto, proven by
 * tools/check-platform.sh. */
#ifndef GW_PLATFORM_H
#define GW_PLATFORM_H

#include <stddef.h>
#include <stdint.h>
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
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>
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

/* ---- subprocesses ---- */

typedef struct {
#if defined(_WIN32)
    void *handle; /* HANDLE */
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
        return -1;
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
 * Windows it gets a new process group, but kill still ends
 * only the child (a job object is stage 2). A failed exec on
 * POSIX exits the child with 127, indistinguishable from the
 * program doing so, as gc_run_cmd has always reported.
 * Returns 0 on success. */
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
        ok = CreateProcessA(NULL, cmdline, NULL, NULL,
                            want_pipes ? TRUE : FALSE,
                            CREATE_NEW_PROCESS_GROUP, NULL, NULL,
                            &si, &pi);
        free(cmdline);
        if (child_in) CloseHandle(child_in);
        if (child_out) CloseHandle(child_out);
        if (child_err) CloseHandle(child_err);
        if (!ok) {
            if (parent_in) CloseHandle(parent_in);
            if (parent_out) CloseHandle(parent_out);
            if (parent_err) CloseHandle(parent_err);
            return -1;
        }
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
 * (spawn made it a session leader), TerminateProcess on
 * Windows (the child only, not its descendants). The caller
 * still waits to reap it. Returns 0 when the kill was sent. */
GW_PLAT_INLINE int gw_plat_process_kill(gw_plat_process *proc) {
    if (proc->exited) return 0;
#if defined(_WIN32)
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
    if (proc->handle) CloseHandle((HANDLE)proc->handle);
    proc->handle = NULL;
#else
    proc->pid = -1;
#endif
}

#endif /* GW_PLATFORM_H */
