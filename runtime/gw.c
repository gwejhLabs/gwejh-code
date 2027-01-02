#define _GNU_SOURCE
#define _POSIX_C_SOURCE 200809L
#define _DEFAULT_SOURCE
#if defined(__APPLE__)
/* Expose stack-address and socket helpers on macOS. */
#define _DARWIN_C_SOURCE 1
#endif
#define GW_RUNTIME_IMPL 1
#include "gw.h"
#include "gw_platform.h"
#include <limits.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <errno.h>
#if defined(__linux__)
#include <sys/prctl.h>
#include <sys/epoll.h>
#include <sys/mman.h>
#endif
#include <math.h>
#include <ctype.h>
#if !defined(_WIN32)
#include <strings.h>
#endif
/* Coroutine context switch: SysV x86-64, AAPCS64, and Win64
 * (stage 3 of the Windows port; the Win64 switch also swaps
 * the TEB stack bounds, see gc_ctx_switch). Windows on
 * aarch64 and other platforms keep thread-per-future. */
#if defined(__x86_64__) || (defined(__aarch64__) && !defined(_WIN32))
#define GC_CORO 1
#else
#define GC_CORO 0
#endif
/* Saved-context slots, pointer-sized on every platform (long
 * is 32-bit on Windows, so the context cannot be long[]).
 * Win64 needs callee-saved rbx/rbp/rdi/rsi/r12-r15, rsp, rip,
 * xmm6-xmm15 (16 bytes each) and the TEB stack base/limit:
 * 32 slots. SysV x86-64 and aarch64 fit in 16. */
#if defined(_WIN32) && defined(__x86_64__)
#define GW_CTX_REGS 32
#else
#define GW_CTX_REGS 16
#endif

/* The runtime object is built -Os for size (tools/native.sh), which
 * leaves the append/concat/map/sum slow paths unoptimized. Mark just
 * those hot functions O3; --gc-sections still prunes the rest. */
/* clang (the macOS system cc) has no optimize attribute. */
#if defined(__GNUC__) && !defined(__clang__) && !defined(__TINYC__)
#define GW_HOT __attribute__((optimize("O3"), hot))
#else
#define GW_HOT
#endif

/* A location is a 1-based line:column pair, not the source text. */
static GW_NORETURN void fail(gc_int loc, const char *error) {
    if (loc) fprintf(stderr, "%s:%lld:%lld ", gc_file, loc >> 32, loc & 0xffffffffLL);
    fprintf(stderr, "%s\n", error);
    exit(1);
}

/* Capability sandbox, stage 2: see the header comment at
 * the declarations. The mask is -1 while unrestricted; a
 * set GW_SANDBOX_ALLOW (even empty) turns it into the
 * granted bit set, parsed once so nothing the program does
 * later can widen it. GW_SANDBOX_FS / GW_SANDBOX_NET hold
 * the optional allowlists (unit-separator joined, set by
 * --allow-fs=DIR / --allow-net=HOST:PORT) and
 * GW_SANDBOX_OS=1 asks for the Landlock layer. An invalid
 * marker -- unknown, empty, or duplicated names, a list
 * without its capability, a list with no grant at all --
 * refuses to run at all (R012) rather than guessing a
 * wider grant. A compiler-entry binary (gwc itself,
 * built with GW_COMPILER_ENTRY; see gwc build
 * --compiler-entry) scrubs an inherited marker here,
 * before user code, so it never sandboxes the
 * compiler; plain builds never define it and no
 * source-level opt-out exists. */
static int gc_sandbox_mask = -1;
static int gc_sandbox_ready = 0;
static char **gc_sandbox_fs_roots = NULL;
static int gc_sandbox_fs_count = 0;
static char **gc_sandbox_net_hosts = NULL;
static long long *gc_sandbox_net_ports = NULL;
static int gc_sandbox_net_count = 0;
static int gc_sandbox_os = 0;
static int *gc_sandbox_fds = NULL;
static int gc_sandbox_fd_count = 0;
static int gc_sandbox_fd_cap = 0;
static gw_plat_mutex gc_sandbox_fd_mutex =
    GW_PLAT_MUTEX_INIT;

static void gc_sandbox_die(const char *message) {
    fprintf(stderr, "%s\n", message);
    fflush(stderr);
    exit(1);
}

static char *gc_sandbox_dup_range(const char *at,
                                          size_t len) {
    char *out = (char *)malloc(len + 1);
    if (!out) gc_sandbox_die("R004 out of memory");
    memcpy(out, at, len);
    out[len] = 0;
    return out;
}

static char *gc_sandbox_join2(const char *a,
                                      const char *b) {
    size_t la = strlen(a), lb = strlen(b);
    char *out = (char *)malloc(la + lb + 1);
    if (!out) gc_sandbox_die("R004 out of memory");
    memcpy(out, a, la);
    memcpy(out + la, b, lb + 1);
    return out;
}

/* Lexically normalize an absolute path: collapse repeated
 * separators and "." and resolve ".." without touching the
 * filesystem. Returns a fresh string, "/" at the least. */
static char *gc_sandbox_normalize(const char *path) {
    char *copy = gc_sandbox_dup_range(path, strlen(path));
    char **parts = NULL;
    int count = 0, cap = 0;
    char *at = copy;
    while (*at) {
        while (*at == '/') at++;
        if (!*at) break;
        char *start = at;
        while (*at && *at != '/') at++;
        size_t len = (size_t)(at - start);
        if (len == 1 && start[0] == '.') continue;
        if (len == 2 && start[0] == '.' && start[1] == '.') {
            if (count > 0) count--;
            continue;
        }
        if (count == cap) {
            cap = cap ? cap * 2 : 16;
            parts = (char **)realloc(parts,
                                     sizeof(char *) * (size_t)cap);
            if (!parts) gc_sandbox_die("R004 out of memory");
        }
        parts[count++] = gc_sandbox_dup_range(start, len);
    }
    free(copy);
    size_t total = 1;
    for (int i = 0; i < count; i++) total += strlen(parts[i]) + 1;
    char *out = (char *)malloc(total + 1);
    if (!out) gc_sandbox_die("R004 out of memory");
    char *w = out;
    if (count == 0) *w++ = '/';
    for (int i = 0; i < count; i++) {
        *w++ = '/';
        size_t len = strlen(parts[i]);
        memcpy(w, parts[i], len);
        w += len;
        free(parts[i]);
    }
    *w = 0;
    free(parts);
    return out;
}

/* Canonical form of a path for the allowlist check:
 * absolute (relative to the current directory), lexically
 * normalized, with every existing symlink component
 * resolved, including a dangling final symlink (whose
 * target a write would follow out of the root). A suffix
 * that does not exist yet is appended to the resolved
 * existing ancestor, so creating a file or directory
 * under a granted root works while ".." and symlink
 * escapes do not. NULL when resolution is impossible
 * (permission, symlink loop): the caller refuses, fail
 * closed. The check and the later open are not atomic, so
 * a symlink swapped in between by another process is a
 * residual race only the Landlock layer closes. */
static char *gc_sandbox_canonical(const char *path) {
    if (!path || !*path) return NULL;
    char *current = gc_sandbox_dup_range(path, strlen(path));
    for (int iter = 0; iter < 40; iter++) {
        char *absolute;
        if (current[0] == '/') {
            absolute = current;
        } else {
            size_t cap = 256;
            char *cwd = NULL;
            for (;;) {
                cwd = (char *)realloc(cwd, cap);
                if (!cwd) gc_sandbox_die("R004 out of memory");
                if (gw_plat_cwd(cwd, cap) == 0) break;
                if (cap > 65536) {
                    free(cwd);
                    free(current);
                    return NULL;
                }
                cap *= 2;
            }
            char *joined = gc_sandbox_join2(cwd, "/");
            free(cwd);
            absolute = gc_sandbox_join2(joined, current);
            free(joined);
            free(current);
        }
        char *norm = gc_sandbox_normalize(absolute);
        free(absolute);
#if defined(_WIN32)
        /* No realpath symlink resolution on the Windows
         * runtime yet: the lexical form is the check, and
         * junctions/symlinks are a documented residual. */
        return norm;
#else
        char resolved[4096];
        if (realpath(norm, resolved)) {
            free(norm);
            return gc_sandbox_dup_range(resolved,
                                         strlen(resolved));
        }
        /* Longest prefix that exists (lstat, so a dangling
         * symlink counts as existing and is resolved by
         * hand below). */
        char *prefix = gc_sandbox_dup_range(norm, strlen(norm));
        char *suffix = NULL;
        int restart = 0;
        for (;;) {
            struct stat st;
            if (lstat(prefix, &st) == 0) {
                if (S_ISLNK(st.st_mode)) {
                    char target[4096];
                    ssize_t n = readlink(prefix, target,
                                         sizeof(target) - 1);
                    if (n < 0) {
                        free(prefix);
                        free(suffix);
                        free(norm);
                        return NULL;
                    }
                    target[n] = 0;
                    char *base;
                    if (target[0] == '/') {
                        base = gc_sandbox_dup_range(
                            target, strlen(target));
                    } else {
                        char *slash = strrchr(prefix, '/');
                        char *dir = slash == prefix
                            ? gc_sandbox_dup_range("/", 1)
                            : gc_sandbox_dup_range(
                                  prefix,
                                  (size_t)(slash - prefix));
                        char *joined =
                            gc_sandbox_join2(dir, "/");
                        free(dir);
                        base = gc_sandbox_join2(joined, target);
                        free(joined);
                    }
                    if (suffix) {
                        char *joined =
                            gc_sandbox_join2(base, suffix);
                        free(base);
                        base = joined;
                    }
                    free(prefix);
                    free(suffix);
                    free(norm);
                    current = base;
                    restart = 1;
                    break;
                }
                if (!realpath(prefix, resolved)) {
                    free(prefix);
                    free(suffix);
                    free(norm);
                    return NULL;
                }
                char *out = suffix
                    ? gc_sandbox_join2(resolved, suffix)
                    : gc_sandbox_dup_range(resolved,
                                           strlen(resolved));
                free(prefix);
                free(suffix);
                free(norm);
                /* The resolved ancestor plus a normalized
                 * suffix is already canonical; normalize
                 * once more for the "/" ancestor case. */
                char *done = gc_sandbox_normalize(out);
                free(out);
                return done;
            }
            if (errno != ENOENT && errno != ENOTDIR) {
                free(prefix);
                free(suffix);
                free(norm);
                return NULL;
            }
            char *slash = strrchr(prefix, '/');
            if (!slash || slash == prefix) {
                /* Only "/" is left and even it did not
                 * lstat: give up, fail closed. */
                if (strcmp(prefix, "/") == 0) {
                    free(prefix);
                    free(suffix);
                    free(norm);
                    return NULL;
                }
                char *grown = gc_sandbox_join2(prefix, suffix
                                                    ? suffix
                                                    : "");
                free(prefix);
                free(suffix);
                suffix = grown;
                prefix = gc_sandbox_dup_range("/", 1);
                continue;
            }
            char *grown = gc_sandbox_join2(slash,
                                            suffix ? suffix : "");
            free(suffix);
            suffix = grown;
            *slash = 0;
        }
        if (!restart) return NULL;
#endif
    }
    free(current);
    return NULL;
}

static int gc_sandbox_within(const char *root,
                                      const char *path) {
    size_t len = strlen(root);
    if (len == 1 && root[0] == '/') return path[0] == '/';
    if (strncmp(root, path, len) != 0) return 0;
    return path[len] == 0 || path[len] == '/';
}

static void gc_sandbox_invalid_list(
    const char *name, const char *spec, const char *hint) {
    fprintf(stderr, "R012 sandbox: invalid %s '%s'; %s\n",
            name, spec, hint);
    fflush(stderr);
    exit(1);
}

/* Split a unit-separator list marker into fresh strings.
 * Empty entries and control characters are invalid: the
 * drivers reject them at the CLI, so one here means a
 * hand-set marker guessing at a grant. */
static char **gc_sandbox_split_list(
    const char *name, const char *spec, const char *hint,
    int *count_out) {
    char **items = NULL;
    int count = 0, cap = 0;
    const char *at = spec;
    for (;;) {
        const char *sep = strchr(at, '\x1f');
        size_t len = sep ? (size_t)(sep - at) : strlen(at);
        if (len == 0)
            gc_sandbox_invalid_list(name, spec, hint);
        for (size_t i = 0; i < len; i++) {
            unsigned char c = (unsigned char)at[i];
            if (c < 0x20 || c == 0x7f)
                gc_sandbox_invalid_list(name, spec, hint);
        }
        char *item = gc_sandbox_dup_range(at, len);
        for (int i = 0; i < count; i++) {
            if (strcmp(items[i], item) == 0)
                gc_sandbox_invalid_list(name, spec, hint);
        }
        if (count == cap) {
            cap = cap ? cap * 2 : 8;
            items = (char **)realloc(items,
                                     sizeof(char *) * (size_t)cap);
            if (!items) gc_sandbox_die("R004 out of memory");
        }
        items[count++] = item;
        if (!sep) break;
        at = sep + 1;
    }
    *count_out = count;
    return items;
}

static void gc_sandbox_parse_net_entry(
    const char *entry, const char *spec) {
    const char *hint =
        "use --allow-net=HOST:PORT (repeatable)";
    const char *colon = NULL;
    const char *host_at = entry;
    size_t host_len = 0;
    if (entry[0] == '[') {
        const char *close = strchr(entry, ']');
        if (!close || close[1] != ':')
            gc_sandbox_invalid_list("GW_SANDBOX_NET", spec,
                                     hint);
        host_at = entry + 1;
        host_len = (size_t)(close - host_at);
        colon = close + 1;
    } else {
        colon = strrchr(entry, ':');
        if (!colon)
            gc_sandbox_invalid_list("GW_SANDBOX_NET", spec,
                                     hint);
        host_len = (size_t)(colon - entry);
    }
    if (host_len == 0 || host_len > 253)
        gc_sandbox_invalid_list("GW_SANDBOX_NET", spec, hint);
    char *host = gc_sandbox_dup_range(host_at, host_len);
    for (size_t i = 0; host[i]; i++) {
        unsigned char c = (unsigned char)host[i];
        if (c >= 'A' && c <= 'Z') host[i] = (char)(c - 'A' + 'a');
        else if (!((c >= 'a' && c <= 'z') ||
                   (c >= '0' && c <= '9') || c == '.' ||
                   c == '-' || c == '*' || c == ':'))
            gc_sandbox_invalid_list("GW_SANDBOX_NET", spec,
                                     hint);
    }
    if (host[host_len - 1] == '.') host[host_len - 1] = 0;
    const char *star = strchr(host, '*');
    if (star && strcmp(host, "*") != 0 &&
        !(strncmp(host, "*.", 2) == 0 && !strchr(host + 2, '*') &&
          host[2] != 0))
        gc_sandbox_invalid_list("GW_SANDBOX_NET", spec, hint);
    const char *port_at = colon + 1;
    long long port = -1;
    if (strcmp(port_at, "*") != 0) {
        if (!*port_at)
            gc_sandbox_invalid_list("GW_SANDBOX_NET", spec,
                                     hint);
        port = 0;
        for (const char *p = port_at; *p; p++) {
            if (*p < '0' || *p > '9')
                gc_sandbox_invalid_list("GW_SANDBOX_NET", spec,
                                         hint);
            port = port * 10 + (*p - '0');
            if (port > 65535)
                gc_sandbox_invalid_list("GW_SANDBOX_NET", spec,
                                         hint);
        }
        if (port < 1)
            gc_sandbox_invalid_list("GW_SANDBOX_NET", spec,
                                     hint);
    }
    for (int i = 0; i < gc_sandbox_net_count; i++) {
        if (strcmp(gc_sandbox_net_hosts[i], host) == 0 &&
            gc_sandbox_net_ports[i] == port)
            gc_sandbox_invalid_list("GW_SANDBOX_NET", spec,
                                     hint);
    }
    int at = gc_sandbox_net_count++;
    gc_sandbox_net_hosts = (char **)realloc(
        gc_sandbox_net_hosts,
        sizeof(char *) * (size_t)gc_sandbox_net_count);
    gc_sandbox_net_ports = (long long *)realloc(
        gc_sandbox_net_ports,
        sizeof(long long) * (size_t)gc_sandbox_net_count);
    if (!gc_sandbox_net_hosts || !gc_sandbox_net_ports)
        gc_sandbox_die("R004 out of memory");
    gc_sandbox_net_hosts[at] = host;
    gc_sandbox_net_ports[at] = port;
}

#if defined(__linux__)
/* Landlock layer (--sandbox-os): kernel-enforced fs roots
 * and TCP ports on top of the builtin gate, applied once
 * in init before user code (and inherited by threads and
 * subprocesses). This is the only part that is OS
 * isolation, and only for what Landlock governs: file
 * access under the granted roots (plus the read-only
 * system exceptions below) and TCP bind/connect ports.
 * UDP, DNS resolution itself, signals, and resource use
 * are not governed. Seccomp was evaluated and not used:
 * a syscall filter cannot express "open only under this
 * root" or "connect only to this host", and an arch
 * specific BPF program that still lets glibc/musl DNS,
 * threads, and the granted operations run is a
 * portability liability next to Landlock's path rules. */
#ifndef __NR_landlock_create_ruleset
#define __NR_landlock_create_ruleset 444
#define __NR_landlock_add_rule 445
#define __NR_landlock_restrict_self 446
#endif
struct gc_ll_ruleset {
    unsigned long long handled_access_fs;
    unsigned long long handled_access_net;
};
struct gc_ll_path {
    unsigned long long allowed_access;
    int parent_fd;
} __attribute__((packed));
struct gc_ll_net {
    unsigned long long allowed_access;
    unsigned long long port;
};
/* FS rights by ABI: 1 execute, 2 write-file, 3 read-file,
 * 4 read-dir, 5 remove-dir, 6 remove-file, 7 make-char,
 * 8 make-dir, 9 make-reg, 10 make-sock, 11 make-fifo,
 * 12 make-block, 13 make-sym (ABI 1), 14 refer (ABI 2),
 * 15 truncate (ABI 3). Net rights (ABI 4): bind, connect. */
#define gc_LL_FS_ALL ((1ULL << 13) - 1)
#define gc_LL_FS_READ \
    ((1ULL << 0) | (1ULL << 2) | (1ULL << 3))
static int gc_sandbox_ll_add_path(
    int ruleset, const char *path,
    unsigned long long access) {
    int fd = open(path, O_PATH | O_CLOEXEC);
    if (fd < 0) return 0;
    struct stat st;
    if (fstat(fd, &st) == 0 && !S_ISDIR(st.st_mode)) {
        /* Directory-only rights on a file rule are
         * EINVAL; keep the file rights (execute, write,
         * read, truncate). */
        access &= (1ULL << 0) | (1ULL << 1) | (1ULL << 2) |
                  (1ULL << 14);
    }
    struct gc_ll_path rule;
    rule.allowed_access = access;
    rule.parent_fd = fd;
    long rc = syscall(__NR_landlock_add_rule, ruleset, 1,
                      &rule, 0);
    close(fd);
    return rc == 0;
}
static void gc_sandbox_apply_os(void) {
    long abi = syscall(__NR_landlock_create_ruleset, NULL,
                       0, 1 /* LANDLOCK_CREATE_RULESET_VERSION */);
    int net_governed = (gc_sandbox_mask & 2) != 0;
    if (abi < 1 || (net_governed && abi < 4)) {
        fprintf(stderr,
                "R012 sandbox: --sandbox-os needs Linux "
                "Landlock (kernel 5.13+ for fs, 6.7+ for "
                "net ports); refusing to run without OS "
                "confinement\n");
        fflush(stderr);
        exit(1);
    }
    unsigned long long fs_all = gc_LL_FS_ALL;
    if (abi >= 2) fs_all |= 1ULL << 13;
    if (abi >= 3) fs_all |= 1ULL << 14;
    struct gc_ll_ruleset attr;
    attr.handled_access_fs = fs_all;
    attr.handled_access_net = abi >= 4 ? 3ULL : 0;
    int ruleset = (int)syscall(
        __NR_landlock_create_ruleset, &attr,
        abi >= 4 ? sizeof(attr) : sizeof(attr.handled_access_fs),
        0);
    if (ruleset < 0)
        gc_sandbox_die("R012 sandbox: --sandbox-os "
                        "Landlock ruleset failed; refusing "
                        "to run without OS confinement");
    for (int i = 0; i < gc_sandbox_fs_count; i++) {
        if (!gc_sandbox_ll_add_path(ruleset,
                                     gc_sandbox_fs_roots[i],
                                     fs_all)) {
            fprintf(stderr,
                    "R012 sandbox: --sandbox-os fs root "
                    "'%s' does not exist or cannot be "
                    "opened; create it first or grant an "
                    "existing parent with --allow-fs=DIR\n",
                    gc_sandbox_fs_roots[i]);
            fflush(stderr);
            exit(1);
        }
    }
    /* Read-only system exceptions the runtime itself needs:
     * randomness, resolver and timezone data, and (only
     * when net is granted) the CA store and system library
     * directories the dlopened libssl and NSS modules load
     * from. Read+execute only, never write. */
    static const char *const base_read[] = {
        "/dev/null", "/dev/zero", "/dev/urandom",
        "/dev/random", "/etc/localtime", NULL
    };
    static const char *const net_read[] = {
        "/etc/resolv.conf", "/etc/hosts",
        "/etc/nsswitch.conf", "/etc/ssl/certs",
        "/etc/ca-certificates", "/usr/share/ca-certificates",
        "/usr/lib", "/usr/lib64", "/lib", "/lib64",
        "/etc/ld.so.cache", NULL
    };
    unsigned long long read_access = gc_LL_FS_READ;
    if (abi >= 3) read_access |= 1ULL << 14;
    for (int i = 0; base_read[i]; i++) {
        unsigned long long access = read_access;
        if (strcmp(base_read[i], "/dev/null") == 0 ||
            strcmp(base_read[i], "/dev/zero") == 0)
            access |= 1ULL << 1; /* write-file */
        (void)gc_sandbox_ll_add_path(ruleset, base_read[i],
                                      access);
    }
    if (net_governed) {
        for (int i = 0; net_read[i]; i++)
            (void)gc_sandbox_ll_add_path(ruleset, net_read[i],
                                          read_access);
    }
    if (gc_sandbox_mask & 8) {
        /* A granted subprocess must still exec: system
         * binary/library directories are read+execute
         * only, so the child stays confined to the
         * granted roots for everything it writes and to
         * the granted ports for TCP. */
        static const char *const process_read[] = {
            "/bin", "/usr/bin", "/sbin", "/usr/sbin",
            "/lib", "/lib64", "/usr/lib", "/usr/lib64",
            "/etc/ld.so.cache", "/etc/passwd", "/etc/group",
            NULL
        };
        for (int i = 0; process_read[i]; i++)
            (void)gc_sandbox_ll_add_path(ruleset,
                                          process_read[i],
                                          read_access);
    }
    for (int i = 0; i < gc_sandbox_net_count; i++) {
        long long port = gc_sandbox_net_ports[i];
        if (port < 0) {
            fprintf(stderr,
                    "R012 sandbox: --sandbox-os cannot "
                    "confine --allow-net=%s:* (Landlock "
                    "has no wildcard port); grant "
                    "specific ports\n",
                    gc_sandbox_net_hosts[i]);
            fflush(stderr);
            exit(1);
        }
        const char *host = gc_sandbox_net_hosts[i];
        unsigned long long access = 2ULL; /* connect */
        if (strcmp(host, "*") == 0 ||
            strcmp(host, "localhost") == 0 ||
            strcmp(host, "127.0.0.1") == 0 ||
            strcmp(host, "::1") == 0 ||
            strcmp(host, "0.0.0.0") == 0 ||
            strcmp(host, "::") == 0)
            access |= 1ULL; /* bind */
        struct gc_ll_net rule;
        rule.allowed_access = access;
        rule.port = (unsigned long long)port;
        if (syscall(__NR_landlock_add_rule, ruleset, 2,
                    &rule, 0) != 0)
            gc_sandbox_die("R012 sandbox: --sandbox-os "
                            "Landlock net rule failed; "
                            "refusing to run without OS "
                            "confinement");
    }
    if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 ||
        syscall(__NR_landlock_restrict_self, ruleset, 0) != 0)
        gc_sandbox_die("R012 sandbox: --sandbox-os "
                        "Landlock restrict failed; refusing "
                        "to run without OS confinement");
    close(ruleset);
}
#else
static void gc_sandbox_apply_os(void) {
    gc_sandbox_die("R012 sandbox: --sandbox-os needs "
                    "Linux Landlock (kernel 5.13+ for fs, "
                    "6.7+ for net ports); refusing to run "
                    "without OS confinement");
}
#endif

void gc_sandbox_init(void) {
    if (gc_sandbox_ready) return;
    gc_sandbox_ready = 1;
#ifdef GW_COMPILER_ENTRY
    unsetenv("GW_SANDBOX_ALLOW");
    return;
#endif
    const char *spec = getenv("GW_SANDBOX_ALLOW");
    const char *fs_spec = getenv("GW_SANDBOX_FS");
    const char *net_spec = getenv("GW_SANDBOX_NET");
    const char *os_spec = getenv("GW_SANDBOX_OS");
    if (!spec) {
        if (fs_spec || net_spec || os_spec)
            gc_sandbox_die(
                "R012 sandbox: GW_SANDBOX_FS/NET/OS set "
                "without GW_SANDBOX_ALLOW; refusing to "
                "guess a grant");
        return;
    }
    gc_sandbox_mask = 0;
    if (*spec) {
        const char *at = spec;
        for (;;) {
            const char *comma = strchr(at, ',');
            size_t len = comma ? (size_t)(comma - at)
                               : strlen(at);
            int bit = 0;
            if (len == 2 && strncmp(at, "fs", 2) == 0) bit = 1;
            else if (len == 3 && strncmp(at, "net", 3) == 0)
                bit = 2;
            else if (len == 3 && strncmp(at, "env", 3) == 0)
                bit = 4;
            else if (len == 7 && strncmp(at, "process", 7) == 0)
                bit = 8;
            if (!bit || (gc_sandbox_mask & bit)) {
                fprintf(stderr,
                        "R012 sandbox: invalid "
                        "GW_SANDBOX_ALLOW '%s'; use a comma "
                        "list of fs,net,env,process\n",
                        spec);
                fflush(stderr);
                exit(1);
            }
            gc_sandbox_mask |= bit;
            if (!comma) break;
            at = comma + 1;
        }
    }
    if (fs_spec) {
        if (!(gc_sandbox_mask & 1))
            gc_sandbox_die(
                "R012 sandbox: GW_SANDBOX_FS set without "
                "the fs capability; refusing to guess a "
                "grant");
        int count = 0;
        char **roots = gc_sandbox_split_list(
            "GW_SANDBOX_FS", fs_spec,
            "use --allow-fs=DIR (repeatable)", &count);
        gc_sandbox_fs_roots = (char **)malloc(
            sizeof(char *) * (size_t)count);
        if (!gc_sandbox_fs_roots)
            gc_sandbox_die("R004 out of memory");
        for (int i = 0; i < count; i++) {
            char *canon = gc_sandbox_canonical(roots[i]);
            if (!canon)
                gc_sandbox_invalid_list(
                    "GW_SANDBOX_FS", fs_spec,
                    "use --allow-fs=DIR (repeatable)");
            gc_sandbox_fs_roots[gc_sandbox_fs_count++] =
                canon;
            free(roots[i]);
        }
        free(roots);
    }
    if (net_spec) {
        if (!(gc_sandbox_mask & 2))
            gc_sandbox_die(
                "R012 sandbox: GW_SANDBOX_NET set without "
                "the net capability; refusing to guess a "
                "grant");
        int count = 0;
        char **entries = gc_sandbox_split_list(
            "GW_SANDBOX_NET", net_spec,
            "use --allow-net=HOST:PORT (repeatable)", &count);
        for (int i = 0; i < count; i++) {
            gc_sandbox_parse_net_entry(entries[i], net_spec);
            free(entries[i]);
        }
        free(entries);
    }
    if (os_spec) {
        if (strcmp(os_spec, "1") != 0)
            gc_sandbox_die(
                "R012 sandbox: invalid GW_SANDBOX_OS; "
                "use --sandbox-os");
        if (((gc_sandbox_mask & 1) && !fs_spec) ||
            ((gc_sandbox_mask & 2) && !net_spec))
            gc_sandbox_die(
                "R012 sandbox: --sandbox-os with "
                "unrestricted fs/net; use "
                "--allow-fs=DIR/--allow-net=HOST:PORT");
        gc_sandbox_os = 1;
        gc_sandbox_apply_os();
    }
}

static void gc_sandbox_require(int bit,
                                       const char *name) {
    gc_sandbox_init();
    if (gc_sandbox_mask >= 0 &&
        !(gc_sandbox_mask & bit)) {
        fprintf(stderr,
                "R012 sandbox: %s capability not allowed; "
                "grant it with gw run --allow=%s\n",
                name, name);
        fflush(stderr);
        exit(1);
    }
}
void gc_sandbox_require_fs(void) {
    gc_sandbox_require(1, "fs");
}
void gc_sandbox_require_net(void) {
    gc_sandbox_require(2, "net");
}
void gc_sandbox_require_env(void) {
    gc_sandbox_require(4, "env");
}
void gc_sandbox_require_process(void) {
    gc_sandbox_require(8, "process");
}

/* fs with a path: the capability, then the allowlist when
 * one was granted. A NULL path means the caller already
 * knows the path is unusable (embedded NUL) and will fail
 * the operation itself; only the capability is checked. */
void gc_sandbox_require_fs_path(const char *path) {
    gc_sandbox_require(1, "fs");
    if (!path || !*path || gc_sandbox_fs_count == 0) return;
    char *canon = gc_sandbox_canonical(path);
    int ok = 0;
    if (canon) {
        for (int i = 0; i < gc_sandbox_fs_count; i++) {
            if (gc_sandbox_within(gc_sandbox_fs_roots[i],
                                   canon)) {
                ok = 1;
                break;
            }
        }
    }
    free(canon);
    if (!ok) {
        fprintf(stderr,
                "R012 sandbox: fs path '%s' not allowed; "
                "grant its directory with gw run "
                "--allow-fs=DIR\n",
                path);
        fflush(stderr);
        exit(1);
    }
}

/* make_dir creates intermediate directories too, so every
 * prefix it would create must itself be inside a root
 * (creating the granted root itself is allowed; creating
 * its parent is not). */
void gc_sandbox_require_fs_mkdir(const char *path) {
    gc_sandbox_require_fs_path(path);
    if (!path || !*path || gc_sandbox_fs_count == 0) return;
    char *canon = gc_sandbox_canonical(path);
    if (!canon) return; /* require_fs_path already refused */
    char *prefix = gc_sandbox_dup_range(canon, strlen(canon));
    free(canon);
    for (;;) {
        gw_plat_file_info info;
        if (gw_plat_file_stat(prefix, &info) == 0) break;
        int ok = 0;
        for (int i = 0; i < gc_sandbox_fs_count; i++) {
            if (gc_sandbox_within(gc_sandbox_fs_roots[i],
                                   prefix)) {
                ok = 1;
                break;
            }
        }
        if (!ok) {
            fprintf(stderr,
                    "R012 sandbox: fs path '%s' not "
                    "allowed; grant its directory with "
                    "gw run --allow-fs=DIR\n",
                    path);
            fflush(stderr);
            exit(1);
        }
        char *slash = strrchr(prefix, '/');
        if (!slash || slash == prefix) break;
        *slash = 0;
    }
    free(prefix);
}

static int gc_sandbox_host_matches(
    const char *pattern, const char *host) {
    if (strcmp(pattern, "*") == 0) return 1;
    if (strncmp(pattern, "*.", 2) == 0) {
        size_t plen = strlen(pattern + 1); /* ".suffix" */
        size_t hlen = strlen(host);
        return hlen > plen &&
               strcmp(host + hlen - plen, pattern + 1) == 0;
    }
    return strcmp(pattern, host) == 0;
}

static char *gc_sandbox_normalize_host(
    const char *host) {
    if (!host) return NULL;
    size_t len = strlen(host);
    if (len >= 2 && host[0] == '[' && host[len - 1] == ']') {
        host++;
        len -= 2;
    }
    if (len == 0 || len > 253) return NULL;
    char *out = gc_sandbox_dup_range(host, len);
    for (size_t i = 0; out[i]; i++) {
        unsigned char c = (unsigned char)out[i];
        if (c >= 'A' && c <= 'Z')
            out[i] = (char)(c - 'A' + 'a');
        else if (c < 0x21 || c == 0x7f || c == '@' ||
                 c == '/' || c == '\\') {
            free(out);
            return NULL;
        }
    }
    size_t olen = strlen(out);
    if (olen > 1 && out[olen - 1] == '.') out[olen - 1] = 0;
    return out;
}

/* net with an endpoint, checked before any DNS lookup or
 * connect, so a denied host is never resolved. The match
 * is on the name the program asked for: a granted name
 * that resolves to an internal address (DNS rebinding)
 * is a residual of name-based grants; grant IP literals
 * where that matters, and --sandbox-os still confines
 * the TCP port at kernel level. */
void gc_sandbox_require_net_endpoint(
    const char *host, long long port) {
    gc_sandbox_require(2, "net");
    if (!host || gc_sandbox_net_count == 0) return;
    char *norm = gc_sandbox_normalize_host(host);
    int ok = 0;
    if (norm) {
        for (int i = 0; i < gc_sandbox_net_count; i++) {
            if ((gc_sandbox_net_ports[i] < 0 ||
                 gc_sandbox_net_ports[i] == port) &&
                gc_sandbox_host_matches(
                    gc_sandbox_net_hosts[i], norm)) {
                ok = 1;
                break;
            }
        }
    }
    free(norm);
    if (!ok) {
        fprintf(stderr,
                "R012 sandbox: net endpoint '%s:%lld' not "
                "allowed; grant it with gw run "
                "--allow-net=%s:%lld\n",
                host, port, host, port);
        fflush(stderr);
        exit(1);
    }
}

/* Listening binds every interface, so only entries that
 * name a local/wildcard host count, and an ephemeral
 * port (0) needs a wildcard-port entry because the OS
 * picks the actual port. */
void gc_sandbox_require_net_listen(long long port) {
    gc_sandbox_require(2, "net");
    if (gc_sandbox_net_count == 0) return;
    int ok = 0;
    for (int i = 0; i < gc_sandbox_net_count; i++) {
        const char *host = gc_sandbox_net_hosts[i];
        if (strcmp(host, "*") != 0 &&
            strcmp(host, "localhost") != 0 &&
            strcmp(host, "127.0.0.1") != 0 &&
            strcmp(host, "::1") != 0 &&
            strcmp(host, "0.0.0.0") != 0 &&
            strcmp(host, "::") != 0)
            continue;
        if (port == 0
                ? gc_sandbox_net_ports[i] < 0
                : (gc_sandbox_net_ports[i] < 0 ||
                   gc_sandbox_net_ports[i] == port)) {
            ok = 1;
            break;
        }
    }
    if (!ok) {
        if (port == 0)
            fprintf(stderr,
                    "R012 sandbox: net listen port 0 "
                    "(ephemeral) not allowed; grant it "
                    "with gw run --allow-net=localhost:*\n");
        else
            fprintf(stderr,
                    "R012 sandbox: net listen port %lld "
                    "not allowed; grant it with gw run "
                    "--allow-net=localhost:%lld\n",
                    port, port);
        fflush(stderr);
        exit(1);
    }
}

/* Socket fds are plain integers in the language, so a
 * sandboxed program could otherwise guess an inherited
 * or neighbouring fd and send/recv/close on it. Every fd
 * a tcp operation creates is registered; operations on
 * an unregistered fd are refused while sandboxed.
 * Closing an unregistered fd is a silent no-op instead
 * (cleanup paths close -1 and stale handles), which is
 * fail-closed without breaking those paths. */
long long gc_sandbox_register_fd(long long fd) {
    gc_sandbox_init();
    if (gc_sandbox_mask < 0 || fd < 0) return fd;
    gw_plat_mutex_lock(&gc_sandbox_fd_mutex);
    int found = 0;
    for (int i = 0; i < gc_sandbox_fd_count; i++)
        if (gc_sandbox_fds[i] == (int)fd) found = 1;
    if (!found) {
        if (gc_sandbox_fd_count == gc_sandbox_fd_cap) {
            gc_sandbox_fd_cap =
                gc_sandbox_fd_cap ? gc_sandbox_fd_cap * 2
                                   : 32;
            gc_sandbox_fds = (int *)realloc(
                gc_sandbox_fds,
                sizeof(int) * (size_t)gc_sandbox_fd_cap);
            if (!gc_sandbox_fds)
                gc_sandbox_die("R004 out of memory");
        }
        gc_sandbox_fds[gc_sandbox_fd_count++] = (int)fd;
    }
    gw_plat_mutex_unlock(&gc_sandbox_fd_mutex);
    return fd;
}

static int gc_sandbox_fd_registered(long long fd);
int gc_sandbox_fd_is_registered(long long fd) {
    gc_sandbox_init();
    if (gc_sandbox_mask < 0) return 1;
    return gc_sandbox_fd_registered(fd);
}

static int gc_sandbox_fd_registered(long long fd) {
    int found = 0;
    gw_plat_mutex_lock(&gc_sandbox_fd_mutex);
    for (int i = 0; i < gc_sandbox_fd_count; i++)
        if (gc_sandbox_fds[i] == (int)fd) found = 1;
    gw_plat_mutex_unlock(&gc_sandbox_fd_mutex);
    return found;
}

void gc_sandbox_require_net_fd(long long fd) {
    gc_sandbox_require(2, "net");
    if (gc_sandbox_mask < 0) return;
    if (fd < 0 || fd > 2147483647LL ||
        !gc_sandbox_fd_registered(fd)) {
        fprintf(stderr,
                "R012 sandbox: net fd %lld was not "
                "created by an allowed tcp operation in "
                "this program\n",
                fd);
        fflush(stderr);
        exit(1);
    }
}

int gc_sandbox_close_fd(long long fd) {
    gc_sandbox_init();
    if (fd < 0 || fd > 2147483647LL) return 0;
    if (gc_sandbox_mask < 0) return 1;
    gw_plat_mutex_lock(&gc_sandbox_fd_mutex);
    int found = 0;
    for (int i = 0; i < gc_sandbox_fd_count; i++) {
        if (gc_sandbox_fds[i] == (int)fd) {
            gc_sandbox_fds[i] =
                gc_sandbox_fds[--gc_sandbox_fd_count];
            found = 1;
            break;
        }
    }
    gw_plat_mutex_unlock(&gc_sandbox_fd_mutex);
    return found;
}

/* env_set must not become a loader or grant escape: while
 * sandboxed without process, the sandbox markers and the
 * library-loader variables the runtime and libc honour
 * cannot be set (env_set reports false). With process
 * granted the program is fully trusted anyway. */
int gc_sandbox_env_set_allowed(const char *name) {
    gc_sandbox_init();
    if (gc_sandbox_mask < 0 || (gc_sandbox_mask & 8))
        return 1;
    static const char *const blocked[] = {
        "GW_SANDBOX_ALLOW", "GW_SANDBOX_FS",
        "GW_SANDBOX_NET", "GW_SANDBOX_OS", "GW_LIBSSL",
        "GW_LIBSQLITE3", "LD_PRELOAD", "LD_LIBRARY_PATH",
        "LD_AUDIT", "DYLD_INSERT_LIBRARIES",
        "DYLD_LIBRARY_PATH", "OPENSSL_CONF",
        "OPENSSL_MODULES", "OPENSSL_ENGINES",
        "SSL_CERT_FILE", "SSL_CERT_DIR", NULL
    };
    for (int i = 0; blocked[i]; i++)
        if (strcmp(name, blocked[i]) == 0) return 0;
    return 1;
}

/* The https loader dlopens a library: an inherited
 * GW_LIBSSL / OPENSSL_CONF / SSL_CERT_* must not turn a
 * net-only grant into native code or a weakened trust
 * store. Scrubbed before the first load while sandboxed
 * without process; the system sonames and default verify
 * paths still apply. */
const char *gc_sandbox_lib_env(const char *name) {
    gc_sandbox_init();
    if (gc_sandbox_mask >= 0 && !(gc_sandbox_mask & 8))
        return NULL;
    return getenv(name);
}
void gc_sandbox_https_env_scrub(void) {
    gc_sandbox_init();
    if (gc_sandbox_mask < 0 || (gc_sandbox_mask & 8))
        return;
    gw_plat_env_unset("GW_LIBSSL");
    gw_plat_env_unset("OPENSSL_CONF");
    gw_plat_env_unset("OPENSSL_MODULES");
    gw_plat_env_unset("OPENSSL_ENGINES");
    gw_plat_env_unset("SSL_CERT_FILE");
    gw_plat_env_unset("SSL_CERT_DIR");
}

/* Immutable values can outlive the function that created them, and the
 * language has no tracing GC (no root maps or write barriers), so values
 * live in an arena: bump-allocated blocks freed together at exit, or
 * earlier at an explicit arena_reset(mark) when the program proves
 * nothing allocated after the mark is still reachable. Internal
 * scratch that never escapes uses malloc/free instead (scratch_alloc),
 * so per-message temporaries in a long-lived client do not grow the
 * arena: paths, hash padding, poll arrays, receive buffers (copied to
 * the arena at their exact received size), and map internals. */
typedef struct Block {
    struct Block *prev;
    size_t left;
    size_t capacity;
    int live; /* collector: a marked object lives in this block */
    int pad;
    unsigned char bytes[];
} Block;
static Block *pool;    /* every block, most recent first */
static Block *current; /* small-allocation bump block, if any */
/* Dead large blocks kept for reuse (bounded): the payload musl
 * malloc mmaps every large block and munmaps on free, so a loop
 * building large results (regex rows, append buffers) refaults
 * the same pages every iteration. Reusing the block keeps its
 * pages resident; the cap bounds retained RSS. */
static Block *gc_large_cache;
static size_t gc_large_cache_bytes;
#define GC_LARGE_CACHE_MAX (16u * 1024u * 1024u)
static void gc_block_release(Block *block) {
    if (block->capacity > 8192 &&
        gc_large_cache_bytes + block->capacity <= GC_LARGE_CACHE_MAX) {
        block->prev = gc_large_cache;
        block->left = 0;
        block->live = 0;
        gc_large_cache = block;
        gc_large_cache_bytes += block->capacity;
    } else free(block);
}
static unsigned char arena_dummy[8];

#include <stdatomic.h>
static gw_plat_mutex gc_arena_mutex = GW_PLAT_MUTEX_INIT;
typedef gc_arena_obj GcObject;
gc_arena_obj *gc_objects;
unsigned long gc_objects_len, gc_objects_cap;
gc_int gc_bytes_since_collect;
gc_int gc_threshold = 1 * 1024 * 1024;
/* Auto pacing: after a collection the next one waits until the
 * program allocates as much again as the live heap holds (floor
 * 1 MiB), so a growing live set is not rescanned every MiB.
 * The floor was 32 MiB, then 4 MiB, which let short-lived large
 * results (regex find_all rows, append growth buffers) pile up
 * dead arena before the first collection and refault fresh
 * pages instead of reusing the cached dead blocks; 1 MiB
 * collects those while they are still small (regex find_all
 * loop: minor faults 1642 -> 1115, peak RSS 7.4 -> 5.1 MiB,
 * append/concat/map fault counts unchanged). Collection cost is
 * O(objects), though, so allocate() defers a byte-triggered
 * collection while the registry is huge (see there) instead of
 * rescanning 100k+ live small objects for a few MiB of garbage.
 * gc_set_threshold() pins a fixed threshold and turns pacing off. */
static int gc_threshold_explicit;
static _Atomic int gc_workers_active;
/* A foreign FFI thread (entered through a callback, or calling
 * the runtime directly) is not a counted worker and its stack is
 * never scanned, so once one is noted collection stays disabled
 * and allocation stays on the locked path for good. Allocation
 * also switches to locked-only at the first extern call
 * (gc_note_extern_call): before it, no foreign thread can exist
 * and the lock-free inline bump is safe; after it, a thread the
 * extern spawned may allocate through a callback at any time,
 * and the inline bump cannot be made safe against that after
 * the fact. The switch is race-free because it can only happen
 * while no worker or foreign thread is running (either would
 * already hold allocation on the locked path). Collection
 * itself still runs in an extern program until a foreign thread
 * actually enters; callback closures that escaped to foreign
 * code are roots until then (gc_cb_pool below). */
static _Atomic int gc_foreign_active;
static _Atomic int gc_locked_alloc_only;
int gc_workers_active_flag;
static int gc_is_main(void);
static int gc_thread_is_worker(void);
static int gc_thread_foreign_noted(void);
static void gc_thread_mark_foreign(void);
static void gc_workers_publish(void);
char *gc_arena_top;
char *gc_arena_limit;
static void gc_arena_sync(void) {
    if (current) {
        current->left = (size_t)(gc_arena_top - gc_arena_limit);
    }
}
static void gc_arena_publish(void) {
    if (current) {
        gc_arena_limit = (char *)current->bytes;
        gc_arena_top = gc_arena_limit + current->left;
    } else {
        gc_arena_top = gc_arena_limit = NULL;
    }
}
static uintptr_t gc_stack_base;
static uintptr_t gc_stack_fallback;
static gc_int gc_collect_locked(void);
/* Registry meta packing (see gw.h): size in 24 bits, so an object
 * larger than that registers as consecutive chunks; every chunk
 * records its offset inside the block, which is how the collector
 * finds the block header again. */
static void gc_register_object(void *ptr, size_t size, Block *block) {
    gc_bytes_since_collect += (gc_int)size;
    while (size) {
        size_t chunk = size > 0xffffff ? 0xffffff : size;
        if (gc_objects_len == gc_objects_cap) {
            gc_objects_cap = gc_objects_cap ? gc_objects_cap * 2 : 1024;
            gc_objects = realloc(gc_objects,
                                 gc_objects_cap * sizeof(GcObject));
            if (!gc_objects) fail(0, "R004 out of memory");
        }
        unsigned long long offset =
            (unsigned long long)((char *)ptr - (char *)block->bytes);
        gc_objects[gc_objects_len++] = (GcObject){
            ptr, (unsigned long long)chunk | (offset << 25)};
        ptr = (char *)ptr + chunk;
        size -= chunk;
    }
}
static size_t gc_object_size(const GcObject *object) {
    return (size_t)(object->meta & 0xffffff);
}
static Block *gc_object_block(const GcObject *object) {
    size_t offset = (size_t)(object->meta >> 25);
    return (Block *)((char *)object->ptr - offset -
                     offsetof(Block, bytes));
}
/* Registry order is allocation order, so consecutive objects usually
 * share a block; containment in the last block avoids recomputing
 * the header from the packed offset. Blocks never overlap. */
static Block *gc_object_block_cached(const GcObject *object, Block **last) {
    uintptr_t ptr = (uintptr_t)object->ptr;
    Block *block = *last;
    if (block && ptr >= (uintptr_t)block->bytes &&
        ptr < (uintptr_t)block->bytes + block->capacity)
        return block;
    block = gc_object_block(object);
    *last = block;
    return block;
}
static void *allocate_locked(size_t bytes) {
    if (!bytes) return arena_dummy;
    if (bytes > SIZE_MAX - sizeof(Block) - 7) fail(0, "R004 allocation too large");
    size_t size = (bytes + 7) & ~(size_t)7;
    if (size > 8192) {
        /* Dedicated exact-size block: a large value must not strand the
         * remaining space of the small bump block, nor vice versa.
         * Reuse a cached dead block when one fits without much waste. */
        Block **link = &gc_large_cache, **best = NULL;
        for (; *link; link = &(*link)->prev)
            if ((*link)->capacity >= size &&
                (!best || (*link)->capacity < (*best)->capacity))
                best = link;
        if (best && (*best)->capacity <= size + size / 2 + 65536) {
            Block *block = *best;
            *best = block->prev;
            gc_large_cache_bytes -= block->capacity;
            block->prev = pool;
            block->left = 0;
            block->live = 0;
            pool = block;
            gc_register_object(block->bytes, size, block);
            return block->bytes;
        }
        Block *block = malloc(sizeof(Block) + size);
        if (!block) fail(0, "R004 out of memory");
#if defined(__linux__) && defined(MADV_HUGEPAGE)
        /* A multi-MiB growable buffer is written end to end:
         * transparent huge pages cut its page faults (and TLB
         * pressure on the sum/scan that follows) by up to 512x.
         * Advisory only; a kernel without THP ignores it. */
        if (size >= 1024 * 1024) {
            /* madvise needs a page-aligned address; the malloc
             * chunk header leaves the returned pointer offset
             * into its first page. */
            uintptr_t start = (uintptr_t)block & ~(uintptr_t)4095;
            (void)madvise((void *)start,
                          sizeof(Block) + size + 4096,
                          MADV_HUGEPAGE);
        }
#endif
        block->prev = pool;
        block->left = 0;
        block->capacity = size;
        block->live = 0;
        pool = block;
        gc_register_object(block->bytes, size, block);
        return block->bytes;
    }
    if (!current || (size_t)(gc_arena_top - gc_arena_limit) < size) {
        size_t capacity = current ? current->capacity * 2 : 16384;
        if (capacity < 16384) capacity = 16384;
        if (capacity > 262144) capacity = 262144;
        Block *block = malloc(sizeof(Block) + capacity);
        if (!block) fail(0, "R004 out of memory");
        block->prev = pool;
        block->left = capacity;
        block->capacity = capacity;
        block->live = 0;
        pool = block;
        gc_arena_sync(); /* freeze old block left before switching */
        current = block;
        gc_arena_publish();
    }
    gc_arena_top -= size;
    void *ptr = gc_arena_top;
    gc_register_object(ptr, size, current);
    return ptr;
}
/* Caller holds gc_arena_mutex. Note a thread that is neither
 * main nor a counted worker as foreign: collection and the
 * lock-free allocation paths stay off from then on. */
static void gc_note_foreign_locked(void) {
    if (gc_foreign_active) return;
    if (!gc_is_main() && !gc_thread_is_worker()) {
        gc_foreign_active = 1;
        gc_workers_publish();
    }
}
void gc_note_foreign_thread(void) {
    if (gc_is_main() || gc_thread_is_worker()) return;
    /* A foreign thread enters through a trampoline on every
     * callback (a comparator on a library thread, say), so
     * after the first note this thread skips the arena mutex:
     * the per-thread flag is the proof it was already noted. */
    if (gc_thread_foreign_noted()) return;
    gw_plat_mutex_lock(&gc_arena_mutex);
    gc_note_foreign_locked();
    gw_plat_mutex_unlock(&gc_arena_mutex);
    gc_thread_mark_foreign();
}
void gc_note_extern_call(void) {
    if (atomic_load_explicit(&gc_locked_alloc_only,
                             memory_order_acquire))
        return;
    gw_plat_mutex_lock(&gc_arena_mutex);
    gc_note_foreign_locked();
    gc_locked_alloc_only = 1;
    gc_workers_publish();
    gw_plat_mutex_unlock(&gc_arena_mutex);
}

/* Callback closure pools (see gw.h). The registry of pools is
 * a GC root set: a claimed or pinned closure may be reachable
 * only from foreign code (a registered atexit handler, a
 * thread start routine that has not run), so collection scans
 * every pool slot. Claim and release take the arena mutex,
 * which is also what publishes the closure pointer to the
 * collector and to a foreign thread entering later; enter and
 * leave only touch the atomic counters, so a comparator called
 * in a tight loop pays no lock. */
typedef struct CbPoolNode {
    gc_cb_pool *pool;
    struct CbPoolNode *next;
} CbPoolNode;
static CbPoolNode *gc_cb_pools;
int gc_cb_claim(gc_cb_pool *pool, gc_rec closure) {
    gc_note_extern_call();
    gw_plat_mutex_lock(&gc_arena_mutex);
    if (!pool->registered) {
        CbPoolNode *node = malloc(sizeof(CbPoolNode));
        if (!node) fail(0, "R004 out of memory");
        node->pool = pool;
        node->next = gc_cb_pools;
        gc_cb_pools = node;
        pool->registered = 1;
    }
    int slot = -1;
    for (int pass = 0; pass < 2 && slot < 0; pass++) {
        for (int i = 0; i < GW_CB_SLOTS; i++) {
            int at = (pool->next + i) % GW_CB_SLOTS;
            int state = __atomic_load_n(&pool->state[at],
                                        __ATOMIC_ACQUIRE);
            int in_flight = __atomic_load_n(
                &pool->in_flight[at], __ATOMIC_ACQUIRE);
            if ((pass == 0 && state == 0) ||
                (pass == 1 && state == 2 && in_flight == 0)) {
                slot = at;
                break;
            }
        }
    }
    if (slot < 0) {
        gw_plat_mutex_unlock(&gc_arena_mutex);
        fail(0, "R007 too many concurrent FFI callbacks");
    }
    pool->closures[slot] = closure;
    __atomic_store_n(&pool->entered[slot], 0, __ATOMIC_RELEASE);
    __atomic_store_n(&pool->in_flight[slot], 0, __ATOMIC_RELEASE);
    __atomic_store_n(&pool->state[slot], 1, __ATOMIC_RELEASE);
    pool->next = (slot + 1) % GW_CB_SLOTS;
    gw_plat_mutex_unlock(&gc_arena_mutex);
    return slot;
}
void gc_cb_release(gc_cb_pool *pool, int slot) {
    gw_plat_mutex_lock(&gc_arena_mutex);
    int entered = __atomic_load_n(&pool->entered[slot],
                                  __ATOMIC_ACQUIRE);
    int in_flight = __atomic_load_n(&pool->in_flight[slot],
                                    __ATOMIC_ACQUIRE);
    if (entered && in_flight == 0) {
        pool->closures[slot] = NULL;
        __atomic_store_n(&pool->state[slot], 0, __ATOMIC_RELEASE);
    } else {
        __atomic_store_n(&pool->state[slot], 2, __ATOMIC_RELEASE);
    }
    gw_plat_mutex_unlock(&gc_arena_mutex);
}
gc_rec gc_cb_enter(gc_cb_pool *pool, int slot) {
    gc_note_foreign_thread();
    /* in_flight first, then entered: gc_cb_release frees only
     * on entered && in_flight == 0, so an entry in progress
     * must already count as in flight before it can look
     * entered, or release could free the closure mid-entry. */
    __atomic_fetch_add(&pool->in_flight[slot], 1,
                       __ATOMIC_ACQ_REL);
    __atomic_store_n(&pool->entered[slot], 1, __ATOMIC_RELEASE);
    gc_rec closure = pool->closures[slot];
    if (!closure) fail(0, "R007 stale FFI callback");
    return closure;
}
void gc_cb_leave(gc_cb_pool *pool, int slot) {
    __atomic_fetch_sub(&pool->in_flight[slot], 1,
                       __ATOMIC_ACQ_REL);
}
/* Bounded ring of pinned str copies (see gw.h). */
#define GW_CSTR_PINS 64
static char *gc_cstr_pins[GW_CSTR_PINS];
static int gc_cstr_pin_next;
void gc_cstr_pin(char *copy) {
    if (!copy) return;
    gw_plat_mutex_lock(&gc_arena_mutex);
    free(gc_cstr_pins[gc_cstr_pin_next]);
    gc_cstr_pins[gc_cstr_pin_next] = copy;
    gc_cstr_pin_next = (gc_cstr_pin_next + 1) % GW_CSTR_PINS;
    gw_plat_mutex_unlock(&gc_arena_mutex);
}
static void *allocate(size_t bytes) {
    /* No worker or foreign threads and no externs: this is the
     * only thread that can allocate (workers are counted before
     * pthread_create and uncounted when their thunk finishes; a
     * finished future's result stays rooted in the future
     * registry below), so skip the mutex. The collect threshold
     * still takes the locked path below. */
    if (atomic_load_explicit(&gc_workers_active, memory_order_acquire) == 0 &&
        !atomic_load_explicit(&gc_foreign_active, memory_order_acquire) &&
        !atomic_load_explicit(&gc_locked_alloc_only, memory_order_acquire) &&
        !(gc_threshold > 0 && gc_bytes_since_collect > gc_threshold))
        return allocate_locked(bytes);
    gw_plat_mutex_lock(&gc_arena_mutex);
    gc_note_foreign_locked();
    if (gc_threshold > 0 && gc_bytes_since_collect > gc_threshold &&
        gc_workers_active == 0 && !gc_foreign_active) {
        /* Defer when the registry is huge and the garbage is
         * still modest: grouping/marking 100k+ objects (and the
         * grouped scratch it faults in) costs more time and RSS
         * than the few MiB it would reclaim. Raising the
         * threshold keeps the inline fast path hot instead of
         * taking this locked path on every allocation; once
         * 32 MiB of garbage has piled up, collection runs
         * regardless. An explicit gc_set_threshold() is honored
         * exactly, with no deferral. */
        if (gc_threshold_explicit || gc_objects_len < 65536 ||
            gc_bytes_since_collect > 32 * 1024 * 1024)
            gc_collect_locked();
        else
            gc_threshold = gc_bytes_since_collect + 16 * 1024 * 1024;
    }
    void *ptr = allocate_locked(bytes);
    gw_plat_mutex_unlock(&gc_arena_mutex);
    return ptr;
}

void *gc_alloc_slow(unsigned long bytes) {
    return allocate((size_t)bytes);
}

/* Scratch memory that never escapes to the program. OOM here is the
 * same fatal R004 as arena OOM; recoverable builtins (zlib/gzip,
 * decrypt_try) use their own checked malloc paths instead. */
static void *scratch_alloc(size_t bytes) {
    void *ptr = malloc(bytes ? bytes : 1);
    if (!ptr) fail(0, "R004 out of memory");
    return ptr;
}
static void *scratch_realloc(void *ptr, size_t bytes) {
    void *next = realloc(ptr, bytes ? bytes : 1);
    if (!next) fail(0, "R004 out of memory");
    return next;
}
/* count * width with overflow check, for every scratch array. */
static void *scratch_alloc_array(gc_int count, size_t width) {
    if (count < 0 || (size_t)count > SIZE_MAX / width)
        fail(0, "R004 allocation too large");
    return scratch_alloc((size_t)count * width);
}
static void *scratch_realloc_array(void *ptr, gc_int count, size_t width) {
    if (count < 0 || (size_t)count > SIZE_MAX / width)
        fail(0, "R004 allocation too large");
    return scratch_realloc(ptr, (size_t)count * width);
}
/* Saturating deadline: now + timeout_ms without signed overflow. */
static gc_int deadline_from(gc_int timeout_ms);
/* Codepoint count for the cp cache: bytes that are not UTF-8
 * continuation bytes (0x80..0xBF). SWAR: 8 bytes per step. */
static gc_int count_cp(const char *data, gc_int len) {
    const unsigned char *p = (const unsigned char *)data;
    gc_int count = 0;
    gc_int i = 0;
    if (len < 8) {
        /* Padded word: zero bytes are not continuation bytes, so
         * subtract the padding from the SWAR count. */
        unsigned long long w = 0;
        if (len > 0) memcpy(&w, p, (size_t)len);
        unsigned long long x = w & 0xc0c0c0c0c0c0c0c0ULL;
        unsigned long long cont = x ^ 0x8080808080808080ULL;
        unsigned long long zero = (cont - 0x0101010101010101ULL) & ~cont &
                                  0x8080808080808080ULL;
        zero = (zero >> 7) & 0x0101010101010101ULL;
        return 8 - (gc_int)((zero * 0x0101010101010101ULL) >> 56) -
               (8 - len);
    }
    for (; i + 8 <= len; i += 8) {
        unsigned long long w;
        memcpy(&w, p + i, 8);
        /* Mark continuation bytes: (b & 0xc0) == 0x80. */
        unsigned long long x = w & 0xc0c0c0c0c0c0c0c0ULL;
        unsigned long long cont = x ^ 0x8080808080808080ULL;
        /* Zero-byte detection on cont: high bit set where cont byte is 0. */
        unsigned long long zero = (cont - 0x0101010101010101ULL) & ~cont &
                                  0x8080808080808080ULL;
        /* Popcount of the high bits, SWAR (no libcall for TinyCC). */
        zero = (zero >> 7) & 0x0101010101010101ULL;
        count += 8 - (gc_int)((zero * 0x0101010101010101ULL) >> 56);
    }
    for (; i < len; ++i) count += (p[i] & 0xc0) != 0x80;
    return count;
}
static gc_str make_str(const char *data, gc_int len, gc_int cap, gc_int cp) {
    gc_str s;
    s.data = data; s.len = len; s.cap = cap; s.cp = cp;
    return s;
}

/* Copy scratch bytes into the arena at their exact size. */
static gc_str arena_copy(const char *data, gc_int len) {
    char *buf = allocate(len);
    if (len) memcpy(buf, data, len);
    return make_str(buf, len, 0, count_cp(buf, len));
}

/* Maps keep their keys/vals/table in malloc memory (freed on growth,
 * delete, reset, and cleanup) so a long-lived map does not leak arena
 * on every resize. The registry lets reset/cleanup find the internals
 * of maps whose arena struct is being freed. */
typedef struct MapNode {
    struct gc_map *map;
    struct MapNode *next;
} MapNode;
static MapNode *map_nodes;
static void map_free_internals(struct gc_map *map);
static void map_register(struct gc_map *map) {
    gw_plat_mutex_lock(&gc_arena_mutex);
    MapNode *node = scratch_alloc(sizeof(MapNode));
    node->map = map;
    node->next = map_nodes;
    map_nodes = node;
    gw_plat_mutex_unlock(&gc_arena_mutex);
}

/* Futures and channels are GC roots: a queued channel value or a
 * finished-but-unawaited future result may be the only reference to
 * an arena block, so the collector scans both registries. The
 * objects themselves are malloc'd and never freed (like map nodes),
 * so registry entries stay valid for the process lifetime. A future
 * is counted as an active worker only while its task runs or waits
 * (queued, running, or suspended); done is published under its
 * mutex before the count drops, which is what lets collection
 * proceed without waiting for await. Later or concurrent awaits
 * read the cached result/error, so awaiting twice cannot corrupt
 * the worker count. GcTask/GcWaiter are the M:N scheduler's task
 * and wait-registration nodes (see the scheduler section). */
typedef struct GcFuture GcFuture;
typedef struct GcTask {
    GcFuture *future;
    int state; /* 0 runnable, 1 running, 2 waiting, 3 done */
    unsigned long long gen; /* bumped per suspend; stale wakes miss */
    gc_int deadline_ms; /* monotonic timer deadline, 0 = none */
    struct GcTask *next_run;
    struct GcTask *next_timer;
    void *stack; /* mmap base (guard page first), cached on done */
    uintptr_t regs[GW_CTX_REGS]; /* saved context (see GW_CTX_REGS) */
    gc_int depth;
    gc_exc_frame *exc;
    int str_depth;
    int eq_depth;
    gc_int slice_deadline_ms; /* safe-point preemption slice */
    int safepoint_count; /* throttle for the clock check */
} GcTask;
typedef struct GcWaiter {
    GcTask *task;
    unsigned long long gen;
    struct GcWaiter *next;
} GcWaiter;
typedef struct GcFuture {
    gw_plat_thread thread;
    gc_rec closure;
    gc_slot (*thunk)(gc_rec);
    gc_slot result;
    int tag;
    void *aux;
    int failed;
    gc_str error;
    gw_plat_mutex mutex;
    gw_plat_cond ready;
    int done;
    int joining; /* thread-per-future fallback only */
    GcTask *task; /* scheduler task, NULL on the fallback path */
    GcWaiter *waiters; /* suspended awaiters, future mutex held */
    gc_rec rec; /* the Future record handed to the program */
    struct GcFuture *next;
} GcFuture;
typedef struct GcChannel {
    gw_plat_mutex mutex;
    gw_plat_cond ready;
    gc_slot *queue;
    gc_int head, len, cap;
    int closed;
    GcWaiter *waiters; /* suspended receivers, channel mutex held */
    gc_rec rec; /* the Channel record handed to the program */
    struct GcChannel *next;
} GcChannel;
static GcFuture *gc_futures;
static GcChannel *gc_channels;
/* Mirror of "allocation must take the locked path" (a worker is
 * active, a foreign thread has entered, or the program has
 * externs) for the inline allocation fast path in generated
 * code. Written with a release store under the arena mutex and
 * read with an acquire load there, so observing 0 synchronizes
 * with the last worker's arena writes; a plain int read raced
 * with a nested spawn/await updating it from a worker thread. */
static void gc_workers_publish(void) {
    __atomic_store_n(&gc_workers_active_flag,
                     gc_workers_active || gc_foreign_active ||
                         gc_locked_alloc_only,
                     __ATOMIC_RELEASE);
}

/* Arena marks form a stack; ids are never reused, so a spent or
 * invalidated mark is reported (0) instead of freeing twice. */
typedef struct {
    gc_int id;
    Block *pool;
    Block *current;
    size_t left;
} ArenaMark;
static ArenaMark *marks;
static gc_int marks_len, marks_cap, next_mark_id = 1;

gc_int gc_arena_mark(void) {
    gw_plat_mutex_lock(&gc_arena_mutex);
    gc_note_foreign_locked();
    gc_arena_sync();
    if (marks_len == marks_cap) {
        if (marks_cap > LLONG_MAX / 2) fail(0, "R004 allocation too large");
        marks_cap = marks_cap ? marks_cap * 2 : 16;
        marks = scratch_realloc_array(marks, marks_cap, sizeof(ArenaMark));
    }
    gc_int id = next_mark_id++;
    marks[marks_len++] = (ArenaMark){id, pool, current, current ? current->left : 0};
    gw_plat_mutex_unlock(&gc_arena_mutex);
    return id;
}

gc_int gc_arena_used(void) {
    gw_plat_mutex_lock(&gc_arena_mutex);
    gc_note_foreign_locked();
    gc_arena_sync();
    gc_int total = 0;
    for (Block *block = pool; block; block = block->prev) {
        gc_int used = (gc_int)(block->capacity - block->left);
        if (used > LLONG_MAX - total) { total = LLONG_MAX; break; }
        total += used;
    }
    gw_plat_mutex_unlock(&gc_arena_mutex);
    return total;
}

gc_bool gc_arena_reset(gc_int id) {
    gw_plat_mutex_lock(&gc_arena_mutex);
    gc_note_foreign_locked();
    /* Workers allocate from the same arena and may hold the only
     * references to blocks after the mark; freeing under them is a
     * use-after-free, so refuse (like gc_collect) while any run,
     * and for good once a foreign thread has entered. The mark
     * stays valid and can be reset after workers finish. */
    if (gc_workers_active > 0 || gc_foreign_active) {
        gw_plat_mutex_unlock(&gc_arena_mutex);
        return 0;
    }
    /* A claimed or pinned callback closure has escaped to
     * foreign code and may be entered after the reset, before
     * any foreign thread is noted; freeing its arena block
     * would leave the trampoline a dangling closure. */
    for (CbPoolNode *node = gc_cb_pools; node; node = node->next)
        for (int i = 0; i < GW_CB_SLOTS; i++)
            if (__atomic_load_n(&node->pool->state[i],
                                __ATOMIC_ACQUIRE) != 0) {
                gw_plat_mutex_unlock(&gc_arena_mutex);
                return 0;
            }
    gc_arena_sync();
    gc_int at = -1;
    for (gc_int i = marks_len - 1; i >= 0; --i)
        if (marks[i].id == id) { at = i; break; }
    if (at < 0) {
        gw_plat_mutex_unlock(&gc_arena_mutex);
        return 0;
    }
    ArenaMark mark = marks[at];
    /* Collect the address ranges being freed so map internals owned by
     * maps in those ranges can be released before the blocks go. */
    size_t ranges_cap = 16, ranges_len = 0;
    uintptr_t (*ranges)[2] = scratch_alloc(sizeof(uintptr_t[2]) * ranges_cap);
    for (Block *block = pool; block != mark.pool; block = block->prev) {
        if (ranges_len == ranges_cap) {
            if (ranges_cap > SIZE_MAX / 2) fail(0, "R004 allocation too large");
            ranges_cap *= 2;
            ranges = scratch_realloc_array(ranges, (gc_int)ranges_cap, sizeof(uintptr_t[2]));
        }
        ranges[ranges_len][0] = (uintptr_t)block->bytes;
        ranges[ranges_len][1] = (uintptr_t)block->bytes + block->capacity;
        ranges_len++;
    }
    if (mark.current && mark.current->left < mark.left) {
        if (ranges_len == ranges_cap) {
            if (ranges_cap > SIZE_MAX / 2) fail(0, "R004 allocation too large");
            ranges_cap *= 2;
            ranges = scratch_realloc_array(ranges, (gc_int)ranges_cap, sizeof(uintptr_t[2]));
        }
        ranges[ranges_len][0] = (uintptr_t)mark.current->bytes + mark.current->left;
        ranges[ranges_len][1] = (uintptr_t)mark.current->bytes + mark.left;
        ranges_len++;
    }
    MapNode **link = &map_nodes;
    while (*link) {
        uintptr_t addr = (uintptr_t)(*link)->map;
        int freed = 0;
        for (size_t i = 0; i < ranges_len; ++i)
            if (addr >= ranges[i][0] && addr < ranges[i][1]) freed = 1;
        if (freed) {
            MapNode *dead = *link;
            *link = dead->next;
            map_free_internals(dead->map);
            free(dead);
        } else {
            link = &(*link)->next;
        }
    }
    {
        size_t kept = 0;
        for (size_t i = 0; i < gc_objects_len; i++) {
            uintptr_t addr = (uintptr_t)gc_objects[i].ptr;
            int dead = 0;
            for (size_t r = 0; r < ranges_len; r++)
                if (addr >= ranges[r][0] && addr < ranges[r][1]) dead = 1;
            if (!dead) gc_objects[kept++] = gc_objects[i];
        }
        gc_objects_len = kept;
    }
    free(ranges);
    while (pool != mark.pool) {
        Block *prev = pool->prev;
        gc_block_release(pool);
        pool = prev;
    }
    current = mark.current;
    if (current) current->left = mark.left;
    gc_arena_publish();
    marks_len = at; /* this mark and every newer mark are spent */
    gw_plat_mutex_unlock(&gc_arena_mutex);
    return 1;
}


/* ---- hybrid tracing collector over arena blocks ---- */
/* Marking lookup groups registry indices by arena block with a
 * counting sort (linear, sequential): sorting every object address
 * cost more than marking, because the scatter writes and the fresh
 * scratch pages faulted on every collection. Within a bump block,
 * registry order is allocation order and the bump pointer only
 * moves down (arena_reset rewinds above every survivor), so a
 * block segment is already sorted by address, descending; a
 * dedicated large block holds one object registered in ascending
 * chunks. Each segment is verified monotonic and sorted ascending
 * if that ever stops holding. A mark binary-searches the block
 * ranges (few, cache-hot), then the block segment. Scratch buffers
 * are kept between collections, grow-only. */
typedef struct {
    uintptr_t start, end;
    size_t seg, count;
    int ascending;
    int descending;
    uintptr_t last; /* scatter cursor: previous ptr in this segment */
    Block *block;
} GcBlockRange;
typedef struct { uintptr_t ptr; size_t idx; } GcGroupedPair;
static GcGroupedPair *gc_grouped;
static size_t gc_grouped_cap;
static GcBlockRange *gc_ranges;
static size_t gc_ranges_cap, gc_ranges_len;
static uintptr_t gc_obj_min, gc_obj_max;
/* Last mark position: root scans walk allocation order (map keys
 * especially), so the next candidate usually sits at or after the
 * previous one in the same block segment. */
static GcBlockRange *gc_hint_range;
static size_t gc_hint_pos;
static uintptr_t gc_hint_word;
/* Last range that contained a candidate: chain/array scans walk one
 * block for long runs, so this skips the range binary search. Reset
 * every collection (ranges are rebuilt and re-sorted). */
static GcBlockRange *gc_last_range;
/* Direct-mapped candidate cache for one collection: the same word
 * recurs constantly (a shared string data pointer in every record,
 * a record descriptor aux pointer, a stale stack slot), and both
 * hits and misses (descriptor/static pointers inside the heap span
 * but in no block) otherwise repeat both binary searches. idx is
 * SIZE_MAX for a proven miss. The registry does not change while
 * marking, so an entry stays valid until the next collection clears
 * the table. */
#define GC_WORD_CACHE_SIZE 4096
typedef struct { uintptr_t word; size_t idx; } GcWordCache;
static GcWordCache gc_word_cache[GC_WORD_CACHE_SIZE];
static int gc_range_cmp(const void *x, const void *y) {
    uintptr_t a = ((const GcBlockRange *)x)->start;
    uintptr_t b = ((const GcBlockRange *)y)->start;
    return a < b ? -1 : a > b;
}
static int gc_grouped_cmp(const void *x, const void *y) {
    uintptr_t a = ((const GcGroupedPair *)x)->ptr;
    uintptr_t b = ((const GcGroupedPair *)y)->ptr;
    return a < b ? -1 : a > b;
}
static void gc_group_objects(void) {
    size_t n = gc_objects_len;
    if (n > gc_grouped_cap) {
        size_t cap = gc_grouped_cap ? gc_grouped_cap : 1024;
        while (cap < n) cap *= 2;
        gc_grouped = realloc(gc_grouped, cap * sizeof(GcGroupedPair));
        if (!gc_grouped) fail(0, "R004 out of memory");
        gc_grouped_cap = cap;
    }
    size_t blocks = 0;
    for (Block *block = pool; block; block = block->prev) blocks++;
    if (blocks > gc_ranges_cap) {
        size_t cap = gc_ranges_cap ? gc_ranges_cap : 64;
        while (cap < blocks) cap *= 2;
        gc_ranges = realloc(gc_ranges, cap * sizeof(GcBlockRange));
        if (!gc_ranges) fail(0, "R004 out of memory");
        gc_ranges_cap = cap;
    }
    gc_ranges_len = blocks;
    size_t id = 0;
    for (Block *block = pool; block; block = block->prev) {
        block->pad = (int)id;
        block->live = 0;
        gc_ranges[id].start = (uintptr_t)block->bytes;
        gc_ranges[id].end = (uintptr_t)block->bytes + block->capacity;
        gc_ranges[id].seg = 0;
        gc_ranges[id].count = 0;
        gc_ranges[id].ascending = 1;
        gc_ranges[id].descending = 1;
        gc_ranges[id].last = 0;
        gc_ranges[id].block = block;
        id++;
    }
    gc_obj_min = UINTPTR_MAX;
    gc_obj_max = 0;
    Block *last_block = NULL;
    for (size_t i = 0; i < n; i++) {
        gc_objects[i].meta &= ~(1ULL << 24);
        gc_ranges[gc_object_block_cached(&gc_objects[i], &last_block)->pad].count++;
        uintptr_t ptr = (uintptr_t)gc_objects[i].ptr;
        if (ptr < gc_obj_min) gc_obj_min = ptr;
        /* max is the highest object end, so interior pointers
         * into the last object still pass the range check. */
        uintptr_t end = ptr + gc_object_size(&gc_objects[i]);
        if (end > gc_obj_max) gc_obj_max = end;
    }
    size_t at = 0;
    for (size_t b = 0; b < blocks; b++) {
        gc_ranges[b].seg = at;
        at += gc_ranges[b].count;
        gc_ranges[b].count = 0; /* recount as scatter cursor */
    }
    /* Scatter, tracking segment monotonicity on the way (a separate
     * verification pass over every grouped pair cost as much as the
     * scatter itself). */
    last_block = NULL;
    for (size_t i = 0; i < n; i++) {
        GcBlockRange *range =
            &gc_ranges[gc_object_block_cached(&gc_objects[i], &last_block)->pad];
        uintptr_t ptr = (uintptr_t)gc_objects[i].ptr;
        if (range->count) {
            if (ptr < range->last) range->ascending = 0;
            if (ptr > range->last) range->descending = 0;
        }
        range->last = ptr;
        gc_grouped[range->seg + range->count].ptr = ptr;
        gc_grouped[range->seg + range->count].idx = i;
        range->count++;
    }
    for (size_t b = 0; b < blocks; b++) {
        GcBlockRange *range = &gc_ranges[b];
        if (!range->ascending && !range->descending) {
            qsort(gc_grouped + range->seg, range->count,
                  sizeof(GcGroupedPair), gc_grouped_cmp);
            range->ascending = 1;
        }
    }
    qsort(gc_ranges, blocks, sizeof(GcBlockRange), gc_range_cmp);
}
/* Registry index of the object containing word, or SIZE_MAX. */
static size_t gc_find_object(uintptr_t word) {
    GcBlockRange *range = gc_last_range;
    if (!range || word < range->start || word >= range->end) {
        size_t lo = 0, hi = gc_ranges_len;
        while (lo < hi) {
            size_t mid = (lo + hi) / 2;
            if (gc_ranges[mid].start <= word)
                lo = mid + 1;
            else
                hi = mid;
        }
        if (lo == 0) return SIZE_MAX;
        range = &gc_ranges[lo - 1];
        if (word >= range->end) return SIZE_MAX;
        gc_last_range = range;
    }
    if (!range->count) return SIZE_MAX;
    size_t slo = 0, shi = range->count;
    if (range == gc_hint_range &&
        (range->ascending ? word >= gc_hint_word : word <= gc_hint_word))
        slo = gc_hint_pos;
    if (range->ascending) {
        while (slo < shi) {
            size_t mid = (slo + shi) / 2;
            if (gc_grouped[range->seg + mid].ptr <= word)
                slo = mid + 1;
            else
                shi = mid;
        }
        if (slo == 0) return SIZE_MAX;
        slo--;
    } else {
        while (slo < shi) {
            size_t mid = (slo + shi) / 2;
            if (gc_grouped[range->seg + mid].ptr > word)
                slo = mid + 1;
            else
                shi = mid;
        }
        if (slo >= range->count) return SIZE_MAX;
    }
    gc_hint_range = range;
    gc_hint_pos = slo;
    gc_hint_word = word;
    size_t found = gc_grouped[range->seg + slo].idx;
    GcObject *object = &gc_objects[found];
    if (word >= (uintptr_t)object->ptr + gc_object_size(object))
        return SIZE_MAX;
    return found;
}
static inline void gc_mark_word(uintptr_t word, size_t **work, size_t *work_len,
                                size_t *work_cap) {
    if ((word & 7) || word < gc_obj_min || word > gc_obj_max) return;
    GcWordCache *slot = &gc_word_cache[
        (size_t)(((word >> 3) * 2654435761u) >> 20) &
        (GC_WORD_CACHE_SIZE - 1)];
    size_t found;
    if (slot->word == word) {
        found = slot->idx;
    } else {
        found = gc_find_object(word);
        slot->word = word;
        slot->idx = found;
    }
    if (found == SIZE_MAX) return;
    GcObject *object = &gc_objects[found];
    if (object->meta & (1ULL << 24)) return;
    object->meta |= 1ULL << 24;
    gc_object_block(object)->live = 1;
    if (*work_len == *work_cap) {
        *work_cap = *work_cap ? *work_cap * 2 : 1024;
        *work = realloc(*work, *work_cap * sizeof(size_t));
        if (!*work) fail(0, "R004 out of memory");
    }
    (*work)[(*work_len)++] = found;
}
static void gc_scan_range(uintptr_t from, uintptr_t to, size_t **work,
                          size_t *work_len, size_t *work_cap) {
    if (from > to) { uintptr_t t = from; from = to; to = t; }
    from = (from + 7) & ~(uintptr_t)7;
    for (uintptr_t at = from; at + 8 <= to; at += 8) {
        uintptr_t word;
        memcpy(&word, (void *)at, 8);
        gc_mark_word(word, work, work_len, work_cap);
    }
}
static int gc_stack_base_ready;
static void gc_resolve_stack_base(void) {
    if (gc_stack_base_ready) return;
    gc_stack_base_ready = 1;
#if defined(__APPLE__)
    /* Returns the top (highest address) of this thread's stack. */
    void *stack_top = pthread_get_stackaddr_np(pthread_self());
    if (stack_top) gc_stack_base = (uintptr_t)stack_top;
#else
    pthread_attr_t attr;
    if (pthread_getattr_np(pthread_self(), &attr) == 0) {
        void *addr = NULL;
        size_t size = 0;
        if (pthread_attr_getstack(&attr, &addr, &size) == 0 && addr && size)
            gc_stack_base = (uintptr_t)addr + size;
        pthread_attr_destroy(&attr);
    }
#endif
}

GW_HOT static gc_int gc_collect_locked(void) {
    gc_resolve_stack_base();
    gc_arena_sync();
    gc_bytes_since_collect = 0;
    if (gc_objects_len == 0) return 0;
    gc_hint_range = NULL;
    gc_last_range = NULL;
    memset(gc_word_cache, 0, sizeof(gc_word_cache));
    gc_group_objects();
    size_t *work = NULL, work_len = 0, work_cap = 0;
    /* Roots: registers (setjmp buffer), stack, map internals. */
    gc_jmp_buf regs;
    gc_setjmp(&regs);
    gc_scan_range((uintptr_t)&regs, (uintptr_t)&regs + sizeof(regs),
                  &work, &work_len, &work_cap);
    volatile char stack_marker;
    uintptr_t sp = (uintptr_t)&stack_marker;
    uintptr_t base = gc_stack_base ? gc_stack_base : sp + 8 * 1024 * 1024;
    /* Cap at the main-parameter slot plus a margin: the
     * platform stack top can name an unmapped guard above
     * the argv/env area (macOS pthread_get_stackaddr_np). */
    if (gc_stack_fallback && base > gc_stack_fallback + 4096)
        base = gc_stack_fallback + 4096;
    if (base > sp && base - sp < 512u * 1024 * 1024)
        gc_scan_range(sp, base, &work, &work_len, &work_cap);
    /* Every registered map is a root. Its keys/values live in malloc
     * buffers; only the first word of each key (data) and value slot
     * (data/record/map pointer) can reference the arena, so scan by
     * stride instead of every word of both buffers. Nested maps are
     * registered roots themselves, so their internals are scanned
     * here too; arrays/records reached from a value are scanned as
     * objects below. */
    for (MapNode *node = map_nodes; node; node = node->next) {
        gc_mark_word((uintptr_t)node->map, &work, &work_len, &work_cap);
        struct gc_map *map = node->map;
        for (gc_int i = 0; i < map->len; i++) {
            gc_mark_word((uintptr_t)map->keys[i].data,
                         &work, &work_len, &work_cap);
            gc_mark_word((uintptr_t)gc_map_val_get(map, i).p,
                         &work, &work_len, &work_cap);
        }
    }
    /* Future/channel roots. Collection only runs with no active
     * worker (checked under this same mutex), and a future publishes
     * result/error before dropping the worker count, so those fields
     * are stable here without the future mutex. Channel queues can
     * still be mutated by send/recv/close from a thread that is not
     * a counted worker only via FFI, and locking the channel here is
     * safe: channel operations never take the arena mutex while
     * holding the channel mutex. Only the first word of each slot
     * can reference the arena (str/arr/rec/map pointer). */
    for (GcFuture *future = gc_futures; future; future = future->next) {
        gc_mark_word((uintptr_t)future->rec, &work, &work_len, &work_cap);
        gc_mark_word((uintptr_t)future->closure, &work, &work_len, &work_cap);
        gc_mark_word((uintptr_t)future->result.p, &work, &work_len, &work_cap);
        gc_mark_word((uintptr_t)future->error.data, &work, &work_len, &work_cap);
    }
    for (GcChannel *channel = gc_channels; channel; channel = channel->next) {
        gc_mark_word((uintptr_t)channel->rec, &work, &work_len, &work_cap);
        gw_plat_mutex_lock(&channel->mutex);
        for (gc_int i = 0; i < channel->len; i++)
            gc_mark_word((uintptr_t)channel->queue[channel->head + i].p,
                         &work, &work_len, &work_cap);
        gw_plat_mutex_unlock(&channel->mutex);
    }
    /* Callback pool roots: a claimed or pinned closure may be
     * reachable only from foreign code that has not called it
     * yet (collection still runs until a foreign thread
     * actually enters), so every slot closure is a root. The
     * pool registry and slot pointers are published under this
     * same arena mutex in gc_cb_claim. */
    for (CbPoolNode *node = gc_cb_pools; node; node = node->next)
        for (int i = 0; i < GW_CB_SLOTS; i++)
            if (node->pool->closures[i])
                gc_mark_word((uintptr_t)node->pool->closures[i],
                             &work, &work_len, &work_cap);
    while (work_len) {
        GcObject *object = &gc_objects[work[--work_len]];
        uintptr_t at = (uintptr_t)object->ptr;
        uintptr_t to = at + gc_object_size(object);
        for (; at + 8 <= to; at += 8) {
            uintptr_t word;
            memcpy(&word, (void *)at, 8);
            gc_mark_word(word, &work, &work_len, &work_cap);
        }
    }
    free(work);
    /* Sweep: free blocks with no marked object. The live flag set
     * during marking makes this O(blocks + objects). */
    gc_int freed = 0;
    gc_int live_bytes = 0;
    {
        size_t kept = 0;
        for (size_t i = 0; i < gc_objects_len; i++)
            if (gc_object_block(&gc_objects[i])->live)
                gc_objects[kept++] = gc_objects[i];
        gc_objects_len = kept;
    }
    /* Release map internals owned by maps in dead blocks in one
     * pass: gc_ranges is sorted by start, so each map binary-
     * searches its block instead of rescanning every map node for
     * every dead block. */
    {
        MapNode **mlink = &map_nodes;
        while (*mlink) {
            uintptr_t addr = (uintptr_t)(*mlink)->map;
            size_t lo = 0, hi = gc_ranges_len;
            while (lo < hi) {
                size_t mid = (lo + hi) / 2;
                if (gc_ranges[mid].start <= addr)
                    lo = mid + 1;
                else
                    hi = mid;
            }
            int dead = lo > 0 && addr < gc_ranges[lo - 1].end &&
                       !gc_ranges[lo - 1].block->live;
            if (dead) {
                MapNode *node = *mlink;
                *mlink = node->next;
                map_free_internals(node->map);
                free(node);
            } else {
                mlink = &(*mlink)->next;
            }
        }
    }
    Block **link = &pool;
    while (*link) {
        Block *block = *link;
        if (block->live) {
            live_bytes += (gc_int)block->capacity;
            link = &block->prev;
        } else {
            *link = block->prev;
            if (current == block) current = NULL;
            freed += (gc_int)block->capacity;
            gc_block_release(block);
        }
    }
    gc_arena_publish();
    if (!gc_threshold_explicit)
        gc_threshold = live_bytes > 1 * 1024 * 1024
                           ? live_bytes
                           : 1 * 1024 * 1024;
    return freed;
}
gc_int gc_collect(void) {
    gw_plat_mutex_lock(&gc_arena_mutex);
    gc_note_foreign_locked();
    /* Only the main stack is scanned: refuse while workers run,
     * once a foreign thread has entered, and on any non-main
     * thread. */
    gc_int freed = gc_workers_active || gc_foreign_active ||
                           !gc_is_main()
                       ? -1
                       : gc_collect_locked();
    gw_plat_mutex_unlock(&gc_arena_mutex);
    return freed;
}
gc_arr gc_stats(void) {
    gw_plat_mutex_lock(&gc_arena_mutex);
    gc_note_foreign_locked();
    gc_int live = 0, garbage = 0, blocks = 0;
    for (size_t i = 0; i < gc_objects_len; i++) {
        if (gc_objects[i].meta & (1ULL << 24))
            live += (gc_int)gc_object_size(&gc_objects[i]);
        else
            garbage += (gc_int)gc_object_size(&gc_objects[i]);
    }
    for (Block *block = pool; block; block = block->prev) blocks++;
    gc_int objects = (gc_int)gc_objects_len;
    gw_plat_mutex_unlock(&gc_arena_mutex);
    gc_arr out = gc_array(4, GC_INT);
    gc_int *data = out.data;
    data[0] = objects;
    data[1] = live;
    data[2] = garbage;
    data[3] = blocks;
    return out;
}
void gc_set_threshold(gc_int bytes) {
    gw_plat_mutex_lock(&gc_arena_mutex);
    gc_note_foreign_locked();
    gc_threshold = bytes;
    gc_threshold_explicit = 1;
    gw_plat_mutex_unlock(&gc_arena_mutex);
}

gc_int gc_depth_limit = 10000;
gc_int gc_main_depth = 0;
typedef struct {
    gc_int depth;
    gc_exc_frame *exc;
    int str_depth;
    int eq_depth;
    int is_worker; /* a counted spawn worker, not a foreign thread */
    int foreign_noted; /* gc_note_foreign_thread already ran here */
    GcTask *task; /* coroutine running on this worker, else NULL */
    gc_int depth_limit; /* per-task limit, 0 = gc_depth_limit */
    void *regex_span_buf; /* reusable regex_find_all span scratch */
    long regex_span_cap;
    uintptr_t sched_regs[GW_CTX_REGS]; /* worker-loop context */
} GcThreadState;
/* gc_enter/gc_leave run per user call, so the main thread (where
 * almost every program lives) keeps its state in a plain global
 * instead of paying a once-call + TLS lookup per call.
 * __thread would be simpler, but TLS relocations in the runtime
 * object cannot be linked by the embedded TinyCC. Workers keep the
 * TLS-key path; gc_init records the main thread id. */
static GcThreadState gc_main_state;
static unsigned long long gc_main_tid;
static int gc_main_ready;
static gw_plat_tls gc_state_key;
static gw_plat_once gc_state_once = GW_PLAT_ONCE_INIT;
static void gc_state_free(void *p) {
    GcThreadState *state = p;
    if (state) free(state->regex_span_buf);
    free(state);
}
static void gc_state_key_init(void) {
    gw_plat_tls_create(&gc_state_key, gc_state_free);
}
static GcThreadState *gc_state(void) {
    if (gc_main_ready && gw_plat_thread_id() == gc_main_tid)
        return &gc_main_state;
    gw_plat_once_call(&gc_state_once, gc_state_key_init);
    GcThreadState *state = gw_plat_tls_get(&gc_state_key);
    if (!state) {
        state = calloc(1, sizeof(GcThreadState));
        gw_plat_tls_set(&gc_state_key, state);
    }
    return state;
}

void gc_too_deep(gc_int loc) { fail(loc, "R006 recursion too deep"); }
static int gc_is_main(void) {
    return gc_main_ready && gw_plat_thread_id() == gc_main_tid;
}
static int gc_thread_is_worker(void) {
    return !gc_is_main() && gc_state()->is_worker;
}
static int gc_thread_foreign_noted(void) {
    return gc_state()->foreign_noted;
}
static void gc_thread_mark_foreign(void) {
    gc_state()->foreign_noted = 1;
}
void gc_enter(gc_int loc) {
    if (gc_is_main()) {
        if (++gc_main_depth > gc_depth_limit) gc_too_deep(loc);
        gc_main_state.depth = gc_main_depth;
        return;
    }
    GcThreadState *state = gc_state();
    gc_int limit = state->depth_limit ? state->depth_limit
                                      : gc_depth_limit;
    if (++state->depth > limit) gc_too_deep(loc);
    /* Safe point: only a queued task sets the flag, and
     * gc_safepoint itself checks this thread runs a task
     * whose slice expired, so foreign/main callers pay one
     * relaxed load. Yielding here is safe: no runtime lock
     * is held across a user-function entry. */
    if (gc_preempt_pending) gc_safepoint();
}
void gc_leave(void) {
    if (gc_is_main()) {
        gc_main_state.depth = --gc_main_depth;
        return;
    }
    --gc_state()->depth;
}

void gc_exc_push(gc_exc_frame *frame) {
    frame->prev = gc_state()->exc;
    frame->depth = gc_is_main() ? gc_main_depth : gc_state()->depth;
    gc_state()->exc = frame;
}
void gc_exc_pop(void) {
    if (gc_state()->exc) gc_state()->exc = gc_state()->exc->prev;
}
void gc_throw(gc_slot value, int tag, void *aux, gc_int loc) {
    gc_exc_frame *frame = gc_state()->exc;
    if (!frame) {
        gc_str message = gc_slot_str(value, tag, aux);
        fprintf(stderr, "uncaught exception: %.*s\n", (int)message.len, message.data);
        (void)loc;
        exit(1);
    }
    frame->value = value;
    frame->tag = tag;
    frame->aux = aux;
    gc_state()->depth = frame->depth;
    if (gc_is_main()) gc_main_depth = frame->depth;
    gc_longjmp(&frame->buf, 1);
}

/* Own setjmp/longjmp: the static runtime links no libc setjmp.
 * Saves callee-saved registers, stack pointer, and return address.
 * Mach-O (macOS) prefixes C symbols with an underscore in asm. */
#if defined(__APPLE__)
#define GW_ASM_LABEL(name) ".globl _" name "\n_" name ":\n"
#define GW_ASM_NAME(name) "_" name
#else
#define GW_ASM_LABEL(name) ".globl " name "\n" name ":\n"
#define GW_ASM_NAME(name) name
#endif
#if defined(_WIN32) && defined(__x86_64__)
/* Windows x64: argument in rcx, callee-saved rbx/rbp/rdi/rsi/
 * r12-r15 plus xmm6-xmm15 (saved unaligned into the enlarged
 * gc_jmp_buf, see gw.h). MinGW spells this asm; MSVC cannot,
 * which is why the runtime targets MinGW on Windows. */
__asm__(
    GW_ASM_LABEL("gc_setjmp")
    " mov %rbx, 0(%rcx)\n"
    " mov %rbp, 8(%rcx)\n"
    " mov %rdi, 16(%rcx)\n"
    " mov %rsi, 24(%rcx)\n"
    " mov %r12, 32(%rcx)\n"
    " mov %r13, 40(%rcx)\n"
    " mov %r14, 48(%rcx)\n"
    " mov %r15, 56(%rcx)\n"
    " lea 8(%rsp), %rax\n"
    " mov %rax, 64(%rcx)\n"
    " mov (%rsp), %rax\n"
    " mov %rax, 72(%rcx)\n"
    " movups %xmm6, 80(%rcx)\n"
    " movups %xmm7, 96(%rcx)\n"
    " movups %xmm8, 112(%rcx)\n"
    " movups %xmm9, 128(%rcx)\n"
    " movups %xmm10, 144(%rcx)\n"
    " movups %xmm11, 160(%rcx)\n"
    " movups %xmm12, 176(%rcx)\n"
    " movups %xmm13, 192(%rcx)\n"
    " movups %xmm14, 208(%rcx)\n"
    " movups %xmm15, 224(%rcx)\n"
    " xor %eax, %eax\n"
    " ret\n"
    GW_ASM_LABEL("gc_longjmp")
    " mov %edx, %eax\n"
    " test %eax, %eax\n"
    " jne 1f\n"
    " inc %eax\n"
    "1:\n"
    " mov 0(%rcx), %rbx\n"
    " mov 8(%rcx), %rbp\n"
    " mov 16(%rcx), %rdi\n"
    " mov 24(%rcx), %rsi\n"
    " mov 32(%rcx), %r12\n"
    " mov 40(%rcx), %r13\n"
    " mov 48(%rcx), %r14\n"
    " mov 56(%rcx), %r15\n"
    " movups 80(%rcx), %xmm6\n"
    " movups 96(%rcx), %xmm7\n"
    " movups 112(%rcx), %xmm8\n"
    " movups 128(%rcx), %xmm9\n"
    " movups 144(%rcx), %xmm10\n"
    " movups 160(%rcx), %xmm11\n"
    " movups 176(%rcx), %xmm12\n"
    " movups 192(%rcx), %xmm13\n"
    " movups 208(%rcx), %xmm14\n"
    " movups 224(%rcx), %xmm15\n"
    " mov 64(%rcx), %rsp\n"
    " jmp *72(%rcx)\n");
#elif defined(__x86_64__)
__asm__(
    GW_ASM_LABEL("gc_setjmp")
    " mov %rbx, 0(%rdi)\n"
    " mov %rbp, 8(%rdi)\n"
    " mov %r12, 16(%rdi)\n"
    " mov %r13, 24(%rdi)\n"
    " mov %r14, 32(%rdi)\n"
    " mov %r15, 40(%rdi)\n"
    " lea 8(%rsp), %rax\n"
    " mov %rax, 48(%rdi)\n"
    " mov (%rsp), %rax\n"
    " mov %rax, 56(%rdi)\n"
    " xor %eax, %eax\n"
    " ret\n"
    GW_ASM_LABEL("gc_longjmp")
    " mov %esi, %eax\n"
    " test %eax, %eax\n"
    " jne 1f\n"
    " inc %eax\n"
    "1:\n"
    " mov 0(%rdi), %rbx\n"
    " mov 8(%rdi), %rbp\n"
    " mov 16(%rdi), %r12\n"
    " mov 24(%rdi), %r13\n"
    " mov 32(%rdi), %r14\n"
    " mov 40(%rdi), %r15\n"
    " mov 48(%rdi), %rsp\n"
    " jmp *56(%rdi)\n");
#elif defined(__aarch64__)
__asm__(
    GW_ASM_LABEL("gc_setjmp")
    " stp x19, x20, [x0]\n"
    " stp x21, x22, [x0, #16]\n"
    " stp x23, x24, [x0, #32]\n"
    " stp x25, x26, [x0, #48]\n"
    " stp x27, x28, [x0, #64]\n"
    " stp x29, x30, [x0, #80]\n"
    " mov x1, sp\n"
    " str x1, [x0, #96]\n"
    " stp d8, d9, [x0, #104]\n"
    " stp d10, d11, [x0, #120]\n"
    " stp d12, d13, [x0, #136]\n"
    " stp d14, d15, [x0, #152]\n"
    " mov w0, #0\n"
    " ret\n"
    GW_ASM_LABEL("gc_longjmp")
    " ldp x19, x20, [x0]\n"
    " ldp x21, x22, [x0, #16]\n"
    " ldp x23, x24, [x0, #32]\n"
    " ldp x25, x26, [x0, #48]\n"
    " ldp x27, x28, [x0, #64]\n"
    " ldp x29, x30, [x0, #80]\n"
    " ldr x2, [x0, #96]\n"
    " ldp d8, d9, [x0, #104]\n"
    " ldp d10, d11, [x0, #120]\n"
    " ldp d12, d13, [x0, #136]\n"
    " ldp d14, d15, [x0, #152]\n"
    " mov sp, x2\n"
    " mov w0, w1\n"
    " cbnz w0, 1f\n"
    " mov w0, #1\n"
    "1:\n"
    " ret\n");
#else
#error "gc_setjmp needs an x86_64 or aarch64 port"
#endif



#if GC_CORO
/* Cooperative context switch: save callee-saved registers,
 * stack pointer, and return address into from[16], then load
 * to[16] and jump to its saved return address. A fresh task
 * context points at gc_ctx_trampoline with the task pointer
 * in the first callee-saved register (rbx / x19), which the
 * trampoline moves to the argument register. The switch is
 * a plain function call from the compiler's view: caller-
 * saved registers are clobbered, callee-saved ones are the
 * saved context's. */
void gc_ctx_switch(uintptr_t *from, uintptr_t *to);
void gc_ctx_trampoline(void);
void gc_task_entry(GcTask *task);
#if defined(_WIN32) && defined(__x86_64__)
/* Win64: from in rcx, to in rdx. Callee-saved rbx/rbp/rdi/
 * rsi/r12-r15 and xmm6-xmm15, rsp/rip, and the TEB stack
 * bounds (StackBase gs:0x08, StackLimit gs:0x10) so SEH
 * unwinding and stack checks see the task stack while it
 * runs; the worker's own bounds are saved on switch-out and
 * restored on switch-back. The task stack is fully committed
 * (gw_plat_stack_alloc), so there is no guard-page growth to
 * emulate: overflow hits the NOACCESS guard page, as on
 * POSIX. No .pdata covers this asm, so a foreign exception
 * cannot unwind through the trampoline; gc_task_entry's
 * setjmp frame is the boundary, as with gc_longjmp. Slots:
 * 0-7 rbx/rbp/rdi/rsi/r12-r15, 8 rsp, 9 rip, 10-29
 * xmm6-xmm15, 30 StackBase, 31 StackLimit. A fresh task
 * enters the trampoline with rsp = top-8 (rsp%16==8, as after
 * a call); the trampoline reserves the 32-byte shadow space
 * plus alignment before calling gc_task_entry. */
__asm__(
    GW_ASM_LABEL("gc_ctx_switch")
    " mov %rbx, 0(%rcx)\n"
    " mov %rbp, 8(%rcx)\n"
    " mov %rdi, 16(%rcx)\n"
    " mov %rsi, 24(%rcx)\n"
    " mov %r12, 32(%rcx)\n"
    " mov %r13, 40(%rcx)\n"
    " mov %r14, 48(%rcx)\n"
    " mov %r15, 56(%rcx)\n"
    " lea 8(%rsp), %rax\n"
    " mov %rax, 64(%rcx)\n"
    " mov (%rsp), %rax\n"
    " mov %rax, 72(%rcx)\n"
    " movups %xmm6, 80(%rcx)\n"
    " movups %xmm7, 96(%rcx)\n"
    " movups %xmm8, 112(%rcx)\n"
    " movups %xmm9, 128(%rcx)\n"
    " movups %xmm10, 144(%rcx)\n"
    " movups %xmm11, 160(%rcx)\n"
    " movups %xmm12, 176(%rcx)\n"
    " movups %xmm13, 192(%rcx)\n"
    " movups %xmm14, 208(%rcx)\n"
    " movups %xmm15, 224(%rcx)\n"
    " mov %gs:0x08, %rax\n"
    " mov %rax, 240(%rcx)\n"
    " mov %gs:0x10, %rax\n"
    " mov %rax, 248(%rcx)\n"
    " mov 0(%rdx), %rbx\n"
    " mov 8(%rdx), %rbp\n"
    " mov 16(%rdx), %rdi\n"
    " mov 24(%rdx), %rsi\n"
    " mov 32(%rdx), %r12\n"
    " mov 40(%rdx), %r13\n"
    " mov 48(%rdx), %r14\n"
    " mov 56(%rdx), %r15\n"
    " movups 80(%rdx), %xmm6\n"
    " movups 96(%rdx), %xmm7\n"
    " movups 112(%rdx), %xmm8\n"
    " movups 128(%rdx), %xmm9\n"
    " movups 144(%rdx), %xmm10\n"
    " movups 160(%rdx), %xmm11\n"
    " movups 176(%rdx), %xmm12\n"
    " movups 192(%rdx), %xmm13\n"
    " movups 208(%rdx), %xmm14\n"
    " movups 224(%rdx), %xmm15\n"
    " mov 240(%rdx), %rax\n"
    " mov %rax, %gs:0x08\n"
    " mov 248(%rdx), %rax\n"
    " mov %rax, %gs:0x10\n"
    " mov 64(%rdx), %rsp\n"
    " jmp *72(%rdx)\n"
    GW_ASM_LABEL("gc_ctx_trampoline")
    " mov %rbx, %rcx\n"
    " xor %ebp, %ebp\n"
    " sub $40, %rsp\n"
    " call " GW_ASM_NAME("gc_task_entry") "\n"
    " ud2\n");
#elif defined(__x86_64__)
__asm__(
    GW_ASM_LABEL("gc_ctx_switch")
    " mov %rbx, 0(%rdi)\n"
    " mov %rbp, 8(%rdi)\n"
    " mov %r12, 16(%rdi)\n"
    " mov %r13, 24(%rdi)\n"
    " mov %r14, 32(%rdi)\n"
    " mov %r15, 40(%rdi)\n"
    " lea 8(%rsp), %rax\n"
    " mov %rax, 48(%rdi)\n"
    " mov (%rsp), %rax\n"
    " mov %rax, 56(%rdi)\n"
    " mov 0(%rsi), %rbx\n"
    " mov 8(%rsi), %rbp\n"
    " mov 16(%rsi), %r12\n"
    " mov 24(%rsi), %r13\n"
    " mov 32(%rsi), %r14\n"
    " mov 40(%rsi), %r15\n"
    " mov 48(%rsi), %rsp\n"
    " jmp *56(%rsi)\n"
    GW_ASM_LABEL("gc_ctx_trampoline")
    " mov %rbx, %rdi\n"
    " xor %ebp, %ebp\n"
    " call " GW_ASM_NAME("gc_task_entry") "\n"
    " ud2\n");
#elif defined(__aarch64__)
__asm__(
    GW_ASM_LABEL("gc_ctx_switch")
    " stp x19, x20, [x0]\n"
    " stp x21, x22, [x0, #16]\n"
    " stp x23, x24, [x0, #32]\n"
    " stp x25, x26, [x0, #48]\n"
    " stp x27, x28, [x0, #64]\n"
    " stp x29, x30, [x0, #80]\n"
    " mov x2, sp\n"
    " str x2, [x0, #96]\n"
    " ldp x19, x20, [x1]\n"
    " ldp x21, x22, [x1, #16]\n"
    " ldp x23, x24, [x1, #32]\n"
    " ldp x25, x26, [x1, #48]\n"
    " ldp x27, x28, [x1, #64]\n"
    " ldp x29, x30, [x1, #80]\n"
    " ldr x2, [x1, #96]\n"
    " mov sp, x2\n"
    " ret\n"
    GW_ASM_LABEL("gc_ctx_trampoline")
    " mov x0, x19\n"
    " mov x29, #0\n"
    " bl " GW_ASM_NAME("gc_task_entry") "\n"
    " brk #0\n");
#endif
#endif /* GC_CORO */

gc_str gc_from_ptr(void *ptr) {
    gc_sandbox_require_process();
    char buf[32];
    int n = snprintf(buf, sizeof(buf), "ptr:%p", ptr);
    return arena_copy(buf, n);
}
gc_str gc_chr(gc_int code) {
    char buf[4];
    int n = 0;
    unsigned int c = (unsigned int)code;
    if (c < 0x80) {
        buf[n++] = (char)c;
    } else if (c < 0x800) {
        buf[n++] = (char)(0xc0 | (c >> 6));
        buf[n++] = (char)(0x80 | (c & 0x3f));
    } else if (c < 0x10000) {
        buf[n++] = (char)(0xe0 | (c >> 12));
        buf[n++] = (char)(0x80 | ((c >> 6) & 0x3f));
        buf[n++] = (char)(0x80 | (c & 0x3f));
    } else {
        buf[n++] = (char)(0xf0 | (c >> 18));
        buf[n++] = (char)(0x80 | ((c >> 12) & 0x3f));
        buf[n++] = (char)(0x80 | ((c >> 6) & 0x3f));
        buf[n++] = (char)(0x80 | (c & 0x3f));
    }
    return arena_copy(buf, n);
}
gc_int gc_ord(gc_str s) {
    if (s.len == 0) return -1;
    unsigned char c = s.data[0];
    if (c < 0x80) return c;
    if ((c & 0xe0) == 0xc0 && s.len >= 2)
        return ((c & 0x1f) << 6) | (s.data[1] & 0x3f);
    if ((c & 0xf0) == 0xe0 && s.len >= 3)
        return ((c & 0x0f) << 12) | ((s.data[1] & 0x3f) << 6) | (s.data[2] & 0x3f);
    if ((c & 0xf8) == 0xf0 && s.len >= 4)
        return ((c & 0x07) << 18) | ((s.data[1] & 0x3f) << 12) |
               ((s.data[2] & 0x3f) << 6) | (s.data[3] & 0x3f);
    return c;
}
void *gc_ptr_alloc(gc_int bytes) {
    gc_sandbox_require_process();
    void *ptr = calloc(1, bytes > 0 ? (size_t)bytes : 1);
    if (!ptr) fail(0, "R004 out of memory");
    return ptr;
}
void gc_ptr_free(void *ptr) {
    gc_sandbox_require_process();
    free(ptr);
}
void *gc_ptr_from_int(gc_int value) {
    gc_sandbox_require_process();
    return (void *)(long long)value;
}
gc_int gc_ptr_read_int(void *ptr, gc_int offset) {
    gc_sandbox_require_process();
    gc_int value;
    memcpy(&value, (char *)ptr + offset, sizeof(value));
    return value;
}
void gc_ptr_write_int(void *ptr, gc_int offset, gc_int value) {
    gc_sandbox_require_process();
    memcpy((char *)ptr + offset, &value, sizeof(value));
}
gc_int gc_ptr_read_byte(void *ptr, gc_int offset) {
    gc_sandbox_require_process();
    return ((unsigned char *)ptr)[offset];
}
void gc_ptr_write_byte(void *ptr, gc_int offset, gc_int value) {
    gc_sandbox_require_process();
    ((unsigned char *)ptr)[offset] = (unsigned char)value;
}
void *gc_ptr_read_ptr(void *ptr, gc_int offset) {
    gc_sandbox_require_process();
    void *value;
    memcpy(&value, (char *)ptr + offset, sizeof(value));
    return value;
}
void gc_ptr_write_ptr(void *ptr, gc_int offset, void *value) {
    gc_sandbox_require_process();
    memcpy((char *)ptr + offset, &value, sizeof(value));
}
double gc_ptr_read_float(void *ptr, gc_int offset) {
    gc_sandbox_require_process();
    double value;
    memcpy(&value, (char *)ptr + offset, sizeof(value));
    return value;
}
void gc_ptr_write_float(void *ptr, gc_int offset, double value) {
    gc_sandbox_require_process();
    memcpy((char *)ptr + offset, &value, sizeof(value));
}
void *gc_str_ptr(gc_str s) {
    gc_sandbox_require_process();
    return gc_cstr_alloc(s);
}
gc_str gc_ptr_str(void *ptr) {
    gc_sandbox_require_process(); return gc_from_cstr(ptr); }
/* ---- native HTTPS client ---- */
static gc_arr https_err(const char *message) {
    gc_str s = gc_string(message, (gc_int)strlen(message));
    return gc_result_err(&s, GC_STR, NULL);
}
/* OpenSSL is dlopened by soname at the first https call, never
 * linked: an https program builds and starts on a machine with
 * no libssl, and only the https call itself fails, with the
 * clear err below. GW_LIBSSL, when set, names the one library
 * to load (a bundled libssl beside the program); otherwise the
 * usual runtime sonames are tried. This mirrors the dlopened
 * loader in the self-hosted emitter
 * (selfhost/emit/stmt-c-header-https.gw), error string included. */
typedef struct ssl_ctx_st SSL_CTX;
typedef struct ssl_st SSL;
typedef struct ssl_method_st SSL_METHOD;
static const SSL_METHOD *(*TLS_client_method)(void);
static SSL_CTX *(*SSL_CTX_new)(const SSL_METHOD *);
static void (*SSL_CTX_free)(SSL_CTX *);
static int (*SSL_CTX_set_default_verify_paths)(SSL_CTX *);
static void (*SSL_CTX_set_verify)(SSL_CTX *, int, void *);
static SSL *(*SSL_new)(SSL_CTX *);
static void (*SSL_free)(SSL *);
static int (*SSL_set_fd)(SSL *, int);
static long (*SSL_ctrl)(SSL *, int, long, void *);
static int (*SSL_set1_host)(SSL *, const char *);
static int (*SSL_connect)(SSL *);
static int (*SSL_read)(SSL *, void *, int);
static int (*SSL_write)(SSL *, const void *, int);
static int (*SSL_shutdown)(SSL *);
static gw_plat_mutex gw_https_mutex = GW_PLAT_MUTEX_INIT;
static int gw_https_loaded(void) {
    return TLS_client_method && SSL_CTX_new && SSL_CTX_free &&
        SSL_CTX_set_default_verify_paths && SSL_CTX_set_verify &&
        SSL_new && SSL_free && SSL_set_fd && SSL_ctrl &&
        SSL_set1_host && SSL_connect && SSL_read &&
        SSL_write && SSL_shutdown;
}
static int gw_https_load(void) {
    if (gw_https_loaded()) return 1;
    gw_plat_mutex_lock(&gw_https_mutex);
    if (!gw_https_loaded()) {
        void *lib = NULL;
        gc_sandbox_https_env_scrub();
        const char *env = gc_sandbox_lib_env("GW_LIBSSL");
        if (env && *env) {
            lib = gw_plat_dl_open(env);
        } else {
            const char *names[] = {
#if defined(_WIN32)
                "libssl-3-x64.dll", "libssl-3.dll",
                "libssl-1_1-x64.dll", "libeay32.dll",
#else
                "libssl.so.3", "libssl.so",
                "libssl.so.1.1", "libssl.3.dylib", "libssl.dylib",
                "/opt/homebrew/opt/openssl@3/lib/libssl.3.dylib",
                "/usr/local/opt/openssl@3/lib/libssl.3.dylib",
#endif
                NULL };
            for (int i = 0; names[i] && !lib; i++)
                lib = gw_plat_dl_open(names[i]);
        }
        if (lib) {
            TLS_client_method = (const SSL_METHOD *(*)(void))
                gw_plat_dl_sym(lib, "TLS_client_method");
            SSL_CTX_new = (SSL_CTX *(*)(const SSL_METHOD *))
                gw_plat_dl_sym(lib, "SSL_CTX_new");
            SSL_CTX_free = (void (*)(SSL_CTX *))
                gw_plat_dl_sym(lib, "SSL_CTX_free");
            SSL_CTX_set_default_verify_paths =
                (int (*)(SSL_CTX *)) gw_plat_dl_sym(lib,
                    "SSL_CTX_set_default_verify_paths");
            SSL_CTX_set_verify = (void (*)(SSL_CTX *, int, void *))
                gw_plat_dl_sym(lib, "SSL_CTX_set_verify");
            SSL_new = (SSL *(*)(SSL_CTX *)) gw_plat_dl_sym(lib, "SSL_new");
            SSL_free = (void (*)(SSL *)) gw_plat_dl_sym(lib, "SSL_free");
            SSL_set_fd = (int (*)(SSL *, int))
                gw_plat_dl_sym(lib, "SSL_set_fd");
            SSL_ctrl = (long (*)(SSL *, int, long, void *))
                gw_plat_dl_sym(lib, "SSL_ctrl");
            SSL_set1_host = (int (*)(SSL *, const char *))
                gw_plat_dl_sym(lib, "SSL_set1_host");
            SSL_connect = (int (*)(SSL *)) gw_plat_dl_sym(lib, "SSL_connect");
            SSL_read = (int (*)(SSL *, void *, int))
                gw_plat_dl_sym(lib, "SSL_read");
            SSL_write = (int (*)(SSL *, const void *, int))
                gw_plat_dl_sym(lib, "SSL_write");
            SSL_shutdown = (int (*)(SSL *))
                gw_plat_dl_sym(lib, "SSL_shutdown");
        }
    }
    int ok = gw_https_loaded();
    gw_plat_mutex_unlock(&gw_https_mutex);
    return ok;
}
#define SSL_VERIFY_PEER 0x01
#define SSL_CTRL_SET_TLSEXT_HOSTNAME 55
#define TLSEXT_NAMETYPE_host_name 0
static int SSL_set_tlsext_host_name(SSL *ssl, const char *name) {
    return (int)SSL_ctrl(ssl, SSL_CTRL_SET_TLSEXT_HOSTNAME,
                         TLSEXT_NAMETYPE_host_name, (void *)name);
}
void *gc_dl_open(const char *name) {
    return gw_plat_dl_open(name);
}
void *gc_dl_sym(void *lib, const char *name) {
    return gw_plat_dl_sym(lib, name);
}
/* Blocking-call offload (defined with the scheduler
 * below): inside a task, run fn(arg) on a helper thread
 * while the task suspends and return 1; elsewhere return
 * 0 and the caller runs the operation inline. */
static int gc_blocking_run(void (*fn)(void *), void *arg);
static gc_arr gc_https_request_impl(gc_str method, gc_str url, gc_str headers,
                        gc_str body, gc_int timeout_ms, gc_int max_bytes) {
    gc_sandbox_require_net();
    char *url_c = gc_cstr_alloc(url);
    char *method_c = gc_cstr_alloc(method);
    char *headers_c = gc_cstr_alloc(headers);
    gc_arr result;
    char host[256];
    char path[2048];
    int port = 443;
    const char *rest = url_c;
    if (strncmp(rest, "https://", 8) != 0) {
        result = https_err("url must start with https://");
        goto done;
    }
    rest += 8;
    const char *slash = strchr(rest, '/');
    const char *host_end = slash ? slash : rest + strlen(rest);
    const char *colon = NULL;
    const char *host_at = rest;
    size_t host_len;
    if (rest[0] == '[') {
        const char *close = memchr(rest, ']', (size_t)(host_end - rest));
        if (!close || (close + 1 < host_end && close[1] != ':')) {
            result = https_err("bad host in url");
            goto done;
        }
        host_at = rest + 1;
        host_len = (size_t)(close - host_at);
        if (close + 1 < host_end) colon = close + 1;
    } else {
        colon = memchr(rest, ':', (size_t)(host_end - rest));
        host_len = colon ? (size_t)(colon - rest)
                         : (size_t)(host_end - rest);
    }
    if (host_len == 0 || host_len >= sizeof(host)) {
        result = https_err("bad host in url");
        goto done;
    }
    memcpy(host, host_at, host_len);
    host[host_len] = 0;
    if (colon) port = atoi(colon + 1);
    if (port < 1 || port > 65535) {
        result = https_err("bad port in url");
        goto done;
    }
    /* Endpoint gate before DNS and before dlopening
     * libssl: a denied host is never resolved and a
     * net-only grant never loads native code for it. */
    gc_sandbox_require_net_endpoint(host, port);
    if (!gw_https_load()) {
        result = https_err("https unavailable: libssl not found (install OpenSSL or set GW_LIBSSL to a bundled libssl)");
        goto done;
    }
    snprintf(path, sizeof(path), "%s", slash ? slash : "/");
    {
        gw_plat_socket fd = gw_plat_tcp_connect(
            host, port, -1, timeout_ms);
        if (fd == GW_PLAT_INVALID_SOCKET) {
            result = https_err("connect failed");
            goto done;
        }
        SSL_CTX *ctx = SSL_CTX_new(TLS_client_method());
        if (!ctx) { gw_plat_socket_close(fd); result = https_err("tls context failed"); goto done; }
        SSL_CTX_set_verify(ctx, SSL_VERIFY_PEER, NULL);
        SSL_CTX_set_default_verify_paths(ctx);
        SSL *ssl = SSL_new(ctx);
        SSL_set_fd(ssl, (int)fd);
        SSL_set_tlsext_host_name(ssl, host);
        SSL_set1_host(ssl, host);
        if (SSL_connect(ssl) != 1) {
            result = https_err("tls handshake or certificate verification failed");
            SSL_free(ssl);
            SSL_CTX_free(ctx);
            gw_plat_socket_close(fd);
            goto done;
        }
        char request[8192];
        int request_len = snprintf(
            request, sizeof(request),
            "%s %s HTTP/1.1\r\nHost: %s\r\nUser-Agent: GwejhCode\r\n"
            "Accept: */*\r\nConnection: close\r\nContent-Length: %lld\r\n%s\r\n",
            method_c, path, host, (long long)body.len, headers_c);
        SSL_write(ssl, request, request_len);
        if (body.len) SSL_write(ssl, body.data, (int)body.len);
        size_t cap = 65536, len = 0;
        char *response = malloc(cap);
        for (;;) {
            if (len == cap) {
                cap *= 2;
                response = realloc(response, cap);
            }
            int n = SSL_read(ssl, response + len, (int)(cap - len));
            if (n <= 0) break;
            len += (size_t)n;
            if ((gc_int)len > max_bytes + 65536) break;
        }
        SSL_shutdown(ssl);
        SSL_free(ssl);
        SSL_CTX_free(ctx);
        gw_plat_socket_close(fd);
        int status = 0;
        if (len > 12) status = atoi(response + 9);
        char *body_at = NULL;
        for (size_t i = 0; i + 4 <= len; i++)
            if (!memcmp(response + i, "\r\n\r\n", 4)) { body_at = response + i + 4; break; }
        if (!body_at) {
            free(response);
            result = https_err("bad http response");
            goto done;
        }
        size_t body_len = len - (size_t)(body_at - response);
        /* Decode chunked transfer encoding when present. */
        int chunked = 0;
        for (size_t i = 0; i + 17 < (size_t)(body_at - response); i++)
            if (!gw_plat_strncasecmp(response + i,
                                     "transfer-encoding:", 18)) {
                /* Bounded case-insensitive search for the
                 * chunked token inside this header block. */
                size_t j;
                for (j = i; j + 7 <= (size_t)(body_at - response);
                     j++)
                    if (!gw_plat_strncasecmp(response + j,
                                             "chunked", 7))
                        chunked = 1;
            }
        char *decoded = body_at;
        size_t decoded_len = body_len;
        if (chunked) {
            decoded = malloc(body_len + 1);
            decoded_len = 0;
            char *at = body_at, *end = response + len;
            while (at < end) {
                char *line_end = strstr(at, "\r\n");
                if (!line_end) break;
                long chunk = strtol(at, NULL, 16);
                if (chunk <= 0) break;
                at = line_end + 2;
                if (at + chunk > end) chunk = end - at;
                memcpy(decoded + decoded_len, at, (size_t)chunk);
                decoded_len += (size_t)chunk;
                at += chunk + 2;
            }
        }
        if ((gc_int)decoded_len > max_bytes) {
            if (chunked) free(decoded);
            free(response);
            result = https_err("response too large");
            goto done;
        }
        gc_str out = arena_copy(decoded, (gc_int)decoded_len);
        if (chunked) free(decoded);
        free(response);
        if (status < 200 || status >= 300) {
            char message[128];
            snprintf(message, sizeof(message), "https status %d", status);
            result = https_err(message);
            goto done;
        }
        result = gc_result_ok(&out, GC_STR, NULL);
    }
done:
    gc_cstr_free(url_c);
    gc_cstr_free(method_c);
    gc_cstr_free(headers_c);
    return result;
}

struct GcHttpsJob { gc_str method, url, headers, body;
                    gc_int timeout_ms, max_bytes; gc_arr result; };
static void gc_https_job(void *p) {
    struct GcHttpsJob *job = p;
    job->result = gc_https_request_impl(job->method, job->url,
        job->headers, job->body, job->timeout_ms,
        job->max_bytes);
}
gc_arr gc_https_request(gc_str method, gc_str url,
                        gc_str headers, gc_str body,
                        gc_int timeout_ms, gc_int max_bytes) {
    struct GcHttpsJob job = {method, url, headers, body,
                             timeout_ms, max_bytes, {0}};
    if (gc_blocking_run(gc_https_job, &job)) return job.result;
    return gc_https_request_impl(method, url, headers, body,
                                 timeout_ms, max_bytes);
}

/* ---- M:N scheduler, futures, channels ----
 * Stage 1 cooperative coroutines: spawn/async create a task
 * (a Future plus its own stack) queued on a pool of N worker
 * threads instead of one thread per future. N is the online
 * CPU count clamped to 2..8 (the affinity mask on Linux), or
 * GW_WORKERS (1..64) when set. Inside a task, await, channel
 * recv/recv_timeout/select_recv, future wait, sleep_ms, and
 * yield_now suspend the task and free its worker to run the
 * next runnable task, so waiting on many futures/channels
 * needs no manual select_recv polling loop and one worker
 * (GW_WORKERS=1) still makes progress through nested
 * spawn/await and producer/consumer pairs. The main thread
 * and foreign FFI threads are not tasks: their await/recv
 * keep blocking on the future/channel condvar while the pool
 * runs the producers.
 * Stage 2: safe-point preemption yields a task whose time
 * slice (GW_TASK_SLICE_MS, default 5, 0 disables) expired
 * while another task is queued, checked at generated loop
 * back-edges and at gc_enter (function entry, threaded
 * programs only); it is cooperative, not async-signal
 * preemption, so a long native/extern call still holds its
 * worker until it returns. Blocking builtins (tcp
 * accept/recv/send/connect/poll/recv_timeout/
 * connect_timeout/reactor_wait, fd_poll, read/write/copy/
 * list file, input, read_key, run_cmd, https_request) run
 * on a detached helper thread while the task suspends, so
 * they do not hold a worker; one helper per in-flight call,
 * and a failed thread creation falls back to running the
 * call inline on the worker. Deadlock detection: when the
 * main thread blocks in an indefinite await/recv/
 * recv_timeout/select_recv/future wait and no runnable or
 * running task, timer, completing task, or blocking call
 * can wake anything, the program fails R013 instead of
 * hanging; it is disabled once an extern call or foreign
 * thread exists, because C code could still send/close.
 * Coroutine stacks are 8 MiB
 * mmap with a guard page, cached for reuse; the per-task
 * call-depth limit is 8192 (1 KiB per activation) so deep
 * recursion fails R006 instead of hitting the guard page.
 * Platforms without a context switch below (Windows, other
 * arches) keep the old thread-per-future path: same surface,
 * await/recv block that thread.
 *
 * Waiter protocol: a suspending task registers a GcWaiter
 * node (task + generation) on the future/channel under that
 * object's mutex, then takes the scheduler mutex, marks
 * itself waiting, releases the object mutex, and switches
 * to its worker holding the scheduler mutex; the worker
 * loop continues holding it, and whichever worker later
 * resumes the task holds it across the switch back, so the
 * resumed task releases it. A waker detaches nodes under
 * the object mutex, copies task+generation out, and only
 * then takes the scheduler mutex to move a still-waiting
 * task of that generation to the run queue; a task that
 * already woke by timeout has a newer generation, so the
 * stale wake is a no-op and the sender retries the next
 * waiter. The waiting task owns its node and unlinks/frees
 * it after resuming, so no node is freed under a waker.
 * Timed waits also sit on a deadline list; idle workers
 * cond-wait until the nearest deadline and move expired
 * tasks to the run queue. */
#if GC_CORO
static gc_int gc_sched_now_ms(void) {
    return (gc_int)gw_plat_now_ms();
}
static gc_int gc_sched_deadline(gc_int timeout_ms) {
    gc_int now = gc_sched_now_ms();
    if (timeout_ms > 1000000000000LL) timeout_ms = 1000000000000LL;
    if (timeout_ms > LLONG_MAX - now) return LLONG_MAX;
    return now + timeout_ms;
}
static gw_plat_mutex gc_sched_mutex = GW_PLAT_MUTEX_INIT;
static gw_plat_cond gc_sched_cond = GW_PLAT_COND_INIT;
static GcTask *gc_run_head, *gc_run_tail;
static GcTask *gc_timer_head;
static int gc_sched_started;
/* Stage-2 accounting, all under gc_sched_mutex except the
 * pending flag (relaxed atomic, read at safe points). */
volatile int gc_preempt_pending;
static gc_int gc_slice_ms = 5;
static int gc_sched_running; /* tasks on a worker now */
static int gc_sched_waiting; /* tasks suspended (state 2) */
static int gc_sched_completing; /* done, wake not yet sent */
static int gc_blocking_inflight; /* helper-thread calls */
static volatile int gc_ext_blocked; /* non-task waiters */
static volatile void *gc_ext_wait_obj; /* its future/channel,
                                          NULL = select */
static int gc_ext_wake_pending; /* wake delivered to it,
                                   not yet observed */
static void *gc_worker_main(void *arg);
/* Caller holds gc_sched_mutex. Deadlock check (stage 2):
 * a non-task thread (in practice main; foreign/extern
 * disables the check) is blocked indefinitely and nothing
 * can wake it or any waiting task: no runnable or running
 * task, no timer, no completing task whose wake is still
 * in flight, and no blocking helper call. Failing R013
 * beats hanging forever; the counts name the shape. */
static void gc_deadlock_check_locked(void) {
    if (!gc_ext_blocked || gc_ext_wake_pending ||
        gc_run_head || gc_timer_head || gc_sched_running ||
        gc_sched_completing || gc_blocking_inflight)
        return;
    if (gc_foreign_active || gc_locked_alloc_only) return;
    fprintf(stderr,
            "R013 deadlock: %d task(s) waiting and the main "
            "thread blocked, with no runnable task, timer, "
            "or blocking call able to wake them\n",
            gc_sched_waiting);
    fflush(stderr);
    exit(1);
}
/* Non-task indefinite wait registration for the deadlock
 * check. Begin is called with the future/channel/select
 * mutex held (after the ready check, before cond_wait),
 * matching the task waiter lock order object -> sched. */
static void gc_ext_block_begin(void *obj) {
#if GC_CORO
    gw_plat_mutex_lock(&gc_sched_mutex);
    gc_ext_blocked++;
    gc_ext_wait_obj = obj;
    /* Any earlier wake was observed by the ready check
     * the caller just made under the object mutex. */
    gc_ext_wake_pending = 0;
    gc_deadlock_check_locked();
    gw_plat_mutex_unlock(&gc_sched_mutex);
#else
    (void)obj;
#endif
}
static void gc_ext_block_end(void) {
#if GC_CORO
    gw_plat_mutex_lock(&gc_sched_mutex);
    if (gc_ext_blocked > 0) gc_ext_blocked--;
    if (!gc_ext_blocked) {
        gc_ext_wait_obj = NULL;
        gc_ext_wake_pending = 0;
    }
    gw_plat_mutex_unlock(&gc_sched_mutex);
#endif
}
/* A wake is being delivered to non-task waiters (channel
 * send/close, future done): if it targets the object the
 * blocked main thread waits on (or any channel, for
 * select), the deadlock check must stay quiet until main
 * observes it, even if every task then finishes. Caller
 * holds the object mutex, before signalling, matching the
 * object -> sched lock order of gc_ext_block_begin. */
static void gc_ext_wake_note(void *obj) {
#if GC_CORO
    if (!gc_ext_blocked) return;
    if (gc_ext_wait_obj && gc_ext_wait_obj != obj) return;
    gw_plat_mutex_lock(&gc_sched_mutex);
    gc_ext_wake_pending++;
    gw_plat_mutex_unlock(&gc_sched_mutex);
#else
    (void)obj;
#endif
}
/* Caller holds gc_sched_mutex. */
static void gc_run_enqueue_locked(GcTask *task) {
    task->next_run = NULL;
    if (gc_run_tail) gc_run_tail->next_run = task;
    else gc_run_head = task;
    gc_run_tail = task;
    if (gc_slice_ms > 0) gc_preempt_pending = 1;
    gw_plat_cond_signal(&gc_sched_cond);
}
/* Caller holds gc_sched_mutex. */
static void gc_timer_remove_locked(GcTask *task) {
    GcTask **link = &gc_timer_head;
    while (*link && *link != task) link = &(*link)->next_timer;
    if (*link) *link = task->next_timer;
    task->next_timer = NULL;
    task->deadline_ms = 0;
}
/* Caller holds gc_sched_mutex. */
static void gc_timer_insert_locked(GcTask *task) {
    GcTask **link = &gc_timer_head;
    while (*link && (*link)->deadline_ms <= task->deadline_ms)
        link = &(*link)->next_timer;
    task->next_timer = *link;
    *link = task;
    /* An idle worker may be waiting without a deadline, or
     * until a later one; make it recompute. */
    gw_plat_cond_broadcast(&gc_sched_cond);
}
static int gc_task_wake(GcTask *task, unsigned long long gen) {
    gw_plat_mutex_lock(&gc_sched_mutex);
    int woke = 0;
    if (task->state == 2 && task->gen == gen) {
        if (task->deadline_ms) gc_timer_remove_locked(task);
        task->state = 0;
        gc_sched_waiting--;
        gc_run_enqueue_locked(task);
        woke = 1;
    }
    gw_plat_mutex_unlock(&gc_sched_mutex);
    return woke;
}
/* Detach the first waiter under the object mutex and try to
 * wake it; stale nodes (owner already timed out) are skipped
 * so one send still wakes one live waiter. Returns 1 when a
 * live waiter was woken. */
static int gc_wait_wake_one(GcWaiter **list, gw_plat_mutex *mutex) {
    for (;;) {
        gw_plat_mutex_lock(mutex);
        GcWaiter *node = *list;
        if (!node) {
            gw_plat_mutex_unlock(mutex);
            return 0;
        }
        *list = node->next;
        GcTask *task = node->task;
        unsigned long long gen = node->gen;
        gw_plat_mutex_unlock(mutex);
        if (gc_task_wake(task, gen)) return 1;
    }
}
/* Detach every waiter and wake the live ones (future done,
 * channel close). */
static void gc_wait_wake_all(GcWaiter **list, gw_plat_mutex *mutex) {
    /* Copy task+generation pairs out under the object mutex
     * before waking: owners free their nodes as soon as they
     * resume (by timeout, or by this wake on another worker),
     * so the detached list must not be walked unlocked.
     * Nodes stay owner-freed. */
    size_t count = 0, cap = 0;
    GcTask **tasks = NULL;
    unsigned long long *gens = NULL;
    gw_plat_mutex_lock(mutex);
    GcWaiter *nodes = *list;
    *list = NULL;
    for (GcWaiter *node = nodes; node; node = node->next) {
        if (count == cap) {
            cap = cap ? cap * 2 : 8;
            tasks = realloc(tasks, cap * sizeof(GcTask *));
            gens = realloc(gens, cap * sizeof(unsigned long long));
            if (!tasks || !gens) fail(0, "R004 allocation too large");
        }
        tasks[count] = node->task;
        gens[count] = node->gen;
        count++;
    }
    gw_plat_mutex_unlock(mutex);
    for (size_t i = 0; i < count; i++) gc_task_wake(tasks[i], gens[i]);
    free(tasks);
    free(gens);
}
/* Owner-side cleanup after a suspend: unlink the node if a
 * waker has not detached it already, then free it. */
static void gc_waiter_cleanup(GcWaiter **list, gw_plat_mutex *mutex,
                              GcWaiter *node) {
    gw_plat_mutex_lock(mutex);
    GcWaiter **link = list;
    while (*link && *link != node) link = &(*link)->next;
    if (*link) *link = node->next;
    gw_plat_mutex_unlock(mutex);
    free(node);
}
static GcWaiter *gc_waiter_new(GcTask *task, unsigned long long gen) {
    GcWaiter *node = malloc(sizeof(GcWaiter));
    if (!node) fail(0, "R004 allocation too large");
    node->task = task;
    node->gen = gen;
    node->next = NULL;
    return node;
}
/* Suspend the current task. Caller holds gc_sched_mutex and
 * has registered any waiter nodes; deadline_ms is a
 * monotonic deadline or 0 for none. On resume the scheduler
 * mutex is held again and released here. */
static void gc_task_suspend(GcTask *task, gc_int deadline_ms) {
    task->state = 2;
    task->deadline_ms = deadline_ms;
    if (deadline_ms) gc_timer_insert_locked(task);
    gc_ctx_switch(task->regs, gc_state()->sched_regs);
    gw_plat_mutex_unlock(&gc_sched_mutex);
}
static void gc_task_yield(GcTask *task) {
    gw_plat_mutex_lock(&gc_sched_mutex);
    task->state = 0;
    gc_run_enqueue_locked(task);
    gc_ctx_switch(task->regs, gc_state()->sched_regs);
    gw_plat_mutex_unlock(&gc_sched_mutex);
}
/* Safe-point preemption: yield the current task when its
 * slice expired and another task is queued. The counter
 * throttles the clock check to one per 1024 safe points;
 * the pending flag (queue non-empty) gates entry, so an
 * uncontended task pays nothing here. On resume the worker
 * dispatch has already granted a fresh slice. */
void gc_safepoint(void) {
    GcTask *task = gc_state()->task;
    if (!task || gc_slice_ms <= 0) return;
    if (++task->safepoint_count < 1024) return;
    task->safepoint_count = 0;
    if (gc_sched_now_ms() < task->slice_deadline_ms) return;
    gw_plat_mutex_lock(&gc_sched_mutex);
    if (!gc_run_head) {
        task->slice_deadline_ms =
            gc_sched_now_ms() + gc_slice_ms;
        gw_plat_mutex_unlock(&gc_sched_mutex);
        return;
    }
    task->state = 0;
    gc_run_enqueue_locked(task);
    gc_ctx_switch(task->regs, gc_state()->sched_regs);
    gw_plat_mutex_unlock(&gc_sched_mutex);
}
/* Blocking-call offload: run fn(arg) on a detached helper
 * thread while the task suspends, so a blocking syscall
 * does not hold a worker. The helper marks itself a worker
 * (allocation stays on the locked path; the suspended task
 * still counts as active, so collection stays refused) and
 * wakes the task under the scheduler mutex in the same
 * critical section that drops the in-flight count, so the
 * deadlock check never sees a gap. arg lives on the task
 * stack, which stays valid while suspended, and the helper
 * touches it only inside fn, before the wake. Returns 0
 * (run inline) off-task or when the thread cannot start. */
typedef struct {
    void (*fn)(void *);
    void *arg;
    GcTask *task;
    unsigned long long gen;
} GcBlockingJob;
static void *gc_blocking_main(void *p) {
    GcBlockingJob *job = p;
    gc_state()->is_worker = 1;
    job->fn(job->arg);
    gw_plat_mutex_lock(&gc_sched_mutex);
    gc_blocking_inflight--;
    GcTask *task = job->task;
    if (task->state == 2 && task->gen == job->gen) {
        task->state = 0;
        gc_sched_waiting--;
        gc_run_enqueue_locked(task);
    }
    gw_plat_mutex_unlock(&gc_sched_mutex);
    free(job);
    return NULL;
}
static int gc_blocking_run(void (*fn)(void *), void *arg) {
    GcTask *task = gc_state()->task;
    if (!task) return 0;
    GcBlockingJob *job = malloc(sizeof(GcBlockingJob));
    if (!job) return 0;
    job->fn = fn;
    job->arg = arg;
    job->task = task;
    job->gen = ++task->gen;
    gw_plat_mutex_lock(&gc_sched_mutex);
    gc_blocking_inflight++;
    gw_plat_thread thread;
    if (gw_plat_thread_create(&thread, gc_blocking_main,
                              job) != 0) {
        gc_blocking_inflight--;
        gw_plat_mutex_unlock(&gc_sched_mutex);
        free(job);
        return 0;
    }
    gw_plat_thread_detach(&thread);
    gc_task_suspend(task, 0);
    return 1;
}
/* Coroutine stack cache: 8 MiB usable plus a guard page.
 * Virtual only until touched; the cache is capped so a burst
 * of tasks does not pin address space. */
#define GC_TASK_STACK_SIZE (8 * 1024 * 1024)
static void *gc_stack_cache[16];
static int gc_stack_cache_len;
static void *gc_stack_acquire(void) {
    gw_plat_mutex_lock(&gc_sched_mutex);
    void *map = gc_stack_cache_len
        ? gc_stack_cache[--gc_stack_cache_len] : NULL;
    gw_plat_mutex_unlock(&gc_sched_mutex);
    if (map) return map;
    map = gw_plat_stack_alloc(GC_TASK_STACK_SIZE);
    if (!map) fail(0, "R007 cannot start task");
    return map;
}
static void gc_stack_release(void *map) {
    gw_plat_mutex_lock(&gc_sched_mutex);
    if (gc_stack_cache_len < 16) {
        gc_stack_cache[gc_stack_cache_len++] = map;
        gw_plat_mutex_unlock(&gc_sched_mutex);
        return;
    }
    gw_plat_mutex_unlock(&gc_sched_mutex);
    gw_plat_stack_free(map, GC_TASK_STACK_SIZE);
}
static int gc_sched_worker_count(void) {
    const char *env = getenv("GW_WORKERS");
    if (env && *env) {
        long n = strtol(env, NULL, 10);
        if (n >= 1 && n <= 64) return (int)n;
    }
    long n = gw_plat_cpu_count();
    if (n < 2) n = 2;
    if (n > 8) n = 8;
    return (int)n;
}
/* Caller holds gc_sched_mutex. Starts the pool once; a
 * partial start still runs tasks, zero workers is fatal. */
static void gc_sched_ensure_locked(void) {
    if (gc_sched_started) return;
    gc_sched_started = 1;
    const char *slice = getenv("GW_TASK_SLICE_MS");
    if (slice && *slice) {
        long n = strtol(slice, NULL, 10);
        gc_slice_ms = n < 0 ? 0 : n > 1000 ? 1000 : n;
    }
    int want = gc_sched_worker_count();
    int started = 0;
    for (int i = 0; i < want; i++) {
        gw_plat_thread thread;
        if (gw_plat_thread_create(&thread, gc_worker_main, NULL) == 0) {
            gw_plat_thread_detach(&thread);
            started++;
        }
    }
    if (!started) fail(0, "R007 cannot start thread");
}
static void gc_future_publish(GcFuture *future);
static void gc_future_wake(GcFuture *future);
static void gc_workers_decrement(void);
void gc_task_entry(GcTask *task) {
    /* Resumed by a worker holding the scheduler mutex. */
    gw_plat_mutex_unlock(&gc_sched_mutex);
    GcFuture *future = task->future;
    gc_exc_frame frame;
    gc_exc_push(&frame);
    if (gc_setjmp(&frame.buf) == 0) {
        future->result = future->thunk(future->closure);
        gc_exc_pop();
    } else {
        gc_exc_pop();
        future->failed = 1;
        future->error = gc_slot_str(frame.value, frame.tag, frame.aux);
    }
    gc_future_publish(future);
    gw_plat_mutex_lock(&gc_sched_mutex);
    task->state = 3;
    gc_ctx_switch(task->regs, gc_state()->sched_regs);
    fail(0, "R007 task resumed after finish");
}
static void *gc_worker_main(void *arg) {
    (void)arg;
    GcThreadState *state = gc_state();
    state->is_worker = 1;
    gw_plat_mutex_lock(&gc_sched_mutex);
    for (;;) {
        gc_int now = gc_sched_now_ms();
        while (gc_timer_head && gc_timer_head->deadline_ms <= now) {
            GcTask *task = gc_timer_head;
            gc_timer_remove_locked(task);
            if (task->state == 2) {
                task->state = 0;
                gc_sched_waiting--;
                gc_run_enqueue_locked(task);
            }
        }
        GcTask *task = gc_run_head;
        if (!task) {
            gc_deadlock_check_locked();
            if (gc_timer_head) {
                gc_int wait = gc_timer_head->deadline_ms - now;
                if (wait < 0) wait = 0;
                if (wait > 86400000LL) wait = 86400000LL;
                gw_plat_cond_timedwait_ms(&gc_sched_cond,
                                          &gc_sched_mutex, wait);
            } else {
                gw_plat_cond_wait(&gc_sched_cond, &gc_sched_mutex);
            }
            continue;
        }
        gc_run_head = task->next_run;
        if (!gc_run_head) {
            gc_run_tail = NULL;
            gc_preempt_pending = 0;
        }
        task->next_run = NULL;
        task->state = 1;
        gc_sched_running++;
        task->safepoint_count = 0;
        task->slice_deadline_ms = gc_slice_ms > 0
            ? gc_sched_now_ms() + gc_slice_ms : 0;
        state->task = task;
        state->depth = task->depth;
        state->exc = task->exc;
        state->str_depth = task->str_depth;
        state->eq_depth = task->eq_depth;
        state->depth_limit = 8192;
        /* Switch holding the scheduler mutex; the task
         * releases it on entry/resume and reacquires it
         * before switching back, so this loop always
         * continues holding it. */
        gc_ctx_switch(state->sched_regs, task->regs);
        task->depth = state->depth;
        task->exc = state->exc;
        task->str_depth = state->str_depth;
        task->eq_depth = state->eq_depth;
        state->task = NULL;
        state->depth = 0;
        state->exc = NULL;
        state->str_depth = 0;
        state->eq_depth = 0;
        gc_sched_running--;
        if (task->state == 2) gc_sched_waiting++;
        if (task->state == 3) {
            gc_sched_completing++;
            /* The task is fully switched out: only now drop
             * the active count and wake awaiters, so an
             * awaiter that immediately collects or resets
             * the arena cannot race the finishing task, and
             * gc_collect after await never sees a stale
             * active worker. */
            GcFuture *future = task->future;
            void *map = task->stack;
            task->stack = NULL;
            gw_plat_mutex_unlock(&gc_sched_mutex);
            gc_workers_decrement();
            gc_future_wake(future);
            if (map) gc_stack_release(map);
            gw_plat_mutex_lock(&gc_sched_mutex);
            gc_sched_completing--;
        }
    }
    return NULL;
}
#else
/* No context switch on this platform: no safe-point
 * preemption, no blocking offload, no deadlock check;
 * thread-per-future blocking is the stage-1 fallback. */
volatile int gc_preempt_pending;
void gc_safepoint(void) {}
static int gc_blocking_run(void (*fn)(void *), void *arg) {
    (void)fn; (void)arg;
    return 0;
}
static void gc_ext_block_begin(void *obj) { (void)obj; }
static void gc_ext_block_end(void) {}
static void gc_ext_wake_note(void *obj) { (void)obj; }
#endif /* GC_CORO */
static void gc_workers_decrement(void) {
    gw_plat_mutex_lock(&gc_arena_mutex);
    if (gc_workers_active > 0) gc_workers_active--;
    gc_workers_publish();
    gw_plat_mutex_unlock(&gc_arena_mutex);
}
static void gc_future_wake(GcFuture *future) {
    gw_plat_mutex_lock(&future->mutex);
    gc_ext_wake_note(future);
    gw_plat_cond_broadcast(&future->ready);
    gw_plat_mutex_unlock(&future->mutex);
#if GC_CORO
    if (future->task)
        gc_wait_wake_all(&future->waiters, &future->mutex);
#endif
}
/* Publish done; the closure env is unrooted so it can be
 * collected, and result/error root through the registry.
 * A pooled task defers the active-count drop and the wake
 * to its worker loop after it switches out (see there);
 * the thread-per-future fallback drops and wakes here,
 * where the joiner still orders await after thread exit. */
static void gc_future_publish(GcFuture *future) {
    gw_plat_mutex_lock(&future->mutex);
    future->closure = NULL;
    future->done = 1;
    gw_plat_mutex_unlock(&future->mutex);
    if (!future->task) {
        gc_workers_decrement();
        gc_future_wake(future);
    }
}
#if !GC_CORO
static void *gc_future_main(void *arg) {
    gc_state()->is_worker = 1;
    GcFuture *future = arg;
    gc_exc_frame frame;
    gc_exc_push(&frame);
    if (gc_setjmp(&frame.buf) == 0) {
        future->result = future->thunk(future->closure);
        gc_exc_pop();
    } else {
        gc_exc_pop();
        future->failed = 1;
        future->error = gc_slot_str(frame.value, frame.tag, frame.aux);
    }
    gc_future_publish(future);
    return NULL;
}
#endif
gc_rec gc_spawn(gc_rec closure, gc_slot (*thunk)(gc_rec), int tag, void *aux) {
    GcFuture *future = calloc(1, sizeof(GcFuture));
    if (!future) fail(0, "R004 allocation too large");
    future->closure = closure;
    future->thunk = thunk;
    future->tag = tag;
    future->aux = aux;
    gw_plat_mutex_init(&future->mutex);
    gw_plat_cond_init(&future->ready);
    gw_plat_mutex_lock(&gc_arena_mutex);
    gc_note_foreign_locked();
    future->next = gc_futures;
    gc_futures = future;
    gc_workers_active++;
    gc_workers_publish();
    gw_plat_mutex_unlock(&gc_arena_mutex);
#if GC_CORO
    GcTask *task = calloc(1, sizeof(GcTask));
    if (!task) fail(0, "R004 allocation too large");
    task->future = future;
    future->task = task;
    task->stack = gc_stack_acquire();
    long page = gw_plat_page_size();
    uintptr_t top = (uintptr_t)task->stack + (uintptr_t)page +
                    GC_TASK_STACK_SIZE;
#if defined(_WIN32) && defined(__x86_64__)
    task->regs[0] = (uintptr_t)task; /* rbx, trampoline arg */
    task->regs[8] = top - 8; /* rsp, rsp%16==8 at trampoline */
    task->regs[9] = (uintptr_t)gc_ctx_trampoline;
    task->regs[30] = top; /* TEB StackBase */
    task->regs[31] = (uintptr_t)task->stack + (uintptr_t)page;
#elif defined(__x86_64__)
    task->regs[0] = (uintptr_t)task;
    task->regs[6] = top - 16;
    task->regs[7] = (uintptr_t)gc_ctx_trampoline;
#elif defined(__aarch64__)
    task->regs[0] = (uintptr_t)task;
    task->regs[11] = (uintptr_t)gc_ctx_trampoline;
    task->regs[12] = top & ~(uintptr_t)15;
#endif
    gw_plat_mutex_lock(&gc_sched_mutex);
    gc_sched_ensure_locked();
    task->state = 0;
    gc_run_enqueue_locked(task);
    gw_plat_mutex_unlock(&gc_sched_mutex);
#else
    if (gw_plat_thread_create(&future->thread, gc_future_main, future) != 0)
        fail(0, "R007 cannot start thread");
#endif
    gc_rec rec = gc_record(1);
    rec[0].p = future;
    future->rec = rec;
    return rec;
}
static void gc_await_throw_self(gc_int loc) {
    gc_slot slot;
    slot.s = gc_string("future cannot await itself", 26);
    gc_throw(slot, GC_STR, NULL, loc);
}
gc_slot gc_await(gc_rec rec, gc_int loc) {
    GcFuture *future = rec[0].p;
#if GC_CORO
    GcTask *task = gc_state()->task;
    if (task && future->task) {
        if (future->task == task) gc_await_throw_self(loc);
        for (;;) {
            gw_plat_mutex_lock(&future->mutex);
            if (future->done) break;
            unsigned long long gen = ++task->gen;
            GcWaiter *node = gc_waiter_new(task, gen);
            node->next = future->waiters;
            future->waiters = node;
            gw_plat_mutex_lock(&gc_sched_mutex);
            gw_plat_mutex_unlock(&future->mutex);
            gc_task_suspend(task, 0);
            gc_waiter_cleanup(&future->waiters, &future->mutex, node);
        }
        int failed = future->failed;
        gc_slot result = future->result;
        gc_str error = future->error;
        gw_plat_mutex_unlock(&future->mutex);
        if (failed) {
            gc_slot slot;
            slot.s = error;
            gc_throw(slot, GC_STR, NULL, loc);
        }
        return result;
    }
#endif
    gw_plat_mutex_lock(&future->mutex);
    if (!future->done && !future->task &&
        gw_plat_thread_is_self(&future->thread)) {
        gw_plat_mutex_unlock(&future->mutex);
        gc_await_throw_self(loc);
    }
#if !GC_CORO
    if (!future->joining) {
        /* The one joiner: join outside the mutex so concurrent
         * awaiters can observe done and return the cached result
         * without waiting for the join itself. */
        future->joining = 1;
        gw_plat_mutex_unlock(&future->mutex);
        gw_plat_thread_join(&future->thread);
        gw_plat_mutex_lock(&future->mutex);
    }
#endif
    if (!future->done) {
        gc_ext_block_begin(future);
        while (!future->done)
            gw_plat_cond_wait(&future->ready, &future->mutex);
        gc_ext_block_end();
    }
    int failed = future->failed;
    gc_slot result = future->result;
    gc_str error = future->error;
    gw_plat_mutex_unlock(&future->mutex);
    if (failed) {
        gc_slot slot;
        slot.s = error;
        gc_throw(slot, GC_STR, NULL, loc);
    }
    return result;
}
gc_rec gc_channel_new(void) {
    GcChannel *channel = calloc(1, sizeof(GcChannel));
    if (!channel) fail(0, "R004 allocation too large");
    gw_plat_mutex_init(&channel->mutex);
    gw_plat_cond_init(&channel->ready);
    gw_plat_mutex_lock(&gc_arena_mutex);
    gc_note_foreign_locked();
    channel->next = gc_channels;
    gc_channels = channel;
    gw_plat_mutex_unlock(&gc_arena_mutex);
    gc_rec rec = gc_record(1);
    rec[0].p = channel;
    channel->rec = rec;
    return rec;
}
/* Select waiters on the main/foreign threads sleep on one
 * global cond, broadcast by every send/close after the
 * channel mutex is released and before coroutine waiters
 * are woken, so a coroutine select registering under this
 * mutex cannot miss a send that raced its scan. */
static gw_plat_mutex gc_select_mutex = GW_PLAT_MUTEX_INIT;
static gw_plat_cond gc_select_cond = GW_PLAT_COND_INIT;
static void gc_select_broadcast(void) {
    gw_plat_mutex_lock(&gc_select_mutex);
    gw_plat_cond_broadcast(&gc_select_cond);
    gw_plat_mutex_unlock(&gc_select_mutex);
}
void gc_channel_send(gc_rec rec, gc_slot value) {
    GcChannel *channel = rec[0].p;
    gw_plat_mutex_lock(&channel->mutex);
    if (channel->head + channel->len == channel->cap) {
        if (channel->head > 0) {
            memmove(channel->queue, channel->queue + channel->head,
                    sizeof(gc_slot) * (size_t)channel->len);
            channel->head = 0;
        } else {
            channel->cap = channel->cap ? channel->cap * 2 : 16;
            channel->queue = realloc(channel->queue,
                                     sizeof(gc_slot) * (size_t)channel->cap);
            if (!channel->queue) fail(0, "R004 allocation too large");
        }
    }
    channel->queue[channel->head + channel->len++] = value;
    gc_ext_wake_note(channel);
    gw_plat_cond_signal(&channel->ready);
    gw_plat_mutex_unlock(&channel->mutex);
    gc_select_broadcast();
#if GC_CORO
    gc_wait_wake_one(&channel->waiters, &channel->mutex);
#endif
}
static void gc_recv_throw_closed(gc_int loc) {
    gc_slot slot;
    slot.s = gc_string("recv on closed channel", 22);
    gc_throw(slot, GC_STR, NULL, loc);
}
/* Caller holds channel->mutex and len > 0. */
static gc_slot gc_channel_pop_locked(GcChannel *channel) {
    gc_slot value = channel->queue[channel->head++];
    channel->len--;
    if (channel->len == 0) channel->head = 0;
    return value;
}
gc_slot gc_channel_recv(gc_rec rec, gc_int loc) {
    GcChannel *channel = rec[0].p;
#if GC_CORO
    GcTask *task = gc_state()->task;
    if (task) {
        for (;;) {
            gw_plat_mutex_lock(&channel->mutex);
            if (channel->len > 0) {
                gc_slot value = gc_channel_pop_locked(channel);
                gw_plat_mutex_unlock(&channel->mutex);
                return value;
            }
            if (channel->closed) {
                gw_plat_mutex_unlock(&channel->mutex);
                gc_recv_throw_closed(loc);
            }
            unsigned long long gen = ++task->gen;
            GcWaiter *node = gc_waiter_new(task, gen);
            node->next = channel->waiters;
            channel->waiters = node;
            gw_plat_mutex_lock(&gc_sched_mutex);
            gw_plat_mutex_unlock(&channel->mutex);
            gc_task_suspend(task, 0);
            gc_waiter_cleanup(&channel->waiters, &channel->mutex, node);
        }
    }
#endif
    gw_plat_mutex_lock(&channel->mutex);
    if (channel->len == 0 && !channel->closed) {
        gc_ext_block_begin(channel);
        while (channel->len == 0 && !channel->closed)
            gw_plat_cond_wait(&channel->ready, &channel->mutex);
        gc_ext_block_end();
    }
    if (channel->len == 0) {
        gw_plat_mutex_unlock(&channel->mutex);
        gc_recv_throw_closed(loc);
    }
    gc_slot value = gc_channel_pop_locked(channel);
    gw_plat_mutex_unlock(&channel->mutex);
    return value;
}
void gc_channel_close(gc_rec rec) {
    GcChannel *channel = rec[0].p;
    gw_plat_mutex_lock(&channel->mutex);
    channel->closed = 1;
    gc_ext_wake_note(channel);
    gw_plat_cond_broadcast(&channel->ready);
    gw_plat_mutex_unlock(&channel->mutex);
    gc_select_broadcast();
#if GC_CORO
    gc_wait_wake_all(&channel->waiters, &channel->mutex);
#endif
}

/* ---- non-blocking scheduler primitives ---- */
/* Monotonic deadline for a timed cond wait; saturates instead
 * of overflowing on absurd timeouts. */
static gc_int gc_cond_deadline_ms(gc_int timeout_ms) {
    gc_int now = (gc_int)gw_plat_now_ms();
    if (timeout_ms > 1000000000000LL)
        timeout_ms = 1000000000000LL;
    return timeout_ms > LLONG_MAX - now ? LLONG_MAX
                                        : now + timeout_ms;
}
gc_bool gc_future_ready(gc_rec rec) {
    GcFuture *future = rec[0].p;
    gw_plat_mutex_lock(&future->mutex);
    int done = future->done;
    gw_plat_mutex_unlock(&future->mutex);
    return done;
}
gc_bool gc_future_wait(gc_rec rec, gc_int timeout_ms) {
    GcFuture *future = rec[0].p;
#if GC_CORO
    GcTask *task = gc_state()->task;
    if (task && future->task && timeout_ms != 0) {
        gc_int deadline = timeout_ms < 0
            ? 0 : gc_sched_deadline(timeout_ms);
        for (;;) {
            gw_plat_mutex_lock(&future->mutex);
            if (future->done) {
                gw_plat_mutex_unlock(&future->mutex);
                return 1;
            }
            if (deadline && gc_sched_now_ms() >= deadline) {
                gw_plat_mutex_unlock(&future->mutex);
                return 0;
            }
            unsigned long long gen = ++task->gen;
            GcWaiter *node = gc_waiter_new(task, gen);
            node->next = future->waiters;
            future->waiters = node;
            gw_plat_mutex_lock(&gc_sched_mutex);
            gw_plat_mutex_unlock(&future->mutex);
            gc_task_suspend(task, deadline);
            gc_waiter_cleanup(&future->waiters, &future->mutex, node);
        }
    }
#endif
    gw_plat_mutex_lock(&future->mutex);
    if (timeout_ms < 0) {
        if (!future->done) {
            gc_ext_block_begin(future);
            while (!future->done)
                gw_plat_cond_wait(&future->ready,
                                  &future->mutex);
            gc_ext_block_end();
        }
    } else if (timeout_ms > 0) {
        gc_int deadline = gc_cond_deadline_ms(timeout_ms);
        while (!future->done) {
            gc_int remain = deadline - (gc_int)gw_plat_now_ms();
            if (remain <= 0) break;
            if (gw_plat_cond_timedwait_ms(&future->ready,
                                          &future->mutex,
                                          remain))
                break;
        }
    }
    int done = future->done;
    gw_plat_mutex_unlock(&future->mutex);
    return done;
}
gc_int gc_channel_len(gc_rec rec) {
    GcChannel *channel = rec[0].p;
    gw_plat_mutex_lock(&channel->mutex);
    gc_int len = channel->len;
    gw_plat_mutex_unlock(&channel->mutex);
    return len;
}
gc_bool gc_channel_try_recv(gc_rec rec, gc_slot *out) {
    GcChannel *channel = rec[0].p;
    gw_plat_mutex_lock(&channel->mutex);
    int got = channel->len > 0;
    if (got) *out = gc_channel_pop_locked(channel);
    gw_plat_mutex_unlock(&channel->mutex);
    return got;
}
gc_int gc_channel_recv_timeout(gc_rec rec, gc_int timeout_ms, gc_slot *out) {
    GcChannel *channel = rec[0].p;
#if GC_CORO
    GcTask *task = gc_state()->task;
    if (task && timeout_ms != 0) {
        gc_int deadline = timeout_ms < 0
            ? 0 : gc_sched_deadline(timeout_ms);
        for (;;) {
            gw_plat_mutex_lock(&channel->mutex);
            if (channel->len > 0) {
                *out = gc_channel_pop_locked(channel);
                gw_plat_mutex_unlock(&channel->mutex);
                return 1;
            }
            if (channel->closed) {
                gw_plat_mutex_unlock(&channel->mutex);
                return -1;
            }
            if (deadline && gc_sched_now_ms() >= deadline) {
                gw_plat_mutex_unlock(&channel->mutex);
                return 0;
            }
            unsigned long long gen = ++task->gen;
            GcWaiter *node = gc_waiter_new(task, gen);
            node->next = channel->waiters;
            channel->waiters = node;
            gw_plat_mutex_lock(&gc_sched_mutex);
            gw_plat_mutex_unlock(&channel->mutex);
            gc_task_suspend(task, deadline);
            gc_waiter_cleanup(&channel->waiters, &channel->mutex, node);
        }
    }
#endif
    gw_plat_mutex_lock(&channel->mutex);
    if (timeout_ms < 0) {
        if (channel->len == 0 && !channel->closed) {
            gc_ext_block_begin(channel);
            while (channel->len == 0 && !channel->closed)
                gw_plat_cond_wait(&channel->ready,
                                  &channel->mutex);
            gc_ext_block_end();
        }
    } else if (timeout_ms > 0) {
        gc_int deadline = gc_cond_deadline_ms(timeout_ms);
        while (channel->len == 0 && !channel->closed) {
            gc_int remain = deadline - (gc_int)gw_plat_now_ms();
            if (remain <= 0) break;
            if (gw_plat_cond_timedwait_ms(&channel->ready,
                                          &channel->mutex,
                                          remain))
                break;
        }
    }
    gc_int result = channel->len > 0 ? 1 : channel->closed ? -1 : 0;
    if (result == 1) *out = gc_channel_pop_locked(channel);
    gw_plat_mutex_unlock(&channel->mutex);
    return result;
}
void gc_yield_now(void) {
#if GC_CORO
    GcTask *task = gc_state()->task;
    if (task) {
        gc_task_yield(task);
        return;
    }
#endif
    gw_plat_yield();
}
/* Cooperative sleep for gc_sleep_ms: 1 when the current
 * task suspended until the deadline, 0 when the caller
 * should sleep (main/foreign thread, fallback path). */
static int gc_task_sleep_ms(gc_int ms) {
#if GC_CORO
    GcTask *task = gc_state()->task;
    if (task && ms > 0) {
        gw_plat_mutex_lock(&gc_sched_mutex);
        task->gen++;
        gc_task_suspend(task, gc_sched_deadline(ms));
        return 1;
    }
#else
    (void)ms;
#endif
    return 0;
}
static int gc_channel_closed_empty(gc_rec rec) {
    GcChannel *channel = rec[0].p;
    gw_plat_mutex_lock(&channel->mutex);
    int closed = channel->closed && channel->len == 0;
    gw_plat_mutex_unlock(&channel->mutex);
    return closed;
}
gc_int gc_channel_select(gc_rec *channels, gc_int count,
                         gc_int timeout_ms, gc_slot *out) {
#if GC_CORO
    GcTask *task = gc_state()->task;
    if (task && timeout_ms != 0) {
        gc_int deadline = timeout_ms < 0
            ? 0 : gc_sched_deadline(timeout_ms);
        for (;;) {
            /* Scan and register under the select mutex: a
             * send enqueues, then broadcasts under this
             * mutex, then wakes coroutine waiters, so a
             * value arriving during the scan is either seen
             * by the scan or wakes the registered node. */
            gw_plat_mutex_lock(&gc_select_mutex);
            int all_closed = 1;
            gc_int picked = -1;
            for (gc_int i = 0; i < count; i++) {
                if (gc_channel_try_recv(channels[i], out)) {
                    picked = i;
                    break;
                }
                if (!gc_channel_closed_empty(channels[i]))
                    all_closed = 0;
            }
            if (picked >= 0) {
                gw_plat_mutex_unlock(&gc_select_mutex);
                return picked;
            }
            if (all_closed) {
                gw_plat_mutex_unlock(&gc_select_mutex);
                return -2;
            }
            if (deadline && gc_sched_now_ms() >= deadline) {
                gw_plat_mutex_unlock(&gc_select_mutex);
                return -1;
            }
            unsigned long long gen = ++task->gen;
            GcWaiter **nodes = malloc(sizeof(GcWaiter *) *
                                      (size_t)(count > 0 ? count : 1));
            if (!nodes) fail(0, "R004 allocation too large");
            for (gc_int i = 0; i < count; i++) {
                GcChannel *channel = channels[i][0].p;
                GcWaiter *node = gc_waiter_new(task, gen);
                nodes[i] = node;
                gw_plat_mutex_lock(&channel->mutex);
                node->next = channel->waiters;
                channel->waiters = node;
                gw_plat_mutex_unlock(&channel->mutex);
            }
            gw_plat_mutex_lock(&gc_sched_mutex);
            gw_plat_mutex_unlock(&gc_select_mutex);
            gc_task_suspend(task, deadline);
            for (gc_int i = 0; i < count; i++) {
                GcChannel *channel = channels[i][0].p;
                gc_waiter_cleanup(&channel->waiters,
                                  &channel->mutex, nodes[i]);
            }
            free(nodes);
        }
    }
#endif
    gc_int deadline =
        timeout_ms > 0 ? gc_cond_deadline_ms(timeout_ms) : 0;
    int ext_counted = 0;
    gw_plat_mutex_lock(&gc_select_mutex);
    for (;;) {
        int all_closed = 1;
        for (gc_int i = 0; i < count; i++) {
            if (gc_channel_try_recv(channels[i], out)) {
                gw_plat_mutex_unlock(&gc_select_mutex);
                if (ext_counted) gc_ext_block_end();
                return i;
            }
            if (!gc_channel_closed_empty(channels[i]))
                all_closed = 0;
        }
        if (all_closed) {
            gw_plat_mutex_unlock(&gc_select_mutex);
            if (ext_counted) gc_ext_block_end();
            return -2;
        }
        if (timeout_ms == 0) {
            gw_plat_mutex_unlock(&gc_select_mutex);
            return -1;
        }
        if (timeout_ms < 0) {
            if (!ext_counted) {
                gc_ext_block_begin(NULL);
                ext_counted = 1;
            }
            gw_plat_cond_wait(&gc_select_cond, &gc_select_mutex);
        } else {
            gc_int remain = deadline - (gc_int)gw_plat_now_ms();
            if (remain <= 0 ||
                gw_plat_cond_timedwait_ms(&gc_select_cond,
                                          &gc_select_mutex,
                                          remain)) {
                /* One last scan before reporting timeout: a
                 * send may have raced the deadline. */
                for (gc_int i = 0; i < count; i++)
                    if (gc_channel_try_recv(channels[i], out)) {
                        gw_plat_mutex_unlock(&gc_select_mutex);
                        if (ext_counted) gc_ext_block_end();
                        return i;
                    }
                gw_plat_mutex_unlock(&gc_select_mutex);
                if (ext_counted) gc_ext_block_end();
                return -1;
            }
        }
    }
}

/* Generated programs get a generous stack (capped by the hard limit) and a
 * matching activation limit, so deep recursion either works or fails with
 * R006 instead of segfaulting. One KiB per activation covers the locals and
 * temporaries of typical generated frames with room to spare. */
static int gc_argc;
static char **gc_argv;
void gc_init(int argc, char **argv) {
    /* Winsock startup on Windows; a no-op on POSIX. */
    (void)gw_plat_socket_init();
    /* Parse the sandbox grant before any user code (and
     * before the early return below): an invalid marker
     * refuses the run, and env_set cannot widen the mask. */
    gc_sandbox_init();
    /* Root the generated-code fast-path helpers: they are only
     * referenced from inline code in generated programs, so a
     * section-garbage-collected link would otherwise drop them. */
    if (argc == -12345) {
        (void)gc_alloc_slow(0);
        gc_index_fail(0);
        gc_map_set_slow(NULL, gc_string("", 0), (gc_slot){0}, 0);
        (void)gc_map_get_fail(NULL, gc_string("", 0), 0);
    }
    gc_workers_publish();
    gc_main_tid = gw_plat_thread_id();
    gc_main_ready = 1;
    /* Real stack top from the platform layer: scanning past the mapped stack
     * (a guessed base above argc) segfaults depending on ASLR and
     * environment size. */
    gc_stack_base = (uintptr_t)&argc;
    gc_stack_fallback = (uintptr_t)&argc;
    /* The real stack top is resolved lazily on the first
     * collection (gc_resolve_stack_base): the collector is its
     * only reader, and musl pthread_getattr_np probes the stack
     * extent page by page with failing mremap calls -- 33
     * syscalls of startup tax every program paid even when
     * nothing is ever collected. The &argc fallback above stays
     * until then, exactly as on a platform with no extent API. */
    gc_argc = argc;
    gc_argv = argv;
    {
        long long limit = gw_plat_stack_depth_limit();
        if (limit > 0) gc_depth_limit = (gc_int)limit;
    }
}

void gc_cleanup(void) {
    /* Called once from main right before exit: the OS reclaims the
     * arena and map buffers wholesale, so walking every block and
     * map to free() them only adds munmap work to process exit
     * (measurable on append/map workloads). Just reset the state
     * so a stray later allocation starts from a clean pool. */
    map_nodes = NULL;
    gc_futures = NULL;
    gc_channels = NULL;
    marks = NULL;
    marks_len = marks_cap = 0;
    pool = NULL;
    current = NULL;
    gc_objects_len = 0;
    gc_arena_publish();
}

void gc_overflow(gc_int loc) { fail(loc, "R001 integer overflow"); }

gc_int gc_add(gc_int a, gc_int b, gc_int loc) {
    gc_int n;
    if (__builtin_add_overflow(a, b, &n)) gc_overflow(loc);
    return n;
}

gc_int gc_sub(gc_int a, gc_int b, gc_int loc) {
    gc_int n;
    if (__builtin_sub_overflow(a, b, &n)) gc_overflow(loc);
    return n;
}

gc_int gc_mul(gc_int a, gc_int b, gc_int loc) {
    gc_int n;
    if (__builtin_mul_overflow(a, b, &n)) gc_overflow(loc);
    return n;
}

gc_int gc_neg(gc_int n, gc_int loc) { return gc_sub(0, n, loc); }

static void check_divisor(gc_int a, gc_int b, gc_int loc) {
    if (!b) fail(loc, "R002 division by zero");
    if (a == LLONG_MIN && b == -1) gc_overflow(loc);
}

void gc_div_zero(gc_int loc) { fail(loc, "R002 division by zero"); }
gc_int gc_div(gc_int a, gc_int b, gc_int loc) {
    check_divisor(a, b, loc);
    return a / b;
}

gc_int gc_mod(gc_int a, gc_int b, gc_int loc) {
    check_divisor(a, b, loc);
    return a % b;
}

gc_str gc_string(const char *data, gc_int len) {
    return make_str(data, len, 0, count_cp(data, len));
}

/* Growable buffers (concat/append results) carry spare capacity so
 * building a value in a loop is amortized O(n) instead of copying the
 * whole value every step (quadratic time and arena). An 8-byte header
 * before the data holds the tip: the length the buffer was last
 * extended to. In-place extension is allowed only when tip == len,
 * i.e. this value is the buffer's current tip; a stale alias (smaller
 * len after another alias extended) copies instead, so immutable
 * semantics hold: no alias ever sees another alias's extension, and
 * elements below every alias's len are never written. */
#define GC_GROW_HEADER 8
static void *grow_alloc(gc_int cap, size_t width, gc_int tip) {
    if (cap < 0 || (size_t)cap > (SIZE_MAX - GC_GROW_HEADER) / width)
        fail(0, "R004 allocation too large");
    char *base = allocate(GC_GROW_HEADER + (size_t)cap * width);
    *(gc_int *)base = tip;
    return base + GC_GROW_HEADER;
}
static gc_int grow_tip(const void *data) {
    return ((const gc_int *)data)[-GC_GROW_HEADER / (int)sizeof(gc_int)];
}
static void grow_set_tip(void *data, gc_int tip) {
    ((gc_int *)data)[-GC_GROW_HEADER / (int)sizeof(gc_int)] = tip;
}
static gc_int grow_cap(gc_int len, gc_int need) {
    /* Strings grow x8, arrays x16 (gc_append): a replaced buffer
     * stays in the arena under its aliases, so every growth
     * copy also faults in the old buffer's pages a second time
     * as retained garbage. Fewer, larger jumps cut the total
     * copied/faulted bytes; the spare capacity is virtual
     * until written, so it costs address space, not RSS. */
    gc_int cap = len > 8 ? len : 8;
    while (cap < need) {
        if (cap > LLONG_MAX / 8) fail(0, "R004 allocation too large");
        cap *= 8;
    }
    /* Once a string has already grown past 8 KiB it is a
     * builder, not a value: jump straight to 1 MiB instead of
     * copying/faulting through every x8 step below it. The
     * spare capacity is virtual until written. */
    if (len >= 8192 && cap < 1024 * 1024) cap = 1024 * 1024;
    return cap;
}

GW_HOT gc_str gc_concat(gc_str a, gc_str b) {
    if (!a.len) return b;
    if (!b.len) return a;
    gc_int n = gc_add(a.len, b.len, 0);
    if (a.cap >= n && grow_tip(a.data) == a.len) {
        char *buf = (char *)a.data;
        memmove(buf + a.len, b.data, b.len);
        grow_set_tip(buf, n);
        return make_str(buf, n, a.cap, a.cp + b.cp);
    }
    gc_int cap = grow_cap(a.len, n);
    char *buf = grow_alloc(cap, 1, n);
    memcpy(buf, a.data, a.len);
    memcpy(buf + a.len, b.data, b.len);
    return make_str(buf, n, cap, a.cp + b.cp);
}

/* String builder on scratch memory: str/print of nested values used
 * to allocate one arena string per concat step (quadratic arena use
 * for a large record/map/array). Now only the final string lands in
 * the arena, at its exact size. */
void gc_sb_init(gc_sb *sb) { sb->buf = NULL; sb->len = 0; sb->cap = 0; }
void gc_sb_append(gc_sb *sb, const char *data, gc_int len) {
    if (!len) return;
    if (len < 0 || sb->len > LLONG_MAX - len) fail(0, "R004 allocation too large");
    if (sb->len + len > sb->cap) {
        gc_int cap = sb->cap ? sb->cap : 64;
        while (cap < sb->len + len) {
            if (cap > LLONG_MAX / 2) fail(0, "R004 allocation too large");
            cap *= 2;
        }
        sb->buf = scratch_realloc(sb->buf, cap);
        sb->cap = cap;
    }
    memcpy(sb->buf + sb->len, data, len);
    sb->len += len;
}
void gc_sb_append_str(gc_sb *sb, gc_str text) { gc_sb_append(sb, text.data, text.len); }
gc_str gc_sb_finish(gc_sb *sb) {
    gc_str out = arena_copy(sb->buf, sb->len);
    free(sb->buf);
    sb->buf = NULL;
    sb->len = sb->cap = 0;
    return out;
}

gc_bool gc_eq(gc_str a, gc_str b) {
    return a.len == b.len && memcmp(a.data, b.data, a.len) == 0;
}

gc_str gc_from_int(gc_int n) {
    /* Manual digits: str(int) is hot in key-building loops and
     * snprintf costs far more than the conversion itself. */
    char tmp[20];
    int len = gc_int_digits(n, tmp);
    char *buf = allocate((size_t)len);
    for (int i = 0; i < len; i++) buf[i] = tmp[len - 1 - i];
    return make_str(buf, len, 0, len); /* ASCII: cp == len */
}

gc_str gc_from_bool(gc_bool b) { return b ? gc_string("true", 4) : gc_string("false", 5); }

gc_int gc_strlen(gc_str s) { return s.cp; }

static size_t width(int tag) {
    switch (tag) {
    case GC_BOOL: return sizeof(gc_bool);
    case GC_FLOAT: return sizeof(gc_float);
    case GC_STR:
    case GC_BYTES: return sizeof(gc_str);
    case GC_ARR: return sizeof(gc_arr);
    case GC_REC:
    case GC_MAP: return sizeof(void *);
    default: return sizeof(gc_int);
    }
}

gc_arr gc_array(gc_int len, int tag) {
    if (len < 0 || (size_t)len > SIZE_MAX / width(tag))
        fail(0, "R004 array too large");
    return (gc_arr){allocate(len * width(tag)), len, 0, 0, tag, 0};
}

gc_arr gc_range(gc_int first, gc_int end, gc_int loc) {
    gc_int len = end > first ? gc_sub(end, first, loc) : 0;
    return (gc_arr){NULL, len, 0, first, GC_RANGE, 0};
}

void gc_index_fail(gc_int loc) { fail(loc, "R003 index out of bounds"); }
static void bounds(gc_arr a, gc_int i, gc_int loc) {
    if (i < 0 || i >= a.len) gc_index_fail(loc);
}

void *gc_index(gc_arr a, gc_int i, gc_int loc) {
    bounds(a, i, loc);
    return (char *)a.data + i * width(a.tag);
}

gc_int gc_index_int(gc_arr a, gc_int i, gc_int loc) {
    bounds(a, i, loc);
    return gc_get_int(a, i);
}

GW_HOT gc_int gc_sum(gc_arr a, gc_int loc) {
    gc_int total = 0;
    if (a.tag == GC_RANGE) {
        for (gc_int i = 0; i < a.len; ++i)
            if (__builtin_add_overflow(total, a.first + i, &total)) gc_overflow(loc);
    } else {
        const gc_int *v = (const gc_int *)a.data;
        for (gc_int i = 0; i < a.len; ++i)
            if (__builtin_add_overflow(total, v[i], &total)) gc_overflow(loc);
    }
    return total;
}

gc_arr gc_cumsum(gc_arr a, gc_int loc) {
    gc_arr out = gc_array(a.len, GC_INT);
    gc_int total = 0;
    for (gc_int i = 0; i < a.len; ++i) {
        total = gc_add(total, gc_get_int(a, i), loc);
        ((gc_int *)out.data)[i] = total;
    }
    return out;
}

void gc_empty(gc_int loc) { fail(loc, "R005 min/max of empty sequence"); }

gc_int gc_min_arr(gc_arr a, gc_int loc) {
    if (!a.len) gc_empty(loc);
    gc_int value = gc_get_int(a, 0);
    if (a.tag != GC_RANGE) {
        for (gc_int i = 1; i < a.len; ++i) value = gc_min(value, gc_get_int(a, i));
    }
    return value;
}

gc_int gc_max_arr(gc_arr a, gc_int loc) {
    if (!a.len) gc_empty(loc);
    if (a.tag == GC_RANGE) return gc_get_int(a, a.len - 1);
    gc_int value = gc_get_int(a, 0);
    for (gc_int i = 1; i < a.len; ++i) value = gc_max(value, gc_get_int(a, i));
    return value;
}

static void write_str(gc_str s) { fwrite(s.data, 1, s.len, stdout); }
void gc_print_int(gc_int n) { printf("%lld\n", n); }
void gc_print_bool(gc_bool b) { gc_print_str(gc_from_bool(b)); }
void gc_print_str(gc_str s) { write_str(s); putchar('\n'); }

void gc_print_arr(gc_arr a) { gc_print_str(gc_arr_str(a)); }

/* ---- v0.2 foundation ---- */
gc_arr gc_args(void) {
    gc_int n = gc_argc > 1 ? gc_argc - 1 : 0;
    gc_arr out = gc_array(n, GC_STR);
    for (gc_int i = 0; i < n; ++i)
        ((gc_str *)out.data)[i] = gc_string(gc_argv[i + 1], strlen(gc_argv[i + 1]));
    return out;
}

static gc_str gc_input_impl(void);
struct GcInputJob { gc_str result; };
static void gc_input_job(void *p) {
    ((struct GcInputJob *)p)->result = gc_input_impl();
}
gc_str gc_input(void) {
    struct GcInputJob job = {{0}};
    if (gc_blocking_run(gc_input_job, &job)) return job.result;
    return gc_input_impl();
}
static gc_str gc_input_impl(void) {
    size_t cap = 256, len = 0;
    char *buf = scratch_alloc(cap);
    int c;
    while ((c = getchar()) != EOF && c != '\n') {
        if (len + 1 >= cap) {
            if (cap > SIZE_MAX / 2) fail(0, "R004 allocation too large");
            cap *= 2;
            buf = scratch_realloc(buf, cap);
        }
        buf[len++] = (char)c;
    }
    if (len && buf[len - 1] == '\r') len--;
    gc_str out = arena_copy(buf, len);
    free(buf);
    return out;
}


/* gameGw foundation: raw terminal, single-key reads, no-newline writes.
 * term_raw(true) switches stdin to raw mode (no echo, no line buffering)
 * and restores the original mode on exit; returns false when stdin is
 * not a terminal. read_key(ms) waits up to ms for input and returns the
 * bytes read ("" on timeout/EOF); arrow keys arrive as ESC [ A/B/C/D
 * (Windows consoles need virtual-terminal input for that spelling,
 * which the platform layer enables when available). */
static gw_plat_term gc_term;
static void gc_term_restore(void) { gw_plat_term_restore(&gc_term); }
gc_bool gc_term_raw(gc_bool on) {
    int was = gc_term.raw_on;
    if (!gw_plat_term_raw(&gc_term, on != 0)) return 0;
    if (on && !was) atexit(gc_term_restore);
    return 1;
}
static gc_str gc_read_key_impl(gc_int);
struct GcReadKeyJob { gc_int timeout_ms; gc_str result; };
static void gc_read_key_job(void *p) {
    struct GcReadKeyJob *job = p;
    job->result = gc_read_key_impl(job->timeout_ms);
}
gc_str gc_read_key(gc_int timeout_ms) {
    struct GcReadKeyJob job = {timeout_ms, {0}};
    if (timeout_ms > 0 &&
        gc_blocking_run(gc_read_key_job, &job))
        return job.result;
    return gc_read_key_impl(timeout_ms);
}
static gc_str gc_read_key_impl(gc_int timeout_ms) {
    char buf[32];
    int n = gw_plat_term_read_key(buf, sizeof buf, timeout_ms);
    if (n <= 0) return gc_string("", 0);
    return arena_copy(buf, n);
}
void gc_write_str(gc_str s) {
    fwrite(s.data, 1, s.len, stdout);
    fflush(stdout);
}

/* NUL-terminated scratch copy; the caller frees it. Paths used to
 * leak one arena allocation per file/TCP call. Returns NULL when the
 * value contains an embedded NUL: a C path/host/env name would
 * silently truncate to the prefix, which must never open a different
 * file than the program named. Every caller treats NULL as failure. */
static char *path_of(gc_str s) {
    if (s.len < 0 || s.len == LLONG_MAX) fail(0, "R004 allocation too large");
    if (s.len && memchr(s.data, 0, s.len)) return NULL;
    char *buf = scratch_alloc(s.len + 1);
    memcpy(buf, s.data, s.len);
    buf[s.len] = 0;
    return buf;
}
/* A user-supplied handle must be one the runtime handed out:
 * non-negative, and on POSIX small enough for the C int fd it
 * will be cast to (tcp_close(4294967297) must not close fd 1).
 * Windows SOCKET values are pointer-sized, so only the sign
 * is checked there. */
static int valid_fd(gc_int fd) {
#if defined(_WIN32)
    return fd >= 0;
#else
    return fd >= 0 && fd <= 2147483647;
#endif
}
static int valid_port(gc_int port, int allow_zero) {
    return port >= (allow_zero ? 0 : 1) && port <= 65535;
}

char *gc_cstr_alloc(gc_str s) {
    if (s.len < 0 || s.len == LLONG_MAX) fail(0, "R004 allocation too large");
    char *buf = scratch_alloc(s.len + 1);
    memcpy(buf, s.data, s.len);
    buf[s.len] = 0;
    return buf;
}
void gc_cstr_free(char *buf) { free(buf); }
gc_str gc_from_cstr(const char *s) {
    if (!s) return gc_string("", 0);
    return arena_copy(s, (gc_int)strlen(s));
}

gc_str gc_env(gc_str name) {
    gc_sandbox_require_env();
    char *key = path_of(name);
    if (!key) return gc_string("", 0);
    const char *value = getenv(key);
    free(key);
    return value ? gc_string(value, strlen(value)) : gc_string("", 0);
}

void gc_exit(gc_int code) { exit((int)code); }
gc_int gc_now(void) { return (gc_int)time(NULL); }
void gc_sleep_ms(gc_int ms) {
    if (ms <= 0) return;
    if (gc_task_sleep_ms(ms)) return;
    gw_plat_sleep_ms_ll(ms);
}

gc_int gc_shl(gc_int a, gc_int b) {
    return (gc_int)((unsigned long long)a << (b & 63));
}
gc_int gc_shr(gc_int a, gc_int b) { return a >> (b & 63); }

gc_int gc_byte_at(gc_str s, gc_int i, gc_int loc) {
    if (i < 0 || i >= s.len) fail(loc, "R003 index out of bounds");
    return (unsigned char)s.data[i];
}

gc_str gc_append_byte(gc_str s, gc_int byte) {
    gc_int n = gc_add(s.len, 1, 0);
    if (s.cap >= n && grow_tip(s.data) == s.len) {
        char *buf = (char *)s.data;
        buf[s.len] = (char)(byte & 0xff);
        grow_set_tip(buf, n);
        return make_str(buf, n, s.cap, s.cp + ((byte & 0xc0) != 0x80));
    }
    gc_int cap = grow_cap(s.len, n);
    char *buf = grow_alloc(cap, 1, n);
    memcpy(buf, s.data, s.len);
    buf[s.len] = (char)(byte & 0xff);
    return make_str(buf, n, cap, s.cp + ((byte & 0xc0) != 0x80));
}

GW_HOT gc_arr gc_append(gc_arr a, const void *elem, int tag) {
    gc_int n = gc_add(a.len, 1, 0);
    size_t w = width(tag);
    if (a.cap >= n && grow_tip(a.data) == a.len) {
        char *dst = (char *)a.data + a.len * w;
        if (tag == GC_INT) *(gc_int *)dst = *(const gc_int *)elem;
        else if (tag == GC_STR || tag == GC_BYTES) *(gc_str *)dst = *(const gc_str *)elem;
        else if (tag == GC_FLOAT) *(gc_float *)dst = *(const gc_float *)elem;
        else memcpy(dst, elem, w);
        grow_set_tip(a.data, n);
        a.len = n;
        return a;
    }
    /* Arrays grow x16, strings x8 (grow_cap): an append loop pays
     * a fresh buffer, a copy, and page faults for every element
     * of every replaced buffer, and immutable buffers cannot be
     * realloc-moved under aliases the way a Vec can. Fewer,
     * larger jumps cut the total copied/faulted elements to
     * about len/15 on top of the final buffer; the spare
     * capacity is virtual until written, so it costs address
     * space, not RSS. */
    gc_int cap = a.len > 8 ? a.len : 8;
    while (cap < n) {
        if (cap > LLONG_MAX / 16) fail(0, "R004 allocation too large");
        cap *= 16;
    }
    /* Same builder jump as strings, sized in bytes: an array
     * that has already appended 2048 elements grows straight
     * to a 4 MiB buffer, skipping the intermediate copies and
     * page faults; past that the x16 rule bounds the waste
     * ratio as before and the spare stays virtual. */
    if (a.len >= 2048) {
        gc_int jump = (gc_int)(4 * 1024 * 1024 / w);
        if (cap < jump) cap = jump;
    }
    gc_arr out = {grow_alloc(cap, w, n), n, cap, 0, tag, a.aux};
    if (a.tag == GC_RANGE) {
        for (gc_int i = 0; i < a.len; ++i) ((gc_int *)out.data)[i] = a.first + i;
    } else if (a.len) {
        memcpy(out.data, a.data, (size_t)a.len * w);
    }
    memcpy((char *)out.data + a.len * w, elem, w);
    return out;
}

static void slice_bounds(gc_int len, gc_int start, gc_int end, gc_int loc) {
    if (start < 0 || end < start || end > len)
        fail(loc, "R003 slice out of bounds");
}

gc_str gc_slice_bytes(gc_str s, gc_int start, gc_int end, gc_int loc) {
    slice_bounds(s.len, start, end, loc);
    return gc_string(s.data + start, end - start);
}

gc_arr gc_slice_arr(gc_arr a, gc_int start, gc_int end, gc_int loc) {
    slice_bounds(a.len, start, end, loc);
    gc_arr out = gc_array(end - start, a.tag == GC_RANGE ? GC_INT : a.tag);
    out.aux = a.aux;
    for (gc_int i = start; i < end; ++i) {
        if (out.tag == GC_INT)
            ((gc_int *)out.data)[i - start] = gc_get_int(a, i);
        else
            memcpy((char *)out.data + (i - start) * width(a.tag),
                   (char *)a.data + i * width(a.tag), width(a.tag));
    }
    return out;
}

gc_int gc_parse_int(gc_str s, gc_int loc) {
    if (!s.len) fail(loc, "R008 invalid integer");
    gc_int i = 0, sign = 1, value = 0;
    if (s.data[0] == '-') { sign = -1; i = 1; }
    if (i >= s.len) fail(loc, "R008 invalid integer");
    /* Accumulate negatively: |LLONG_MIN| has no positive form, so a
     * positive accumulator would reject "-9223372036854775808". */
    for (; i < s.len; ++i) {
        if (s.data[i] < '0' || s.data[i] > '9') fail(loc, "R008 invalid integer");
        value = gc_sub(gc_mul(value, 10, loc), s.data[i] - '0', loc);
    }
    return sign < 0 ? value : gc_neg(value, loc);
}

gc_str gc_hex(gc_str s) {
    static const char digits[] = "0123456789abcdef";
    if (s.len > (LLONG_MAX - 1) / 2) fail(0, "R004 allocation too large");
    char *buf = allocate(s.len * 2 + 1);
    for (gc_int i = 0; i < s.len; ++i) {
        buf[2 * i] = digits[((unsigned char)s.data[i]) >> 4];
        buf[2 * i + 1] = digits[((unsigned char)s.data[i]) & 15];
    }
    return gc_string(buf, s.len * 2);
}

static int hex_digit(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

gc_str gc_unhex(gc_str s, gc_int loc) {
    if (s.len % 2) fail(loc, "R008 invalid hex");
    char *buf = allocate(s.len / 2 + 1);
    for (gc_int i = 0; i < s.len; i += 2) {
        int hi = hex_digit(s.data[i]), lo = hex_digit(s.data[i + 1]);
        if (hi < 0 || lo < 0) fail(loc, "R008 invalid hex");
        buf[i / 2] = (char)(hi * 16 + lo);
    }
    return gc_string(buf, s.len / 2);
}

gc_bool gc_contains(gc_str s, gc_str part) { return gc_index_of(s, part) >= 0; }
gc_bool gc_starts_with(gc_str s, gc_str part) {
    return part.len <= s.len && memcmp(s.data, part.data, part.len) == 0;
}
gc_bool gc_ends_with(gc_str s, gc_str part) {
    return part.len <= s.len &&
           memcmp(s.data + s.len - part.len, part.data, part.len) == 0;
}
/* index_of/substr count codepoints, like len(str) and s[a:b]:
 * STDLIB promises code-point indexes, so substr(s, 0, len(s)) == s
 * and substr(s, index_of(s, p), index_of(s, p) + len(p)) == p even
 * for non-ASCII text. The byte search itself is unchanged (memchr
 * candidates instead of a memcmp at every offset); only the index
 * reported / accepted is converted. ASCII text (cp == len) needs no
 * conversion at all, which keeps every internal ASCII caller --
 * URL/HTTP/JSON parsing in the embedded stdlib -- byte-identical. */
GW_HOT gc_int gc_index_of(gc_str s, gc_str part) {
    if (!part.len) return 0;
    if (part.len > s.len) return -1;
    gc_int last = s.len - part.len;
    gc_int i = 0;
    while (i <= last) {
        const char *hit =
            memchr(s.data + i, (unsigned char)part.data[0],
                   (size_t)(last - i + 1));
        if (!hit) return -1;
        i = (gc_int)(hit - s.data);
        if (part.len == 1 ||
            memcmp(s.data + i + 1, part.data + 1,
                   (size_t)(part.len - 1)) == 0)
            return s.cp == s.len ? i : count_cp(s.data, i);
        ++i;
    }
    return -1;
}
GW_HOT gc_str gc_substr(gc_str s, gc_int start, gc_int end, gc_int loc) {
    if (start < 0 || end < start || end > s.cp)
        fail(loc, "R003 slice out of bounds");
    if (start == end) return gc_string("", 0);
    if (s.cp == s.len)
        return make_str(s.data + start, end - start, 0, end - start);
    gc_int cp = 0, from = s.len, to = s.len;
    for (gc_int i = 0; i <= s.len; ++i) {
        if (i == s.len || (s.data[i] & 0xc0) != 0x80) {
            if (cp == start) from = i;
            if (cp == end) { to = i; break; }
            ++cp;
        }
    }
    return make_str(s.data + from, to - from, 0, end - start);
}

static gc_str gc_read_file_impl(gc_str, gc_int);
struct GcReadFileJob { gc_str path; gc_int loc; gc_str result; };
static void gc_read_file_job(void *p) {
    struct GcReadFileJob *job = p;
    job->result = gc_read_file_impl(job->path, job->loc);
}
gc_str gc_read_file(gc_str path, gc_int loc) {
    struct GcReadFileJob job = {path, loc, {0}};
    if (gc_blocking_run(gc_read_file_job, &job))
        return job.result;
    return gc_read_file_impl(path, loc);
}
static gc_str gc_read_file_impl(gc_str path, gc_int loc) {
    gc_sandbox_require_fs();
    char *name = path_of(path);
    gc_sandbox_require_fs_path(name);
    FILE *f = name ? fopen(name, "rb") : NULL;
    free(name);
    if (!f) fail(loc, "R007 cannot read file");
    size_t cap = 65536, len = 0;
    char *buf = scratch_alloc(cap);
    for (;;) {
        if (len == cap) {
            if (cap > SIZE_MAX / 2) fail(0, "R004 allocation too large");
            cap *= 2;
            buf = scratch_realloc(buf, cap);
        }
        size_t got = fread(buf + len, 1, cap - len, f);
        len += got;
        if (got == 0) break;
    }
    fclose(f);
    gc_str out = arena_copy(buf, len);
    free(buf);
    return out;
}

static gc_bool gc_write_file_impl(gc_str, gc_str, gc_int);
struct GcWriteFileJob { gc_str path, data; gc_int append;
                        gc_bool result; };
static void gc_write_file_job(void *p) {
    struct GcWriteFileJob *job = p;
    job->result = gc_write_file_impl(job->path, job->data,
                                     job->append);
}
gc_bool gc_write_file(gc_str path, gc_str data, gc_int append) {
    struct GcWriteFileJob job = {path, data, append, 0};
    if (gc_blocking_run(gc_write_file_job, &job))
        return job.result;
    return gc_write_file_impl(path, data, append);
}
static gc_bool gc_write_file_impl(gc_str path, gc_str data, gc_int append) {
    gc_sandbox_require_fs();
    char *name = path_of(path);
    gc_sandbox_require_fs_path(name);
    FILE *f = name ? fopen(name, append ? "ab" : "wb") : NULL;
    free(name);
    if (!f) return 0;
    gc_bool ok = fwrite(data.data, 1, data.len, f) == (size_t)data.len;
    return fclose(f) == 0 && ok;
}

gc_bool gc_exists(gc_str path) {
    char *name = path_of(path);
    gc_sandbox_require_fs_path(name);
    gc_bool ok = name && gw_plat_file_exists(name);
    free(name);
    return ok;
}

gc_str gc_rand_bytes(gc_int n, gc_int loc) {
    if (n < 0) fail(loc, "R008 negative length");
    if (n == LLONG_MAX) fail(0, "R004 allocation too large");
    char *buf = allocate(n + 1);
    if (gw_plat_random_bytes(buf, (size_t)n) != 0)
        fail(loc, "R007 cannot read secure random source");
    return gc_string(buf, n);
}

void gc_print_bytes(gc_str s) { gc_print_str(gc_hex(s)); }

/* TCP: handles are platform sockets as integers, -1 on error. */
static gc_int gc_tcp_connect_impl(gc_str, gc_int);
struct GcTcpConnectJob { gc_str host; gc_int port, result; };
static void gc_tcp_connect_job(void *p) {
    struct GcTcpConnectJob *job = p;
    job->result = gc_tcp_connect_impl(job->host, job->port);
}
gc_int gc_tcp_connect(gc_str host, gc_int port) {
    struct GcTcpConnectJob job = {host, port, -1};
    if (gc_blocking_run(gc_tcp_connect_job, &job))
        return job.result;
    return gc_tcp_connect_impl(host, port);
}
static gc_int gc_tcp_connect_impl(gc_str host, gc_int port) {
    gc_sandbox_require_net();
    if (!valid_port(port, 0)) return -1;
    char *name = path_of(host);
    gc_sandbox_require_net_endpoint(name, port);
    if (!name) return -1;
    gw_plat_socket fd = gw_plat_tcp_connect(name, (int)port, -1, -1);
    free(name);
    return gc_sandbox_register_fd((gc_int)fd);
}

gc_int gc_tcp_listen(gc_int port) {
    gc_sandbox_require_net();
    if (!valid_port(port, 1)) return -1;
    gc_sandbox_require_net_listen(port);
    gw_plat_socket fd =
        gw_plat_socket_create(AF_INET, SOCK_STREAM, 0);
    if (fd == GW_PLAT_INVALID_SOCKET) return -1;
    gw_plat_socket_no_sigpipe(fd);
    gw_plat_socket_set_reuseaddr(fd);
    if (gw_plat_socket_bind_any(fd, (int)port) != 0 ||
        gw_plat_socket_listen(fd, 4096) != 0) {
        gw_plat_socket_close(fd);
        return -1;
    }
    return gc_sandbox_register_fd((gc_int)fd);
}

static gc_int gc_tcp_accept_impl(gc_int);
struct GcTcpAcceptJob { gc_int fd, result; };
static void gc_tcp_accept_job(void *p) {
    struct GcTcpAcceptJob *job = p;
    job->result = gc_tcp_accept_impl(job->fd);
}
gc_int gc_tcp_accept(gc_int fd) {
    gc_sandbox_require_net_fd(fd);
    struct GcTcpAcceptJob job = {fd, -1};
    if (gc_blocking_run(gc_tcp_accept_job, &job))
        return job.result;
    return gc_tcp_accept_impl(fd);
}
static gc_int gc_tcp_accept_impl(gc_int fd) {
    gc_sandbox_require_net_fd(fd);
    if (!valid_fd(fd)) return -1;
    gw_plat_socket client = gw_plat_socket_accept((gw_plat_socket)fd);
    if (client != GW_PLAT_INVALID_SOCKET)
        gw_plat_socket_no_sigpipe(client);
    return gc_sandbox_register_fd((gc_int)client);
}

static gc_int gc_tcp_send_impl(gc_int, gc_str);
struct GcTcpSendJob { gc_int fd; gc_str data; gc_int result; };
static void gc_tcp_send_job(void *p) {
    struct GcTcpSendJob *job = p;
    job->result = gc_tcp_send_impl(job->fd, job->data);
}
gc_int gc_tcp_send(gc_int fd, gc_str data) {
    gc_sandbox_require_net_fd(fd);
    struct GcTcpSendJob job = {fd, data, -1};
    if (gc_blocking_run(gc_tcp_send_job, &job))
        return job.result;
    return gc_tcp_send_impl(fd, data);
}
static gc_int gc_tcp_send_impl(gc_int fd, gc_str data) {
    gc_sandbox_require_net_fd(fd);
    if (!valid_fd(fd)) return -1;
    gc_int done = 0;
    while (done < data.len) {
        gw_plat_ssize sent = gw_plat_socket_send(
            (gw_plat_socket)fd, data.data + done,
            (size_t)(data.len - done));
        if (sent < 0 &&
            gw_plat_socket_error_interrupt(gw_plat_socket_error()))
            continue;
        if (sent <= 0) return -1;
        done += sent;
    }
    return done;
}

/* Receive into scratch, keep only the exact bytes received in the
 * arena: a client loop polling with a 64 KiB buffer used to retain
 * 64 KiB of arena per packet, however small the packet was. */
static gc_str recv_exact(gc_int fd, gc_int max) {
    if (!valid_fd(fd)) return gc_string("", 0);
    if (max > 67108864) max = 67108864;
    char *buf = scratch_alloc(max);
    gw_plat_ssize got;
    do {
        got = gw_plat_socket_recv((gw_plat_socket)fd, buf,
                                  (size_t)max);
    } while (got < 0 &&
             gw_plat_socket_error_interrupt(gw_plat_socket_error()));
    if (got <= 0) {
        free(buf);
        return gc_string("", 0);
    }
    gc_str out = arena_copy(buf, got);
    free(buf);
    return out;
}

static gc_str gc_tcp_recv_impl(gc_int, gc_int);
struct GcTcpRecvJob { gc_int fd, max; gc_str result; };
static void gc_tcp_recv_job(void *p) {
    struct GcTcpRecvJob *job = p;
    job->result = gc_tcp_recv_impl(job->fd, job->max);
}
gc_str gc_tcp_recv(gc_int fd, gc_int max) {
    gc_sandbox_require_net_fd(fd);
    struct GcTcpRecvJob job = {fd, max, {0}};
    if (gc_blocking_run(gc_tcp_recv_job, &job))
        return job.result;
    return gc_tcp_recv_impl(fd, max);
}
static gc_str gc_tcp_recv_impl(gc_int fd, gc_int max) {
    gc_sandbox_require_net_fd(fd);
    if (max <= 0) return gc_string("", 0);
    return recv_exact(fd, max);
}

void gc_tcp_close(gc_int fd) {
    /* Sandboxed: only a registered fd is closed; closing
     * a forged or stale handle is a silent no-op. */
    if (valid_fd(fd) && gc_sandbox_close_fd(fd))
        gw_plat_socket_close((gw_plat_socket)fd);
}

/* ---- crypto primitives (SHA-2, HMAC, HKDF, AES-GCM/CBC, X25519) ---- */
typedef unsigned int u32;
typedef unsigned long long u64;
#define ROR32(x,n) (((x)>>(n))|((x)<<(32-(n))))
#define ROR64(x,n) (((x)>>(n))|((x)<<(64-(n))))

static void sha256_raw(const unsigned char *data, size_t len, unsigned char out[32]) {
    static const u32 K[64] = {0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,0xe49b69c1,0xefbe4786,0xfc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x6ca6351,0x14292967,0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2};
    u32 h[8] = {0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19};
    if (len > SIZE_MAX - 72) fail(0, "R004 allocation too large");
    size_t total = ((len + 9 + 63) / 64) * 64;
    unsigned char *msg = scratch_alloc(total);
    memcpy(msg, data, len);
    msg[len] = 0x80;
    memset(msg + len + 1, 0, total - len - 1);
    u64 bits = (u64)len * 8;
    for (int i = 0; i < 8; ++i) msg[total - 1 - i] = bits >> (8 * i);
    for (size_t off = 0; off < total; off += 64) {
        u32 w[64];
        for (int i = 0; i < 16; ++i)
            w[i] = (u32)msg[off+4*i]<<24 | (u32)msg[off+4*i+1]<<16 |
                   (u32)msg[off+4*i+2]<<8 | msg[off+4*i+3];
        for (int i = 16; i < 64; ++i) {
            u32 s0 = ROR32(w[i-15],7) ^ ROR32(w[i-15],18) ^ (w[i-15]>>3);
            u32 s1 = ROR32(w[i-2],17) ^ ROR32(w[i-2],19) ^ (w[i-2]>>10);
            w[i] = w[i-16] + s0 + w[i-7] + s1;
        }
        u32 a=h[0],b=h[1],c=h[2],d=h[3],e=h[4],f=h[5],g=h[6],hh=h[7];
        for (int i = 0; i < 64; ++i) {
            u32 S1 = ROR32(e,6) ^ ROR32(e,11) ^ ROR32(e,25);
            u32 ch = (e & f) ^ (~e & g);
            u32 t1 = hh + S1 + ch + K[i] + w[i];
            u32 S0 = ROR32(a,2) ^ ROR32(a,13) ^ ROR32(a,22);
            u32 maj = (a & b) ^ (a & c) ^ (b & c);
            u32 t2 = S0 + maj;
            hh=g; g=f; f=e; e=d+t1; d=c; c=b; b=a; a=t1+t2;
        }
        h[0]+=a;h[1]+=b;h[2]+=c;h[3]+=d;h[4]+=e;h[5]+=f;h[6]+=g;h[7]+=hh;
    }
    for (int i = 0; i < 8; ++i)
        for (int j = 0; j < 4; ++j) out[4*i+j] = h[i] >> (24 - 8*j);
    free(msg);
}

static void sha512_raw(const unsigned char *data, size_t len, unsigned char out[64]) {
    static const u64 K[80] = {0x428a2f98d728ae22ULL,0x7137449123ef65cdULL,0xb5c0fbcfec4d3b2fULL,0xe9b5dba58189dbbcULL,0x3956c25bf348b538ULL,0x59f111f1b605d019ULL,0x923f82a4af194f9bULL,0xab1c5ed5da6d8118ULL,0xd807aa98a3030242ULL,0x12835b0145706fbeULL,0x243185be4ee4b28cULL,0x550c7dc3d5ffb4e2ULL,0x72be5d74f27b896fULL,0x80deb1fe3b1696b1ULL,0x9bdc06a725c71235ULL,0xc19bf174cf692694ULL,0xe49b69c19ef14ad2ULL,0xefbe4786384f25e3ULL,0xfc19dc68b8cd5b5ULL,0x240ca1cc77ac9c65ULL,0x2de92c6f592b0275ULL,0x4a7484aa6ea6e483ULL,0x5cb0a9dcbd41fbd4ULL,0x76f988da831153b5ULL,0x983e5152ee66dfabULL,0xa831c66d2db43210ULL,0xb00327c898fb213fULL,0xbf597fc7beef0ee4ULL,0xc6e00bf33da88fc2ULL,0xd5a79147930aa725ULL,0x6ca6351e003826fULL,0x142929670a0e6e70ULL,0x27b70a8546d22ffcULL,0x2e1b21385c26c926ULL,0x4d2c6dfc5ac42aedULL,0x53380d139d95b3dfULL,0x650a73548baf63deULL,0x766a0abb3c77b2a8ULL,0x81c2c92e47edaee6ULL,0x92722c851482353bULL,0xa2bfe8a14cf10364ULL,0xa81a664bbc423001ULL,0xc24b8b70d0f89791ULL,0xc76c51a30654be30ULL,0xd192e819d6ef5218ULL,0xd69906245565a910ULL,0xf40e35855771202aULL,0x106aa07032bbd1b8ULL,0x19a4c116b8d2d0c8ULL,0x1e376c085141ab53ULL,0x2748774cdf8eeb99ULL,0x34b0bcb5e19b48a8ULL,0x391c0cb3c5c95a63ULL,0x4ed8aa4ae3418acbULL,0x5b9cca4f7763e373ULL,0x682e6ff3d6b2b8a3ULL,0x748f82ee5defb2fcULL,0x78a5636f43172f60ULL,0x84c87814a1f0ab72ULL,0x8cc702081a6439ecULL,0x90befffa23631e28ULL,0xa4506cebde82bde9ULL,0xbef9a3f7b2c67915ULL,0xc67178f2e372532bULL,0xca273eceea26619cULL,0xd186b8c721c0c207ULL,0xeada7dd6cde0eb1eULL,0xf57d4f7fee6ed178ULL,0x6f067aa72176fbaULL,0xa637dc5a2c898a6ULL,0x113f9804bef90daeULL,0x1b710b35131c471bULL,0x28db77f523047d84ULL,0x32caab7b40c72493ULL,0x3c9ebe0a15c9bebcULL,0x431d67c49c100d4cULL,0x4cc5d4becb3e42b6ULL,0x597f299cfc657e2aULL,0x5fcb6fab3ad6faecULL,0x6c44198c4a475817ULL};
    u64 h[8] = {0x6a09e667f3bcc908ULL,0xbb67ae8584caa73bULL,0x3c6ef372fe94f82bULL,0xa54ff53a5f1d36f1ULL,0x510e527fade682d1ULL,0x9b05688c2b3e6c1fULL,0x1f83d9abfb41bd6bULL,0x5be0cd19137e2179ULL};
    if (len > SIZE_MAX - 144) fail(0, "R004 allocation too large");
    size_t total = ((len + 17 + 127) / 128) * 128;
    unsigned char *msg = scratch_alloc(total);
    memcpy(msg, data, len);
    msg[len] = 0x80;
    memset(msg + len + 1, 0, total - len - 1);
    u64 bits = (u64)len * 8;
    for (int i = 0; i < 8; ++i) msg[total - 1 - i] = bits >> (8 * i);
    for (size_t off = 0; off < total; off += 128) {
        u64 w[80];
        for (int i = 0; i < 16; ++i) {
            w[i] = 0;
            for (int j = 0; j < 8; ++j) w[i] = (w[i] << 8) | msg[off+8*i+j];
        }
        for (int i = 16; i < 80; ++i) {
            u64 s0 = ROR64(w[i-15],1) ^ ROR64(w[i-15],8) ^ (w[i-15]>>7);
            u64 s1 = ROR64(w[i-2],19) ^ ROR64(w[i-2],61) ^ (w[i-2]>>6);
            w[i] = w[i-16] + s0 + w[i-7] + s1;
        }
        u64 a=h[0],b=h[1],c=h[2],d=h[3],e=h[4],f=h[5],g=h[6],hh=h[7];
        for (int i = 0; i < 80; ++i) {
            u64 S1 = ROR64(e,14) ^ ROR64(e,18) ^ ROR64(e,41);
            u64 ch = (e & f) ^ (~e & g);
            u64 t1 = hh + S1 + ch + K[i] + w[i];
            u64 S0 = ROR64(a,28) ^ ROR64(a,34) ^ ROR64(a,39);
            u64 maj = (a & b) ^ (a & c) ^ (b & c);
            u64 t2 = S0 + maj;
            hh=g; g=f; f=e; e=d+t1; d=c; c=b; b=a; a=t1+t2;
        }
        h[0]+=a;h[1]+=b;h[2]+=c;h[3]+=d;h[4]+=e;h[5]+=f;h[6]+=g;h[7]+=hh;
    }
    for (int i = 0; i < 8; ++i)
        for (int j = 0; j < 8; ++j) out[8*i+j] = h[i] >> (56 - 8*j);
    free(msg);
}

gc_str gc_sha256(gc_str s) {
    unsigned char *out = allocate(32);
    sha256_raw((const unsigned char *)s.data, s.len, out);
    return gc_string((char *)out, 32);
}
gc_str gc_sha512(gc_str s) {
    unsigned char *out = allocate(64);
    sha512_raw((const unsigned char *)s.data, s.len, out);
    return gc_string((char *)out, 64);
}

static void hmac256(const unsigned char *key, size_t klen,
                    const unsigned char *data, size_t len, unsigned char out[32]) {
    unsigned char k[64] = {0};
    if (klen > 64) sha256_raw(key, klen, k);
    else memcpy(k, key, klen);
    if (len > SIZE_MAX - 64) fail(0, "R004 allocation too large");
    unsigned char *inner = scratch_alloc(64 + len);
    for (int i = 0; i < 64; ++i) inner[i] = k[i] ^ 0x36;
    memcpy(inner + 64, data, len);
    unsigned char digest[32];
    sha256_raw(inner, 64 + len, digest);
    free(inner);
    unsigned char outer[96];
    for (int i = 0; i < 64; ++i) outer[i] = k[i] ^ 0x5c;
    memcpy(outer + 64, digest, 32);
    sha256_raw(outer, 96, out);
}

gc_str gc_hmac_sha256(gc_str key, gc_str data) {
    unsigned char *out = allocate(32);
    hmac256((const unsigned char *)key.data, key.len,
            (const unsigned char *)data.data, data.len, out);
    return gc_string((char *)out, 32);
}

gc_str gc_hkdf_sha256(gc_str ikm, gc_str salt, gc_str info, gc_int n, gc_int loc) {
    if (n < 0 || n > 255 * 32) fail(loc, "R009 hkdf length");
    unsigned char zeros[32] = {0};
    unsigned char prk[32];
    if (salt.len)
        hmac256((const unsigned char *)salt.data, salt.len,
                (const unsigned char *)ikm.data, ikm.len, prk);
    else
        hmac256(zeros, 32, (const unsigned char *)ikm.data, ikm.len, prk);
    unsigned char *out = allocate(n + 1);
    unsigned char t[32];
    size_t done = 0;
    for (int counter = 1; done < (size_t)n; ++counter) {
        size_t prev = counter == 1 ? 0 : 32;
        if (info.len < 0 || (size_t)info.len > SIZE_MAX - prev - 1) fail(0, "R004 allocation too large");
        unsigned char *msg = scratch_alloc(prev + info.len + 1);
        memcpy(msg, t, prev);
        memcpy(msg + prev, info.data, info.len);
        msg[prev + info.len] = (unsigned char)counter;
        hmac256(prk, 32, msg, prev + info.len + 1, t);
        free(msg);
        size_t take = n - done > 32 ? 32 : n - done;
        memcpy(out + done, t, take);
        done += take;
    }
    return gc_string((char *)out, n);
}

/* AES (encrypt direction for GCM, both for CBC). S-box generated. */
static unsigned char aes_sbox[256], aes_inv_sbox[256];
static gw_plat_once aes_once = GW_PLAT_ONCE_INIT;
static unsigned char gf_mul(unsigned char a, unsigned char b) {
    unsigned char r = 0;
    while (b) {
        if (b & 1) r ^= a;
        a = (a << 1) ^ ((a & 0x80) ? 0x1b : 0);
        b >>= 1;
    }
    return r;
}
static void aes_init_tables(void) {
    for (int i = 0; i < 256; ++i) {
        unsigned char inv = 0;
        if (i) {
            unsigned char x = i, y = 1;
            for (int e = 254; e; e >>= 1) {
                if (e & 1) y = gf_mul(y, x);
                x = gf_mul(x, x);
            }
            inv = y;
        }
        unsigned char s = inv ^ ((inv << 1) | (inv >> 7)) ^ ((inv << 2) | (inv >> 6)) ^
                          ((inv << 3) | (inv >> 5)) ^ ((inv << 4) | (inv >> 4)) ^ 0x63;
        aes_sbox[i] = s;
        aes_inv_sbox[s] = i;
    }
}
/* Once-call, not a ready flag: the flag was set before the
 * tables were filled, so a second worker encrypting for the first
 * time could read a half-built S-box and produce wrong ciphertext. */
static void aes_init(void) { gw_plat_once_call(&aes_once, aes_init_tables); }
typedef struct { unsigned char rk[240]; int rounds; } AesKey;
static void aes_expand(const unsigned char *key, size_t klen, AesKey *ak) {
    aes_init();
    int nk = klen / 4;
    ak->rounds = nk + 6;
    memcpy(ak->rk, key, klen);
    unsigned char rcon = 1;
    for (int i = nk; i < 4 * (ak->rounds + 1); ++i) {
        unsigned char t[4];
        memcpy(t, ak->rk + 4 * (i - 1), 4);
        if (i % nk == 0) {
            unsigned char tmp = t[0];
            t[0] = aes_sbox[t[1]] ^ rcon;
            t[1] = aes_sbox[t[2]];
            t[2] = aes_sbox[t[3]];
            t[3] = aes_sbox[tmp];
            rcon = gf_mul(rcon, 2);
        } else if (nk > 6 && i % nk == 4) {
            for (int j = 0; j < 4; ++j) t[j] = aes_sbox[t[j]];
        }
        for (int j = 0; j < 4; ++j)
            ak->rk[4*i+j] = ak->rk[4*(i-nk)+j] ^ t[j];
    }
}
static void aes_block(const AesKey *ak, const unsigned char in[16],
                      unsigned char out[16], int decrypt) {
    unsigned char s[16];
    memcpy(s, in, 16);
    for (int round = 0; round <= ak->rounds; ++round) {
        int r = decrypt ? ak->rounds - round : round;
        for (int i = 0; i < 16; ++i) s[i] ^= ak->rk[16 * r + i];
        if (round == ak->rounds) break;
        unsigned char t[16];
        if (!decrypt) {
            for (int i = 0; i < 16; ++i) t[i] = aes_sbox[s[i]];
            for (int row = 0; row < 4; ++row)
                for (int col = 0; col < 4; ++col)
                    s[4*col+row] = t[4*((col+row)%4)+row];
            if (round + 1 < ak->rounds + 1 && round != ak->rounds - 1 + 1) {}
            if (r != ak->rounds - 1) {
                for (int col = 0; col < 4; ++col) {
                    unsigned char *x = s + 4 * col;
                    unsigned char a0=x[0],a1=x[1],a2=x[2],a3=x[3];
                    x[0] = gf_mul(a0,2) ^ gf_mul(a1,3) ^ a2 ^ a3;
                    x[1] = a0 ^ gf_mul(a1,2) ^ gf_mul(a2,3) ^ a3;
                    x[2] = a0 ^ a1 ^ gf_mul(a2,2) ^ gf_mul(a3,3);
                    x[3] = gf_mul(a0,3) ^ a1 ^ a2 ^ gf_mul(a3,2);
                }
            }
        } else {
            for (int row = 0; row < 4; ++row)
                for (int col = 0; col < 4; ++col)
                    t[4*col+row] = s[4*((col+4-row)%4)+row];
            for (int i = 0; i < 16; ++i) s[i] = aes_inv_sbox[t[i]];
            if (r != 1) {
                /* inverse mix columns applied after next round key in
                   the standard equivalent form is folded here by
                   applying it now except before the final round key;
                   handled by caller order below */
            }
            if (round + 1 < ak->rounds) {
                /* AddRoundKey for next round happens at loop top;
                   inverse MixColumns must run after it, so stash by
                   transforming rk effect: instead run inv-mix now on
                   s ^ next_rk then xor next_rk back. */
                int nr = ak->rounds - (round + 1);
                for (int i = 0; i < 16; ++i) s[i] ^= ak->rk[16 * nr + i];
                for (int col = 0; col < 4; ++col) {
                    unsigned char *x = s + 4 * col;
                    unsigned char a0=x[0],a1=x[1],a2=x[2],a3=x[3];
                    x[0] = gf_mul(a0,14) ^ gf_mul(a1,11) ^ gf_mul(a2,13) ^ gf_mul(a3,9);
                    x[1] = gf_mul(a0,9) ^ gf_mul(a1,14) ^ gf_mul(a2,11) ^ gf_mul(a3,13);
                    x[2] = gf_mul(a0,13) ^ gf_mul(a1,9) ^ gf_mul(a2,14) ^ gf_mul(a3,11);
                    x[3] = gf_mul(a0,11) ^ gf_mul(a1,13) ^ gf_mul(a2,9) ^ gf_mul(a3,14);
                }
                for (int i = 0; i < 16; ++i) s[i] ^= ak->rk[16 * nr + i];
            }
        }
    }
    memcpy(out, s, 16);
}

static void ghash_mul(unsigned char x[16], const unsigned char h[16]) {
    unsigned char z[16] = {0}, v[16];
    memcpy(v, h, 16);
    for (int i = 0; i < 128; ++i) {
        if ((x[i / 8] >> (7 - i % 8)) & 1)
            for (int j = 0; j < 16; ++j) z[j] ^= v[j];
        int lsb = v[15] & 1;
        for (int j = 15; j > 0; --j) v[j] = (v[j] >> 1) | (v[j-1] << 7);
        v[0] >>= 1;
        if (lsb) v[0] ^= 0xe1;
    }
    memcpy(x, z, 16);
}

static void gcm_crypt(const AesKey *ak, const unsigned char nonce[12],
                      const unsigned char *in, size_t len, unsigned char *out) {
    unsigned char counter[16] = {0};
    memcpy(counter, nonce, 12);
    counter[15] = 1;
    for (size_t off = 0; off < len; off += 16) {
        for (int i = 15; i >= 12; --i) if (++counter[i]) break;
        unsigned char stream[16];
        aes_block(ak, counter, stream, 0);
        size_t take = len - off > 16 ? 16 : len - off;
        for (size_t i = 0; i < take; ++i) out[off+i] = in[off+i] ^ stream[i];
    }
}

static void gcm_tag(const AesKey *ak, const unsigned char nonce[12],
                    const unsigned char *aad, size_t aad_len,
                    const unsigned char *cipher, size_t len,
                    unsigned char tag[16]) {
    unsigned char h[16] = {0};
    aes_block(ak, h, h, 0);
    unsigned char y[16] = {0};
    const unsigned char *parts[2] = {aad, cipher};
    size_t lens[2] = {aad_len, len};
    for (int p = 0; p < 2; ++p) {
        for (size_t off = 0; off < lens[p]; off += 16) {
            size_t take = lens[p] - off > 16 ? 16 : lens[p] - off;
            for (size_t i = 0; i < take; ++i) y[i] ^= parts[p][off+i];
            ghash_mul(y, h);
        }
    }
    u64 aad_bits = (u64)aad_len * 8, cipher_bits = (u64)len * 8;
    for (int i = 0; i < 8; ++i) {
        y[i] ^= aad_bits >> (56 - 8*i);
        y[8+i] ^= cipher_bits >> (56 - 8*i);
    }
    ghash_mul(y, h);
    unsigned char counter[16] = {0}, mask[16];
    memcpy(counter, nonce, 12);
    counter[15] = 1;
    aes_block(ak, counter, mask, 0);
    for (int i = 0; i < 16; ++i) tag[i] = y[i] ^ mask[i];
}

static AesKey aes_key_checked(gc_str key, gc_int loc) {
    if (key.len != 16 && key.len != 24 && key.len != 32)
        fail(loc, "R009 aes key must be 16, 24 or 32 bytes");
    AesKey ak;
    aes_expand((const unsigned char *)key.data, key.len, &ak);
    return ak;
}

gc_str gc_aes_gcm_encrypt(gc_str key, gc_str nonce, gc_str plain, gc_str aad, gc_int loc) {
    if (nonce.len != 12) fail(loc, "R009 gcm nonce must be 12 bytes");
    AesKey ak = aes_key_checked(key, loc);
    if (plain.len > LLONG_MAX - 16) fail(0, "R004 allocation too large");
    unsigned char *out = allocate(plain.len + 16);
    gcm_crypt(&ak, (const unsigned char *)nonce.data,
              (const unsigned char *)plain.data, plain.len, out);
    gcm_tag(&ak, (const unsigned char *)nonce.data,
            (const unsigned char *)aad.data, aad.len, out, plain.len,
            out + plain.len);
    return gc_string((char *)out, plain.len + 16);
}

static const char *gcm_decrypt_core(gc_str key, gc_str nonce, gc_str cipher,
                                    gc_str aad, gc_str *out) {
    if (nonce.len != 12) return "R009 gcm nonce must be 12 bytes";
    if (cipher.len < 16) return "R009 gcm ciphertext too short";
    if (key.len != 16 && key.len != 24 && key.len != 32)
        return "R009 aes key must be 16, 24 or 32 bytes";
    AesKey ak;
    aes_expand((const unsigned char *)key.data, key.len, &ak);
    size_t len = cipher.len - 16;
    unsigned char tag[16];
    gcm_tag(&ak, (const unsigned char *)nonce.data,
            (const unsigned char *)aad.data, aad.len,
            (const unsigned char *)cipher.data, len, tag);
    unsigned char diff = 0;
    for (int i = 0; i < 16; ++i) diff |= tag[i] ^ (unsigned char)cipher.data[len+i];
    if (diff) return "R009 gcm authentication failed";
    unsigned char *plain = allocate(len + 1);
    gcm_crypt(&ak, (const unsigned char *)nonce.data,
              (const unsigned char *)cipher.data, len, plain);
    *out = gc_string((char *)plain, len);
    return NULL;
}

gc_str gc_aes_gcm_decrypt(gc_str key, gc_str nonce, gc_str cipher, gc_str aad, gc_int loc) {
    gc_str out;
    const char *error = gcm_decrypt_core(key, nonce, cipher, aad, &out);
    if (error) fail(loc, error);
    return out;
}

gc_arr gc_aes_gcm_decrypt_try(gc_str key, gc_str nonce, gc_str cipher, gc_str aad) {
    gc_str out;
    if (gcm_decrypt_core(key, nonce, cipher, aad, &out))
        return gc_array(0, GC_BYTES);
    gc_arr result = gc_array(1, GC_BYTES);
    ((gc_str *)result.data)[0] = out;
    return result;
}

gc_str gc_aes_cbc_encrypt(gc_str key, gc_str iv, gc_str plain, gc_int loc) {
    if (iv.len != 16) fail(loc, "R009 cbc iv must be 16 bytes");
    AesKey ak = aes_key_checked(key, loc);
    if ((size_t)plain.len > SIZE_MAX - 16) fail(0, "R004 allocation too large");
    size_t padded = ((size_t)plain.len / 16 + 1) * 16;
    unsigned char *out = allocate(padded);
    unsigned char prev[16];
    memcpy(prev, iv.data, 16);
    for (size_t off = 0; off < padded; off += 16) {
        unsigned char block[16];
        for (int i = 0; i < 16; ++i) {
            unsigned char byte = off + i < (size_t)plain.len
                ? (unsigned char)plain.data[off+i]
                : (unsigned char)(padded - plain.len);
            block[i] = byte ^ prev[i];
        }
        aes_block(&ak, block, out + off, 0);
        memcpy(prev, out + off, 16);
    }
    return gc_string((char *)out, padded);
}

static const char *cbc_decrypt_core(gc_str key, gc_str iv, gc_str cipher,
                                    gc_str *result) {
    if (iv.len != 16) return "R009 cbc iv must be 16 bytes";
    if (!cipher.len || cipher.len % 16) return "R009 cbc ciphertext length";
    if (key.len != 16 && key.len != 24 && key.len != 32)
        return "R009 aes key must be 16, 24 or 32 bytes";
    AesKey ak;
    aes_expand((const unsigned char *)key.data, key.len, &ak);
    unsigned char *out = scratch_alloc(cipher.len);
    unsigned char prev[16];
    memcpy(prev, iv.data, 16);
    for (size_t off = 0; off < (size_t)cipher.len; off += 16) {
        unsigned char block[16];
        aes_block(&ak, (const unsigned char *)cipher.data + off, block, 1);
        for (int i = 0; i < 16; ++i) out[off+i] = block[i] ^ prev[i];
        memcpy(prev, cipher.data + off, 16);
    }
    unsigned char pad = out[cipher.len - 1];
    if (pad < 1 || pad > 16) { free(out); return "R009 cbc padding"; }
    for (int i = 0; i < pad; ++i)
        if (out[cipher.len - 1 - i] != pad) { free(out); return "R009 cbc padding"; }
    *result = arena_copy((char *)out, cipher.len - pad);
    free(out);
    return NULL;
}

gc_str gc_aes_cbc_decrypt(gc_str key, gc_str iv, gc_str cipher, gc_int loc) {
    gc_str out;
    const char *error = cbc_decrypt_core(key, iv, cipher, &out);
    if (error) fail(loc, error);
    return out;
}

gc_arr gc_aes_cbc_decrypt_try(gc_str key, gc_str iv, gc_str cipher) {
    gc_str out;
    if (cbc_decrypt_core(key, iv, cipher, &out))
        return gc_array(0, GC_BYTES);
    gc_arr result = gc_array(1, GC_BYTES);
    ((gc_str *)result.data)[0] = out;
    return result;
}

/* X25519, radix-2^51 field arithmetic. */
typedef u64 fe[5];
static void fe_carry(fe h) {
    for (int i = 0; i < 5; ++i) {
        u64 carry = h[i] >> 51;
        h[i] &= (1ULL << 51) - 1;
        h[(i + 1) % 5] += carry * (i == 4 ? 19 : 1);
    }
}
static void fe_add(fe out, const fe a, const fe b) {
    for (int i = 0; i < 5; ++i) out[i] = a[i] + b[i];
}
static void fe_sub(fe out, const fe a, const fe b) {
    /* add 2p to stay positive */
    static const u64 two_p[5] = {
        0xfffffffffffdaULL, 0xffffffffffffeULL, 0xffffffffffffeULL,
        0xffffffffffffeULL, 0xffffffffffffeULL};
    for (int i = 0; i < 5; ++i) out[i] = a[i] + two_p[i] - b[i];
}
static void fe_mul(fe out, const fe a, const fe b) {
    unsigned __int128 s[5] = {0};
    for (int i = 0; i < 5; ++i)
        for (int j = 0; j < 5; ++j) {
            unsigned __int128 prod = (unsigned __int128)a[i] * b[j];
            if (i + j >= 5) prod *= 19;
            s[(i + j) % 5] += prod;
        }
    for (int pass = 0; pass < 2; ++pass)
        for (int i = 0; i < 5; ++i) {
            u64 carry = (u64)(s[i] >> 51);
            s[i] &= (1ULL << 51) - 1;
            s[(i + 1) % 5] += (unsigned __int128)carry * (i == 4 ? 19 : 1);
        }
    for (int i = 0; i < 5; ++i) out[i] = (u64)s[i];
    fe_carry(out);
    fe_carry(out);
}
static void fe_cswap(fe a, fe b, u64 swap) {
    u64 mask = ~(swap - 1);
    for (int i = 0; i < 5; ++i) {
        u64 t = mask & (a[i] ^ b[i]);
        a[i] ^= t;
        b[i] ^= t;
    }
}
static void fe_invert(fe out, const fe a) {
    fe result = {1, 0, 0, 0, 0};
    /* exponent p-2 = 2^255-21 */
    for (int i = 254; i >= 0; --i) {
        fe_mul(result, result, result);
        int bit;
        if (i >= 5) bit = 1;
        else bit = (int)((0xffffffebULL >> i) & 1); /* low bits of 2^255-21 pattern below */
        /* 2^255-21 in binary: bits 255..5 set except handled, low 5 bits 01011 */
        if (i < 5) bit = (0x0b >> i) & 1;
        if (bit) fe_mul(result, result, a);
    }
    memcpy(out, result, sizeof(fe));
}
static void fe_from_bytes(fe out, const unsigned char in[32]) {
    u64 words[4];
    for (int i = 0; i < 4; ++i) {
        words[i] = 0;
        for (int j = 7; j >= 0; --j) words[i] = (words[i] << 8) | in[8*i+j];
    }
    out[0] = words[0] & ((1ULL<<51)-1);
    out[1] = ((words[0]>>51) | (words[1]<<13)) & ((1ULL<<51)-1);
    out[2] = ((words[1]>>38) | (words[2]<<26)) & ((1ULL<<51)-1);
    out[3] = ((words[2]>>25) | (words[3]<<39)) & ((1ULL<<51)-1);
    out[4] = (words[3]>>12) & ((1ULL<<51)-1);
}
static void fe_to_bytes(unsigned char out[32], fe h) {
    fe_carry(h); fe_carry(h); fe_carry(h);
    /* conditional subtract p */
    static const u64 p[5] = {
        0xfffffffffffedULL, 0xfffffffffffffULL, 0xfffffffffffffULL,
        0xfffffffffffffULL, 0xfffffffffffffULL};
    fe t;
    u64 borrow = 0;
    for (int i = 0; i < 5; ++i) {
        __int128 diff = (__int128)h[i] - p[i] - borrow;
        t[i] = (u64)diff & ((1ULL<<51)-1);
        borrow = diff < 0 ? 1 : 0;
    }
    /* borrow=1 means h < p, keep h; else use t */
    u64 mask = borrow - 1; /* all ones if borrow==0 */
    for (int i = 0; i < 5; ++i) h[i] = (h[i] & ~mask) | (t[i] & mask);
    u64 words[4];
    words[0] = h[0] | (h[1] << 51);
    words[1] = (h[1] >> 13) | (h[2] << 38);
    words[2] = (h[2] >> 26) | (h[3] << 25);
    words[3] = (h[3] >> 39) | (h[4] << 12);
    for (int i = 0; i < 4; ++i)
        for (int j = 0; j < 8; ++j) out[8*i+j] = words[i] >> (8*j);
}

static void x25519_raw(const unsigned char secret[32],
                       const unsigned char point[32], unsigned char out[32]) {
    unsigned char k[32];
    memcpy(k, secret, 32);
    k[0] &= 248;
    k[31] &= 127;
    k[31] |= 64;
    fe x1, x2 = {1,0,0,0,0}, z2 = {0,0,0,0,0}, x3, z3 = {1,0,0,0,0};
    fe_from_bytes(x1, point);
    memcpy(x3, x1, sizeof(fe));
    u64 swap = 0;
    static const fe a24 = {121665, 0, 0, 0, 0};
    for (int t = 254; t >= 0; --t) {
        u64 bit = (k[t / 8] >> (t % 8)) & 1;
        swap ^= bit;
        fe_cswap(x2, x3, swap);
        fe_cswap(z2, z3, swap);
        swap = bit;
        fe A, AA, B, BB, E, C, D, DA, CB;
        fe_add(A, x2, z2);
        fe_mul(AA, A, A);
        fe_sub(B, x2, z2);
        fe_mul(BB, B, B);
        fe_sub(E, AA, BB);
        fe_add(C, x3, z3);
        fe_sub(D, x3, z3);
        fe_mul(DA, D, A);
        fe_mul(CB, C, B);
        fe_add(x3, DA, CB);
        fe_mul(x3, x3, x3);
        fe_sub(z3, DA, CB);
        fe_mul(z3, z3, z3);
        fe_mul(z3, z3, x1);
        fe_mul(x2, AA, BB);
        fe_mul(z2, E, a24);
        fe_add(z2, z2, AA);
        fe_mul(z2, z2, E);
    }
    fe_cswap(x2, x3, swap);
    fe_cswap(z2, z3, swap);
    fe inv, result;
    fe_invert(inv, z2);
    fe_mul(result, x2, inv);
    fe_to_bytes(out, result);
}

gc_str gc_x25519_secret(void) { return gc_rand_bytes(32, 0); }
gc_str gc_x25519_public(gc_str secret, gc_int loc) {
    if (secret.len != 32) fail(loc, "R009 x25519 secret must be 32 bytes");
    unsigned char base[32] = {9};
    unsigned char *out = allocate(32);
    x25519_raw((const unsigned char *)secret.data, base, out);
    return gc_string((char *)out, 32);
}
gc_str gc_x25519_shared(gc_str secret, gc_str peer, gc_int loc) {
    if (secret.len != 32 || peer.len != 32)
        fail(loc, "R009 x25519 keys must be 32 bytes");
    unsigned char *out = allocate(32);
    x25519_raw((const unsigned char *)secret.data,
               (const unsigned char *)peer.data, out);
    return gc_string((char *)out, 32);
}

/* ---- v0.3: records and maps ---- */
gc_rec gc_record(gc_int fields) {
    gc_int slots = fields > 0 ? fields : 1;
    if ((size_t)slots > SIZE_MAX / sizeof(gc_slot))
        fail(0, "R004 allocation too large");
    gc_rec rec = allocate(sizeof(gc_slot) * (size_t)slots);
    memset(rec, 0, sizeof(gc_slot) * (size_t)slots);
    return rec;
}


/* Internals are malloc memory, not arena: growth and delete free the
 * old buffers instead of leaking them for the life of the process. */
static void map_free_internals(struct gc_map *map) {
    free(map->keys);
    free(map->vals);
    free(map->table);
    free(map->key_blob);
    map->keys = NULL;
    map->vals = NULL;
    map->table = NULL;
    map->key_blob = NULL;
    map->len = map->cap = map->tcap = 0;
    map->blob_len = map->blob_cap = 0;
    map->tbits = 0;
}

static gc_int map_find_hash(gc_map *map, gc_str key,
    unsigned long long hash) {
    if (!map->tcap) return -1;
    gc_int mask = map->tcap - 1;
    gc_int at = (gc_int)hash & mask;
    unsigned int tag = gc_map_entry_tag(map, hash);
    unsigned int entry;
    while ((entry = map->table[at]) != 0) {
        if ((entry >> map->tbits) == tag) {
            gc_int index = (gc_int)(entry & (unsigned int)mask) - 1;
            if (gc_eq(gc_map_key_str(map, index), key)) return index;
        }
        at = (at + 1) & mask;
    }
    return -1;
}

static gc_int map_find(gc_map *map, gc_str key) {
    return map_find_hash(map, key, gc_map_hash(key));
}

GW_HOT static void map_reindex(gc_map *map, gc_int tcap) {
    if (tcap != map->tcap || !map->table) {
        unsigned int *table =
            scratch_alloc_array(tcap, sizeof(unsigned int));
        free(map->table);
        map->table = table;
        map->tcap = tcap;
        map->tbits = 0;
        while ((1LL << map->tbits) < tcap) map->tbits++;
    }
    memset(map->table, 0, sizeof(unsigned int) * (size_t)tcap);
    gc_int mask = tcap - 1;
    for (gc_int i = 0; i < map->len; ++i) {
        gc_str key = gc_map_key_str(map, i);
        unsigned long long hash = gc_map_hash(key);
        gc_int at = (gc_int)hash & mask;
        while (map->table[at]) at = (at + 1) & mask;
        map->table[at] = gc_map_entry(map, hash, i);
    }
}

gc_map *gc_map_new(int tag, void *aux) {
    gc_map *map = allocate(sizeof(gc_map));
    memset(map, 0, sizeof(gc_map));
    map->tag = tag;
    map->aux = aux;
    map_register(map);
    return map;
}

GW_HOT void gc_map_set_slow(gc_map *map, gc_str key, gc_slot value,
                     unsigned long long hash) {
    gc_int found = map_find_hash(map, key, hash);
    if (found >= 0) {
        gc_map_val_set(map, found, value);
        return;
    }
    if (map->len >= (1LL << 30) * 7 / 8) fail(0, "R004 map too large");
    if (map->len == map->cap) {
        /* x1.5, not x2: keys+vals are 24 bytes per slot of
         * capacity, so doubling strands up to half of them as
         * touched RSS at the final size; x1.5 keeps the same
         * amortized copy bound with a third less slack. */
        if (map->cap > LLONG_MAX / 3 * 2)
            fail(0, "R004 allocation too large");
        gc_int cap = map->cap ? map->cap + map->cap / 2 : 8;
        map->keys = scratch_realloc_array(map->keys, cap, sizeof(gc_map_key));
        map->vals = scratch_realloc_array(map->vals, cap,
            gc_map_val_width(map->tag));
        map->cap = cap;
    }
    gc_map_key_set(map, map->len, key);
    gc_map_val_set(map, map->len, value);
    map->len++;
    if (map->len > map->tcap - map->tcap / 8)
        map_reindex(map, map->tcap ? map->tcap * 2 : 16);
    else {
        gc_int mask = map->tcap - 1;
        gc_int at = (gc_int)hash & mask;
        while (map->table[at]) at = (at + 1) & mask;
        map->table[at] = gc_map_entry(map, hash, map->len - 1);
    }
}

/* Copy a fused-path key into the map's key blob (see gw.h).
 * Each key is padded to an 8-byte stride (minimum 8) so the
 * masked-word hash/eq loads never read past the blob. A blob
 * realloc moves earlier keys: adjust every key pointer that
 * pointed into the old blob by the move delta. */
static const char *map_blob_copy(gc_map *map, gc_str key) {
    gc_int stride = key.len < 8 ? 8 : (key.len + 7) & ~(gc_int)7;
    if (stride < 0 || map->blob_len > LLONG_MAX - stride)
        fail(0, "R004 allocation too large");
    if (map->blob_len + stride > map->blob_cap) {
        gc_int cap = map->blob_cap ? map->blob_cap : 256;
        while (cap < map->blob_len + stride) {
            if (cap > LLONG_MAX / 2) fail(0, "R004 allocation too large");
            cap *= 2;
        }
        char *old = map->key_blob;
        gc_int old_len = map->blob_len;
        char *blob = scratch_realloc(map->key_blob, (size_t)cap);
        if (old && blob != old) {
            gc_int delta = blob - old;
            for (gc_int i = 0; i < map->len; i++) {
                const char *data = map->keys[i].data;
                if (data >= old && data < old + old_len)
                    map->keys[i].data = data + delta;
            }
        }
        map->key_blob = blob;
        map->blob_cap = cap;
    }
    char *at = map->key_blob + map->blob_len;
    memcpy(at, key.data, (size_t)key.len);
    if (stride > key.len) memset(at + key.len, 0, (size_t)(stride - key.len));
    map->blob_len += stride;
    return at;
}

GW_HOT void gc_map_insert_blob(gc_map *map, gc_str key, gc_slot value,
                               unsigned long long hash,
                               gc_int empty_at) {
    if (map->len >= (1LL << 30) * 7 / 8) fail(0, "R004 map too large");
    if (map->len == map->cap) {
        if (map->cap > LLONG_MAX / 3 * 2)
            fail(0, "R004 allocation too large");
        gc_int cap = map->cap ? map->cap + map->cap / 2 : 8;
        map->keys = scratch_realloc_array(map->keys, cap, sizeof(gc_map_key));
        map->vals = scratch_realloc_array(map->vals, cap,
            gc_map_val_width(map->tag));
        map->cap = cap;
    }
    gc_str stored;
    stored.data = map_blob_copy(map, key);
    stored.len = key.len;
    stored.cap = 8; /* blob stride guarantees the padded room */
    stored.cp = key.cp;
    gc_map_key_set(map, map->len, stored);
    gc_map_val_set(map, map->len, value);
    map->len++;
    if (map->len > map->tcap - map->tcap / 8)
        map_reindex(map, map->tcap ? map->tcap * 2 : 16);
    else
        map->table[empty_at] =
            gc_map_entry(map, hash, map->len - 1);
}

/* Non-inline fused versions: the runtime object carries these
 * symbols so the backend pruner keeps the slow paths the
 * header inlines call (same pattern as gc_map_set above). */
void gc_map_set_concat_int(gc_map *map, gc_str a, gc_int n,
                           int int_first, gc_slot value) {
    char buf[64];
    gc_str key = gc_map_stack_key(a, n, int_first, buf);
    unsigned long long hash = gc_map_hash(key);
    gc_int empty_at = -1;
    if (map->tcap) {
        gc_int found = map_find_hash(map, key, hash);
        if (found >= 0) { gc_map_val_set(map, found, value); return; }
        gc_int mask = map->tcap - 1;
        empty_at = (gc_int)hash & mask;
        while (map->table[empty_at]) empty_at = (empty_at + 1) & mask;
    }
    gc_map_insert_blob(map, key, value, hash, empty_at);
}
gc_slot gc_map_get_or_concat_int(gc_map *map, gc_str a, gc_int n,
                                 int int_first, gc_slot fallback) {
    char buf[64];
    gc_str key = gc_map_stack_key(a, n, int_first, buf);
    gc_int found = map_find(map, key);
    return found >= 0 ? gc_map_val_get(map, found) : fallback;
}
gc_slot gc_map_get_concat_int(gc_map *map, gc_str a, gc_int n,
                              int int_first, gc_int loc) {
    char buf[64];
    gc_str key = gc_map_stack_key(a, n, int_first, buf);
    gc_int found = map_find(map, key);
    if (found < 0) return gc_map_get_fail(map, key, loc);
    return gc_map_val_get(map, found);
}
gc_bool gc_map_has_concat_int(gc_map *map, gc_str a, gc_int n,
                              int int_first) {
    char buf[64];
    gc_str key = gc_map_stack_key(a, n, int_first, buf);
    return map_find(map, key) >= 0;
}
gc_bool gc_map_del_concat_int(gc_map *map, gc_str a, gc_int n,
                              int int_first) {
    char buf[64];
    gc_str key = gc_map_stack_key(a, n, int_first, buf);
    return gc_map_del(map, key);
}

void gc_map_set(gc_map *map, gc_str key, gc_slot value) {
    gc_map_set_slow(map, key, value, gc_map_hash(key));
}

gc_slot gc_map_get_fail(gc_map *map, gc_str key, gc_int loc) {
    (void)map;
    {
        if (loc) fprintf(stderr, "%s:%lld:%lld ", gc_file, loc >> 32, loc & 0xffffffffLL);
        fprintf(stderr, "R009 map has no key '");
        fwrite(key.data, 1, key.len, stderr);
        fprintf(stderr, "'\n");
        exit(1);
    }
}

gc_slot gc_map_get(gc_map *map, gc_str key, gc_int loc) {
    gc_int found = map_find(map, key);
    if (found < 0) return gc_map_get_fail(map, key, loc);
    return gc_map_val_get(map, found);
}

gc_slot gc_map_get_or(gc_map *map, gc_str key, gc_slot fallback) {
    gc_int found = map_find(map, key);
    return found >= 0 ? gc_map_val_get(map, found) : fallback;
}

gc_bool gc_map_has(gc_map *map, gc_str key) { return map_find(map, key) >= 0; }

gc_bool gc_map_del(gc_map *map, gc_str key) {
    gc_int found = map_find(map, key);
    if (found < 0) return 0;
    for (gc_int i = found + 1; i < map->len; ++i) {
        map->keys[i - 1] = map->keys[i];
        gc_map_val_set(map, i - 1, gc_map_val_get(map, i));
    }
    map->len--;
    if (map->tcap) map_reindex(map, map->tcap);
    return 1;
}

gc_int gc_map_len(gc_map *map) { return map->len; }

gc_arr gc_map_keys(gc_map *map) {
    gc_arr out = gc_array(map->len, GC_STR);
    for (gc_int i = 0; i < map->len; ++i) {
        gc_str key = gc_map_key_str(map, i);
        key.cp = count_cp(key.data, key.len);
        /* A blob key dies with the map's internals; copy it to
         * the arena so the materialized key outlives the map,
         * exactly like a general-path key does. */
        if (map->key_blob && key.data >= map->key_blob &&
            key.data < map->key_blob + map->blob_len) {
            char *copy = allocate(key.len ? (size_t)key.len : 1);
            memcpy(copy, key.data, (size_t)key.len);
            key.data = copy;
            key.cap = 0;
        }
        ((gc_str *)out.data)[i] = key;
    }
    return out;
}

gc_arr gc_map_values(gc_map *map) {
    gc_arr out = gc_array(map->len, map->tag);
    out.aux = map->aux;
    for (gc_int i = 0; i < map->len; ++i) {
        gc_slot value = gc_map_val_get(map, i);
        memcpy((char *)out.data + i * width(map->tag), &value, width(map->tag));
    }
    return out;
}


gc_bool gc_str_enter(void) {
    if (gc_state()->str_depth >= 64) return 0;
    gc_state()->str_depth++;
    return 1;
}
void gc_str_leave(void) { gc_state()->str_depth--; }

static void arr_str_append(gc_arr a, gc_sb *sb);
static void map_str_append(gc_map *map, gc_sb *sb);
void gc_slot_str_append(gc_slot value, int tag, void *aux, gc_sb *sb) {
    switch (tag) {
    case GC_FLOAT: gc_sb_append_str(sb, gc_from_float(value.f)); break;
    case GC_BOOL: gc_sb_append_str(sb, gc_from_bool(value.b)); break;
    case GC_STR: gc_sb_append_str(sb, value.s); break;
    case GC_BYTES: gc_sb_append_str(sb, gc_hex(value.s)); break;
    case GC_ARR: arr_str_append(value.a, sb); break;
    case GC_REC:
        if (aux && ((gc_rec_desc *)aux)->str_append_fn)
            ((gc_rec_desc *)aux)->str_append_fn(value.r, sb);
        else if (aux)
            gc_sb_append_str(sb, ((gc_rec_desc *)aux)->str_fn(value.r));
        else
            gc_sb_append(sb, "record", 6);
        break;
    case GC_MAP: map_str_append(value.m, sb); break;
    default: gc_sb_append_str(sb, gc_from_int(value.i)); break;
    }
}

gc_str gc_slot_str(gc_slot value, int tag, void *aux) {
    gc_sb sb;
    gc_sb_init(&sb);
    gc_slot_str_append(value, tag, aux, &sb);
    return gc_sb_finish(&sb);
}

static void arr_str_append(gc_arr a, gc_sb *sb) {
    if (!gc_str_enter()) { gc_sb_append(sb, "...", 3); return; }
    gc_sb_append(sb, "[", 1);
    for (gc_int i = 0; i < a.len; ++i) {
        if (i) gc_sb_append(sb, ", ", 2);
        gc_slot value;
        memset(&value, 0, sizeof value);
        if (a.tag == GC_RANGE)
            value.i = gc_get_int(a, i);
        else
            memcpy(&value, (char *)a.data + i * width(a.tag), width(a.tag));
        gc_slot_str_append(value, a.tag == GC_RANGE ? GC_INT : a.tag, a.aux, sb);
    }
    gc_sb_append(sb, "]", 1);
    gc_str_leave();
}

gc_str gc_arr_str(gc_arr a) {
    gc_sb sb;
    gc_sb_init(&sb);
    arr_str_append(a, &sb);
    return gc_sb_finish(&sb);
}

static void map_str_append(gc_map *map, gc_sb *sb) {
    if (!gc_str_enter()) { gc_sb_append(sb, "...", 3); return; }
    gc_sb_append(sb, "{", 1);
    for (gc_int i = 0; i < map->len; ++i) {
        if (i) gc_sb_append(sb, ", ", 2);
        gc_sb_append_str(sb, gc_map_key_str(map, i));
        gc_sb_append(sb, ": ", 2);
        gc_slot_str_append(gc_map_val_get(map, i), map->tag, map->aux, sb);
    }
    gc_sb_append(sb, "}", 1);
    gc_str_leave();
}

gc_str gc_map_str(gc_map *map) {
    gc_sb sb;
    gc_sb_init(&sb);
    map_str_append(map, &sb);
    return gc_sb_finish(&sb);
}

void gc_print_map(gc_map *map) { gc_print_str(gc_map_str(map)); }


static void eq_enter(void) {
    if (++gc_state()->eq_depth > 256) fail(0, "R010 equality too deep (cyclic value?)");
}
static void eq_leave(void) { gc_state()->eq_depth--; }

gc_bool gc_slot_eq(gc_slot a, gc_slot b, int tag, void *aux) {
    switch (tag) {
    case GC_FLOAT: return a.f == b.f;
    case GC_BOOL: return a.b == b.b;
    case GC_STR:
    case GC_BYTES: return gc_eq(a.s, b.s);
    case GC_ARR: return gc_arr_eq(a.a, b.a);
    case GC_REC: {
        if (a.r == b.r) return 1;
        if (!aux) return 0;
        /* Record-only cycles never pass through arr/map eq, so guard
         * here too or two distinct cyclic records recurse forever. */
        eq_enter();
        gc_bool same = ((gc_rec_desc *)aux)->eq_fn(a.r, b.r);
        eq_leave();
        return same;
    }
    case GC_MAP: return gc_map_eq(a.m, b.m);
    default: return a.i == b.i;
    }
}

gc_bool gc_arr_eq(gc_arr a, gc_arr b) {
    if (a.len != b.len) return 0;
    eq_enter();
    gc_bool same = 1;
    for (gc_int i = 0; same && i < a.len; ++i) {
        gc_slot x, y;
        memset(&x, 0, sizeof x);
        memset(&y, 0, sizeof y);
        if (a.tag == GC_RANGE) x.i = gc_get_int(a, i);
        else memcpy(&x, (char *)a.data + i * width(a.tag), width(a.tag));
        if (b.tag == GC_RANGE) y.i = gc_get_int(b, i);
        else memcpy(&y, (char *)b.data + i * width(b.tag), width(b.tag));
        int tag = a.tag == GC_RANGE ? GC_INT : a.tag;
        same = gc_slot_eq(x, y, tag, a.aux);
    }
    eq_leave();
    return same;
}

gc_bool gc_map_eq(gc_map *a, gc_map *b) {
    if (a == b) return 1;
    if (a->len != b->len) return 0;
    eq_enter();
    gc_bool same = 1;
    for (gc_int i = 0; same && i < a->len; ++i) {
        gc_int found = map_find(b, gc_map_key_str(a, i));
        same = found >= 0 && gc_slot_eq(gc_map_val_get(a, i),
                                        gc_map_val_get(b, found),
                                        a->tag, a->aux);
    }
    eq_leave();
    return same;
}

/* ---- v0.4: float ---- */
gc_str gc_from_float(gc_float value) {
    if (isnan(value)) return gc_string("nan", 3);
    char *buf = allocate(40);
    int len = snprintf(buf, 40, "%.15g", value);
    /* Keep floats visibly float: 1.0, not 1. inf/nan pass through. */
    if (!strpbrk(buf, ".eEnN")) {
        buf[len++] = '.';
        buf[len++] = '0';
        buf[len] = 0;
    }
    return gc_string(buf, len);
}
void gc_print_float(gc_float value) { gc_print_str(gc_from_float(value)); }
gc_float gc_float_from_int(gc_int value) { return (gc_float)value; }
gc_float gc_parse_float(gc_str text, gc_int loc) {
    if (!text.len || isspace((unsigned char)text.data[0]))
        fail(loc, "R008 invalid float");
    char *copy = path_of(text);
    if (!copy) fail(loc, "R008 invalid float");
    char *end = NULL;
    gc_float value = strtod(copy, &end);
    int bad = end == copy || *end;
    /* Overflow to inf is an error unless the text spelled inf/nan. */
    const char *word = copy + (copy[0] == '+' || copy[0] == '-' ? 1 : 0);
    int range = (isinf(value) || isnan(value)) &&
        gw_plat_strncasecmp(word, "inf", 3) != 0 && gw_plat_strncasecmp(word, "nan", 3) != 0;
    free(copy);
    if (bad) fail(loc, "R008 invalid float");
    if (range) fail(loc, "R008 float out of range");
    return value;
}
gc_int gc_int_from_float(gc_float value, gc_int loc) {
    if (isnan(value) || value >= 9223372036854775808.0 ||
        value < -9223372036854775808.0)
        fail(loc, "R008 float out of int range");
    return (gc_int)value; /* C truncates toward zero */
}
gc_float gc_fmod(gc_float a, gc_float b) { return fmod(a, b); }
gc_float gc_sum_float(gc_arr a, gc_int loc) {
    (void)loc;
    gc_float total = 0;
    for (gc_int i = 0; i < a.len; ++i) total += ((gc_float *)a.data)[i];
    return total;
}
gc_arr gc_cumsum_float(gc_arr a, gc_int loc) {
    (void)loc;
    gc_arr out = gc_array(a.len, GC_FLOAT);
    gc_float total = 0;
    for (gc_int i = 0; i < a.len; ++i) {
        total += ((gc_float *)a.data)[i];
        ((gc_float *)out.data)[i] = total;
    }
    return out;
}
gc_float gc_min_arr_float(gc_arr a, gc_int loc) {
    if (!a.len) gc_empty(loc);
    gc_float value = ((gc_float *)a.data)[0];
    for (gc_int i = 1; i < a.len; ++i) value = gc_min_float(value, ((gc_float *)a.data)[i]);
    return value;
}
gc_float gc_max_arr_float(gc_arr a, gc_int loc) {
    if (!a.len) gc_empty(loc);
    gc_float value = ((gc_float *)a.data)[0];
    for (gc_int i = 1; i < a.len; ++i) value = gc_max_float(value, ((gc_float *)a.data)[i]);
    return value;
}

/* ---- v0.4: files ---- */
static int valid_mode(gc_int mode) { return mode >= 0 && mode <= 07777; }
gc_bool gc_chmod_file(gc_str path, gc_int mode) {
    gc_sandbox_require_fs();
    if (!valid_mode(mode)) return 0;
    char *name = path_of(path);
    gc_sandbox_require_fs_path(name);
    gc_bool ok = name && gw_plat_chmod(name, (int)mode) == 0;
    free(name);
    return ok;
}
gc_bool gc_rename_file(gc_str from, gc_str to) {
    char *a = path_of(from), *b = path_of(to);
    gc_sandbox_require_fs_path(a);
    gc_sandbox_require_fs_path(b);
    gc_bool ok = a && b && gw_plat_rename_file(a, b) == 0;
    free(a);
    free(b);
    return ok;
}
gc_bool gc_delete_file(gc_str path) {
    char *name = path_of(path);
    gc_sandbox_require_fs_path(name);
    gc_bool ok = name && gw_plat_delete_file(name) == 0;
    free(name);
    return ok;
}
gc_int gc_file_mode(gc_str path) {
    char *name = path_of(path);
    gc_sandbox_require_fs_path(name);
    gw_plat_file_info info;
    gc_int mode = name && gw_plat_file_stat(name, &info) == 0
                      ? info.mode
                      : -1;
    free(name);
    return mode;
}
gc_bool gc_make_dir(gc_str path) {
    gc_sandbox_require_fs();
    if (!path.len) return 0;
    char *copy = path_of(path);
    if (!copy) return 0;
    gc_sandbox_require_fs_mkdir(copy);
    for (char *at = copy + 1; *at; ++at) {
        if (*at == '/' || *at == '\\') {
            char sep = *at;
            *at = 0;
            if (gw_plat_mkdir_one(copy) < 0) {
                free(copy);
                return 0;
            }
            *at = sep;
        }
    }
    if (gw_plat_mkdir_one(copy) < 0) { free(copy); return 0; }
    gw_plat_file_info info;
    gc_bool ok = gw_plat_file_stat(copy, &info) == 0 && info.is_dir;
    free(copy);
    return ok;
}
static gc_bool gc_write_atomic_impl(gc_str, gc_str, gc_int);
struct GcWriteAtomicJob { gc_str path, data; gc_int mode;
                          gc_bool result; };
static void gc_write_atomic_job(void *p) {
    struct GcWriteAtomicJob *job = p;
    job->result = gc_write_atomic_impl(job->path, job->data,
                                       job->mode);
}
gc_bool gc_write_atomic(gc_str path, gc_str data, gc_int mode) {
    struct GcWriteAtomicJob job = {path, data, mode, 0};
    if (gc_blocking_run(gc_write_atomic_job, &job))
        return job.result;
    return gc_write_atomic_impl(path, data, mode);
}
static gc_bool gc_write_atomic_impl(gc_str path, gc_str data, gc_int mode) {
    gc_sandbox_require_fs();
    if (!path.len || !valid_mode(mode)) return 0;
    char *target = path_of(path);
    if (!target) return 0;
    gc_sandbox_require_fs_path(target);
    static gc_int counter;
    gc_bool ok = gw_plat_write_atomic(target, data.data,
                                      (size_t)data.len,
                                      (int)mode, ++counter) == 0;
    free(target);
    return ok;
}

/* ---- v0.4: event-loop TCP ---- */
gc_int gc_now_ms(void) { return (gc_int)gw_plat_now_ms(); }

static gc_int deadline_from(gc_int timeout_ms) {
    gc_int now = gc_now_ms();
    return timeout_ms > LLONG_MAX - now ? LLONG_MAX : now + timeout_ms;
}

/* Socket poll with an overall deadline; interrupts retry with
 * what is left. */
static int poll_deadline(gw_plat_pollfd *fds, int count,
                         gc_int timeout_ms) {
    gc_int deadline = timeout_ms < 0 ? -1 : deadline_from(timeout_ms);
    for (;;) {
        gc_int wait = timeout_ms < 0 ? -1 : deadline - gc_now_ms();
        if (timeout_ms >= 0 && wait < 0) wait = 0;
        int ready = gw_plat_socket_poll(
            fds, count,
            wait > 2147483647 ? 2147483647 : (int)wait);
        if (ready >= 0 ||
            !gw_plat_socket_error_interrupt(gw_plat_socket_error()))
            return ready;
        if (timeout_ms >= 0 && gc_now_ms() >= deadline) return 0;
    }
}

static gc_int poll_flag(short revents, short wanted) {
    if (revents & (GW_PLAT_POLLERR | GW_PLAT_POLLNVAL)) return -1;
    if (revents & wanted) return 1;
    if (revents & GW_PLAT_POLLHUP) return -1;
    return 0;
}

static gc_int gc_tcp_poll_impl(gc_int, gc_int);
struct GcTcpPollJob { gc_int fd, timeout_ms, result; };
static void gc_tcp_poll_job(void *p) {
    struct GcTcpPollJob *job = p;
    job->result = gc_tcp_poll_impl(job->fd, job->timeout_ms);
}
gc_int gc_tcp_poll(gc_int fd, gc_int timeout_ms) {
    gc_sandbox_require_net_fd(fd);
    struct GcTcpPollJob job = {fd, timeout_ms, -1};
    if (timeout_ms != 0 &&
        gc_blocking_run(gc_tcp_poll_job, &job))
        return job.result;
    return gc_tcp_poll_impl(fd, timeout_ms);
}
static gc_int gc_tcp_poll_impl(gc_int fd, gc_int timeout_ms) {
    gc_sandbox_require_net_fd(fd);
    if (!valid_fd(fd)) return -1;
    gw_plat_pollfd pfd = {(gw_plat_socket)fd, GW_PLAT_POLLIN, 0};
    int ready = poll_deadline(&pfd, 1, timeout_ms);
    return ready > 0 ? poll_flag(pfd.revents, GW_PLAT_POLLIN)
                     : ready == 0 ? 0 : -1;
}

static gc_arr gc_fd_poll_impl(gc_arr, gc_int, gc_int);
struct GcFdPollJob { gc_arr fds; gc_int timeout_ms, write_ready;
                     gc_arr result; };
static void gc_fd_poll_job(void *p) {
    struct GcFdPollJob *job = p;
    job->result = gc_fd_poll_impl(job->fds, job->timeout_ms,
                                  job->write_ready);
}
gc_arr gc_fd_poll(gc_arr fds, gc_int timeout_ms,
                  gc_int write_ready) {
    struct GcFdPollJob job = {fds, timeout_ms, write_ready, {0}};
    if (fds.len > 0 && timeout_ms != 0 &&
        gc_blocking_run(gc_fd_poll_job, &job))
        return job.result;
    return gc_fd_poll_impl(fds, timeout_ms, write_ready);
}
static gc_arr gc_fd_poll_impl(gc_arr fds, gc_int timeout_ms, gc_int write_ready) {
    gc_sandbox_require_net();
    gc_arr out = gc_array(fds.len, GC_INT);
    if (!fds.len) {
        if (timeout_ms > 0) gc_sleep_ms(timeout_ms);
        return out;
    }
    if (fds.len > 2147483647) fail(0, "R004 allocation too large");
    gw_plat_pollfd *pfds =
        scratch_alloc_array(fds.len, sizeof(gw_plat_pollfd));
    short wanted = write_ready ? GW_PLAT_POLLOUT : GW_PLAT_POLLIN;
    for (gc_int i = 0; i < fds.len; ++i) {
        gc_int fd = gc_get_int(fds, i);
        gc_sandbox_require_net_fd(fd);
        pfds[i].fd = valid_fd(fd) ? (gw_plat_socket)fd
                                  : GW_PLAT_INVALID_SOCKET;
        pfds[i].events = wanted;
        pfds[i].revents = 0;
    }
    int ready = poll_deadline(pfds, (int)fds.len, timeout_ms);
    for (gc_int i = 0; i < fds.len; ++i)
        ((gc_int *)out.data)[i] =
            pfds[i].fd == GW_PLAT_INVALID_SOCKET
                ? -1
                : ready > 0 ? poll_flag(pfds[i].revents, wanted)
                            : ready == 0 ? 0 : -1;
    free(pfds);
    return out;
}

static gc_str gc_tcp_recv_timeout_impl(gc_int, gc_int, gc_int);
struct GcTcpRecvTimeoutJob { gc_int fd, max, timeout_ms;
                             gc_str result; };
static void gc_tcp_recv_timeout_job(void *p) {
    struct GcTcpRecvTimeoutJob *job = p;
    job->result = gc_tcp_recv_timeout_impl(
        job->fd, job->max, job->timeout_ms);
}
gc_str gc_tcp_recv_timeout(gc_int fd, gc_int max,
                           gc_int timeout_ms) {
    struct GcTcpRecvTimeoutJob job = {fd, max, timeout_ms, {0}};
    if (timeout_ms != 0 &&
        gc_blocking_run(gc_tcp_recv_timeout_job, &job))
        return job.result;
    return gc_tcp_recv_timeout_impl(fd, max, timeout_ms);
}
static gc_str gc_tcp_recv_timeout_impl(gc_int fd, gc_int max, gc_int timeout_ms) {
    gc_sandbox_require_net();
    if (max <= 0) return gc_string("", 0);
    if (gc_tcp_poll(fd, timeout_ms) != 1) return gc_string("", 0);
    return recv_exact(fd, max);
}
gc_int gc_tcp_send_nb(gc_int fd, gc_str data) {
    gc_sandbox_require_net_fd(fd);
    if (!valid_fd(fd)) return -1;
    if (!data.len) return 0;
    for (;;) {
        gw_plat_ssize sent = gw_plat_socket_send_dontwait(
            (gw_plat_socket)fd, data.data, (size_t)data.len);
        if (sent < 0 &&
            gw_plat_socket_error_interrupt(gw_plat_socket_error()))
            continue;
        if (sent < 0 &&
            gw_plat_socket_would_block(gw_plat_socket_error()))
            return 0;
        return sent < 0 ? -1 : sent;
    }
}
gc_bool gc_tcp_set_nonblocking(gc_int fd, gc_bool on) {
    gc_sandbox_require_net_fd(fd);
    if (!valid_fd(fd)) return 0;
    return gw_plat_socket_set_nonblock((gw_plat_socket)fd,
                                       on != 0) == 0;
}

static gc_int gc_tcp_connect_timeout_impl(gc_str, gc_int, gc_int);
struct GcTcpConnectTimeoutJob { gc_str host; gc_int port;
                                gc_int timeout_ms, result; };
static void gc_tcp_connect_timeout_job(void *p) {
    struct GcTcpConnectTimeoutJob *job = p;
    job->result = gc_tcp_connect_timeout_impl(
        job->host, job->port, job->timeout_ms);
}
gc_int gc_tcp_connect_timeout(gc_str host, gc_int port,
                              gc_int timeout_ms) {
    struct GcTcpConnectTimeoutJob job = {host, port,
                                         timeout_ms, -1};
    if (gc_blocking_run(gc_tcp_connect_timeout_job, &job))
        return job.result;
    return gc_tcp_connect_timeout_impl(host, port, timeout_ms);
}
static gc_int gc_tcp_connect_timeout_impl(gc_str host, gc_int port, gc_int timeout_ms) {
    gc_sandbox_require_net();
    if (!valid_port(port, 0)) return -1;
    if (timeout_ms < 0) return gc_tcp_connect(host, port);
    char *name = path_of(host);
    gc_sandbox_require_net_endpoint(name, port);
    if (!name) return -1;
    gw_plat_socket fd =
        gw_plat_tcp_connect(name, (int)port, timeout_ms, -1);
    free(name);
    return gc_sandbox_register_fd((gc_int)fd);
}
gc_int gc_tcp_port(gc_int fd) {
    gc_sandbox_require_net_fd(fd);
    if (!valid_fd(fd)) return -1;
    return gw_plat_socket_local_port((gw_plat_socket)fd);
}


/* ---- Cooperative scheduler reactor (M:N green tasks) ----
 * One OS thread drives many connections: each connection is a
 * cooperative task (a state machine in std:http/std:ws, or user
 * code) registered here once, and tcp_reactor_wait reports only
 * the fds that are ready, so idle connections cost a registry
 * entry and their buffers, never a thread or a stack. The
 * platform reactor is level-triggered (epoll on Linux,
 * poll/WSAPoll elsewhere), so a task that does one bounded
 * chunk of work per wakeup is re-notified while data remains:
 * that is the fairness rule. A reactor handle is an opaque
 * small integer, not an fd: only the tcp_reactor_* calls
 * accept it, and one cooperative task owns a reactor at a time
 * (closing a reactor while another thread waits on it is not
 * supported, the same ownership rule as a socket fd).
 * Readiness flags returned by wait as flat [fd, flags, fd,
 * flags, ...] pairs: 1 readable, 2 writable, 4 error/hangup
 * (with 1 set when a peer half-close still has to be read to
 * EOF). want_write is the only interest a task toggles:
 * readable is always registered, writable only while an
 * output buffer is blocked, so a writable socket does not
 * spin the loop. */
typedef struct {
    int used;
    gw_plat_reactor reactor;
} GwReactor;
static GwReactor *gw_reactors;
static size_t gw_reactors_len;
static size_t gw_reactors_cap;
static gw_plat_mutex gw_reactor_mutex = GW_PLAT_MUTEX_INIT;

static GwReactor *reactor_of(gc_int handle) {
    if (handle < 1 || (unsigned long long)handle > gw_reactors_len)
        return NULL;
    GwReactor *reactor = &gw_reactors[handle - 1];
    return reactor->used ? reactor : NULL;
}

gc_int gc_tcp_reactor_new(void) {
    gc_sandbox_require_net();
    gw_plat_mutex_lock(&gw_reactor_mutex);
    size_t slot = gw_reactors_len;
    for (size_t i = 0; i < gw_reactors_len; ++i) {
        if (!gw_reactors[i].used) { slot = i; break; }
    }
    if (slot == gw_reactors_len) {
        if (gw_reactors_len == gw_reactors_cap) {
            size_t cap = gw_reactors_cap ? gw_reactors_cap * 2 : 8;
            GwReactor *grown = realloc(gw_reactors, cap * sizeof *grown);
            if (!grown) {
                gw_plat_mutex_unlock(&gw_reactor_mutex);
                return -1;
            }
            memset(grown + gw_reactors_cap, 0,
                   (cap - gw_reactors_cap) * sizeof *grown);
            gw_reactors = grown;
            gw_reactors_cap = cap;
        }
        gw_reactors_len += 1;
    }
    GwReactor *reactor = &gw_reactors[slot];
    if (gw_plat_reactor_init(&reactor->reactor) != 0) {
        gw_plat_mutex_unlock(&gw_reactor_mutex);
        return -1;
    }
    reactor->used = 1;
    gw_plat_mutex_unlock(&gw_reactor_mutex);
    return (gc_int)slot + 1;
}

static gc_bool reactor_ctl(gc_int handle, gc_int fd,
                           gc_bool want_write, int op) {
    /* op: 0 add, 1 modify interest, 2 delete. */
    if (!valid_fd(fd)) return 0;
    gw_plat_mutex_lock(&gw_reactor_mutex);
    GwReactor *reactor = reactor_of(handle);
    gc_bool ok = reactor &&
                 gw_plat_reactor_ctl(&reactor->reactor,
                                     (gw_plat_socket)fd,
                                     want_write != 0, op) == 0;
    gw_plat_mutex_unlock(&gw_reactor_mutex);
    return ok;
}

gc_bool gc_tcp_reactor_add(gc_int handle, gc_int fd, gc_bool want_write) {
    gc_sandbox_require_net_fd(fd);
    return reactor_ctl(handle, fd, want_write, 0);
}

gc_bool gc_tcp_reactor_mod(gc_int handle, gc_int fd, gc_bool want_write) {
    gc_sandbox_require_net_fd(fd);
    return reactor_ctl(handle, fd, want_write, 1);
}

gc_bool gc_tcp_reactor_del(gc_int handle, gc_int fd) {
    gc_sandbox_require_net();
    if (!gc_sandbox_fd_is_registered(fd)) return 0;
    return reactor_ctl(handle, fd, 0, 2);
}

void gc_tcp_reactor_close(gc_int handle) {
    gc_sandbox_require_net();
    gw_plat_mutex_lock(&gw_reactor_mutex);
    GwReactor *reactor = reactor_of(handle);
    if (reactor) {
        gw_plat_reactor_destroy(&reactor->reactor);
        reactor->used = 0;
    }
    gw_plat_mutex_unlock(&gw_reactor_mutex);
}

/* Flat [fd, flags, ...] for every ready fd, [] on timeout or a
 * bad handle. timeout_ms < 0 waits forever, 0 polls. At most 512
 * fds per call; level triggering re-reports the rest next call. */
static gc_arr gc_tcp_reactor_wait_impl(gc_int, gc_int);
struct GcReactorWaitJob { gc_int handle, timeout_ms;
                          gc_arr result; };
static void gc_reactor_wait_job(void *p) {
    struct GcReactorWaitJob *job = p;
    job->result = gc_tcp_reactor_wait_impl(job->handle,
                                           job->timeout_ms);
}
gc_arr gc_tcp_reactor_wait(gc_int handle, gc_int timeout_ms) {
    struct GcReactorWaitJob job = {handle, timeout_ms, {0}};
    if (timeout_ms != 0 &&
        gc_blocking_run(gc_reactor_wait_job, &job))
        return job.result;
    return gc_tcp_reactor_wait_impl(handle, timeout_ms);
}
static gc_arr gc_tcp_reactor_wait_impl(gc_int handle, gc_int timeout_ms) {
    gc_sandbox_require_net();
    gw_plat_mutex_lock(&gw_reactor_mutex);
    GwReactor *reactor = reactor_of(handle);
    gw_plat_mutex_unlock(&gw_reactor_mutex);
    if (!reactor) return gc_array(0, GC_INT);
    gw_plat_socket fds[512];
    int flags[512];
    int ready = gw_plat_reactor_wait(&reactor->reactor, timeout_ms,
                                     fds, flags, 512);
    if (ready <= 0) return gc_array(0, GC_INT);
    gc_arr out = gc_array(ready * 2, GC_INT);
    for (int i = 0; i < ready; ++i) {
        ((gc_int *)out.data)[i * 2] = (gc_int)fds[i];
        ((gc_int *)out.data)[i * 2 + 1] = flags[i];
    }
    return out;
}

/* Nonblocking receive for scheduler tasks: [data] when bytes
 * arrived, [empty] on EOF or error, [] when the fd would block.
 * The three-way answer is what tcp_recv_timeout cannot give: a
 * cooperative task must tell "peer closed" from "not yet". */
gc_arr gc_tcp_recv_nb(gc_int fd, gc_int max) {
    gc_sandbox_require_net_fd(fd);
    gc_arr out = gc_array(1, GC_BYTES);
    ((gc_str *)out.data)[0] = gc_string("", 0);
    if (!valid_fd(fd) || max <= 0) return out;
    if (max > 67108864) max = 67108864;
    char *buf = scratch_alloc(max);
    gw_plat_ssize got;
    for (;;) {
        got = gw_plat_socket_recv_dontwait((gw_plat_socket)fd, buf,
                                           (size_t)max);
        if (got >= 0 ||
            !gw_plat_socket_error_interrupt(gw_plat_socket_error()))
            break;
    }
    if (got < 0 &&
        gw_plat_socket_would_block(gw_plat_socket_error())) {
        free(buf);
        return gc_array(0, GC_BYTES);
    }
    if (got > 0) ((gc_str *)out.data)[0] = arena_copy(buf, got);
    free(buf);
    return out;
}

/* ---- v0.5: zlib/gzip (DEFLATE RFC 1951, zlib RFC 1950, gzip
 * RFC 1952), implemented here like the crypto above: the runtime
 * links no external library. Every entry point is recoverable:
 * [bytes] with one element on success, [] on any failure (corrupt
 * data, bad checksum, truncated input, trailing garbage, bad level,
 * negative/exceeded output cap, scratch out of memory). Decompress
 * output is capped by the caller (anti zip-bomb) and by a 1 GiB hard
 * ceiling; the scratch buffer never grows past the cap, and only the
 * exact result is copied into the arena. ---- */
#define GC_DEFLATE_MAX 1073741824LL

static gc_arr bytes_result(const unsigned char *buf, size_t len) {
    gc_arr result = gc_array(1, GC_BYTES);
    ((gc_str *)result.data)[0] = arena_copy((const char *)buf, (gc_int)len);
    return result;
}
static gc_arr bytes_failure(void) { return gc_array(0, GC_BYTES); }

static unsigned int crc32_table[256];
static void crc32_init_tables(void) {
    for (unsigned int i = 0; i < 256; ++i) {
        unsigned int c = i;
        for (int k = 0; k < 8; ++k) c = c & 1 ? 0xedb88320U ^ (c >> 1) : c >> 1;
        crc32_table[i] = c;
    }
}
static unsigned int crc32_of(const unsigned char *data, size_t len) {
    /* Once-call for the same reason as aes_init: a ready flag set
     * before the table is filled races with a second worker. */
    static gw_plat_once once = GW_PLAT_ONCE_INIT;
    gw_plat_once_call(&once, crc32_init_tables);
    unsigned int *table = crc32_table;
    unsigned int crc = 0xffffffffU;
    for (size_t i = 0; i < len; ++i) crc = table[(crc ^ data[i]) & 0xff] ^ (crc >> 8);
    return crc ^ 0xffffffffU;
}

static unsigned int adler32_of(const unsigned char *data, size_t len) {
    unsigned int a = 1, b = 0;
    while (len) {
        size_t chunk = len > 5552 ? 5552 : len;
        len -= chunk;
        while (chunk--) {
            a += *data++;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    return (b << 16) | a;
}

/* Inflate */
typedef struct {
    const unsigned char *data;
    size_t len;
    size_t pos; /* next byte to load into the bit buffer */
    unsigned int bitbuf;
    int bitcnt;
} BitReader;

static int br_bits(BitReader *br, int count) {
    while (br->bitcnt < count) {
        if (br->pos >= br->len) return -1;
        br->bitbuf |= (unsigned int)br->data[br->pos++] << br->bitcnt;
        br->bitcnt += 8;
    }
    int value = (int)(br->bitbuf & ((1U << count) - 1U));
    br->bitbuf >>= count;
    br->bitcnt -= count;
    return value;
}
static void br_align(BitReader *br) {
    int drop = br->bitcnt % 8;
    br->bitbuf >>= drop;
    br->bitcnt -= drop;
}
/* Byte offset of the first unconsumed byte; call after br_align. */
static size_t br_byte_pos(BitReader *br) { return br->pos - (size_t)(br->bitcnt / 8); }

typedef struct {
    unsigned short counts[16];
    unsigned short symbols[288];
    int max;
} Huff;

/* Build a canonical Huffman decoder. Returns 0, -1 if the lengths are
 * oversubscribed or (except for a single 1-bit code, which zlib also
 * accepts for a lone distance code) incomplete, or 1 if every length
 * is zero (the caller decides whether an empty table is usable). */
static int huff_build(Huff *huff, const unsigned char *lengths, int count) {
    memset(huff->counts, 0, sizeof huff->counts);
    huff->max = 0;
    int total = 0;
    for (int i = 0; i < count; ++i) {
        if (lengths[i] > 15) return -1;
        huff->counts[lengths[i]]++;
        if (lengths[i]) {
            total++;
            if (lengths[i] > huff->max) huff->max = lengths[i];
        }
    }
    if (!total) return 1;
    int left = 1;
    for (int len = 1; len <= 15; ++len) {
        left <<= 1;
        left -= huff->counts[len];
        if (left < 0) return -1;
    }
    if (left > 0 && !(total == 1 && huff->max == 1)) return -1;
    unsigned short offsets[16] = {0};
    for (int len = 1; len < 15; ++len)
        offsets[len + 1] = offsets[len] + huff->counts[len];
    for (int i = 0; i < count; ++i)
        if (lengths[i]) huff->symbols[offsets[lengths[i]]++] = (unsigned short)i;
    return 0;
}

static int huff_decode(BitReader *br, const Huff *huff) {
    int code = 0, first = 0, index = 0;
    for (int len = 1; len <= huff->max; ++len) {
        int bit = br_bits(br, 1);
        if (bit < 0) return -1;
        code |= bit;
        int count = huff->counts[len];
        if (code - first < count) return huff->symbols[index + code - first];
        index += count;
        first = (first + count) << 1;
        code <<= 1;
    }
    return -1;
}

typedef struct {
    unsigned char *buf;
    size_t len;
    size_t cap;
    size_t max;
} OutBuf;

static int out_reserve(OutBuf *out, size_t extra) {
    if (extra > out->max - out->len) return -1; /* would exceed the cap */
    size_t need = out->len + extra;
    if (need <= out->cap) return 0;
    size_t cap = out->cap ? out->cap : (out->max < 8192 ? out->max : 8192);
    if (!cap) cap = 1;
    while (cap < need) {
        size_t next = cap * 2;
        cap = next > out->max || next < cap ? out->max : next;
    }
    unsigned char *buf = realloc(out->buf, cap);
    if (!buf) return -1;
    out->buf = buf;
    out->cap = cap;
    return 0;
}
static int out_byte(OutBuf *out, unsigned char byte) {
    if (out_reserve(out, 1)) return -1;
    out->buf[out->len++] = byte;
    return 0;
}
static int out_bytes(OutBuf *out, const unsigned char *data, size_t len) {
    if (!len) return 0;
    if (out_reserve(out, len)) return -1;
    memcpy(out->buf + out->len, data, len);
    out->len += len;
    return 0;
}
static int out_match(OutBuf *out, size_t dist, size_t len) {
    if (!dist || dist > out->len) return -1;
    if (out_reserve(out, len)) return -1;
    for (size_t i = 0; i < len; ++i) {
        out->buf[out->len] = out->buf[out->len - dist];
        out->len++;
    }
    return 0;
}

static const unsigned short len_base[29] = {
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31,
    35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258};
static const unsigned char len_extra[29] = {
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2,
    3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0};
static const unsigned short dist_base[30] = {
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193,
    257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193,
    12289, 16385, 24577};
static const unsigned char dist_extra[30] = {
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6,
    7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13};

/* Inflate one DEFLATE stream into out (which may already hold earlier
 * gzip members; the cap covers the total). On success the reader is
 * byte-aligned just past the final block. */
static int inflate(BitReader *br, OutBuf *out) {
    for (;;) {
        int final = br_bits(br, 1);
        int type = br_bits(br, 2);
        if (final < 0 || type < 0 || type == 3) return -1;
        if (type == 0) {
            br_align(br);
            size_t at = br_byte_pos(br);
            if (br->len - at < 4) return -1;
            unsigned int len = br->data[at] | (br->data[at + 1] << 8);
            unsigned int nlen = br->data[at + 2] | (br->data[at + 3] << 8);
            if (len != (nlen ^ 0xffffU)) return -1;
            if (br->len - at - 4 < len) return -1;
            if (out_bytes(out, br->data + at + 4, len)) return -1;
            br->pos = at + 4 + len;
            br->bitbuf = 0;
            br->bitcnt = 0;
        } else {
            Huff lit, dist;
            if (type == 1) {
                unsigned char lit_len[288], dist_len[32];
                for (int i = 0; i < 288; ++i)
                    lit_len[i] = i < 144 ? 8 : i < 256 ? 9 : i < 280 ? 7 : 8;
                for (int i = 0; i < 32; ++i) dist_len[i] = 5;
                if (huff_build(&lit, lit_len, 288) || huff_build(&dist, dist_len, 32))
                    return -1;
            } else {
                int hlit = br_bits(br, 5);
                int hdist = br_bits(br, 5);
                int hclen = br_bits(br, 4);
                if (hlit < 0 || hdist < 0 || hclen < 0) return -1;
                hlit += 257;
                hdist += 1;
                hclen += 4;
                if (hlit > 286 || hdist > 32) return -1;
                static const unsigned char order[19] = {
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15};
                unsigned char clen[19] = {0};
                for (int i = 0; i < hclen; ++i) {
                    int value = br_bits(br, 3);
                    if (value < 0) return -1;
                    clen[order[i]] = (unsigned char)value;
                }
                Huff code;
                if (huff_build(&code, clen, 19)) return -1;
                unsigned char lengths[288 + 32] = {0};
                int total = hlit + hdist;
                int at = 0;
                while (at < total) {
                    int sym = huff_decode(br, &code);
                    if (sym < 0) return -1;
                    if (sym < 16) {
                        lengths[at++] = (unsigned char)sym;
                    } else if (sym == 16) {
                        if (!at) return -1;
                        int repeat = br_bits(br, 2);
                        if (repeat < 0) return -1;
                        repeat += 3;
                        if (repeat > total - at) return -1;
                        while (repeat--) {
                            lengths[at] = lengths[at - 1];
                            at++;
                        }
                    } else {
                        int repeat = br_bits(br, sym == 17 ? 3 : 7);
                        if (repeat < 0) return -1;
                        repeat += sym == 17 ? 3 : 11;
                        if (repeat > total - at) return -1;
                        at += repeat; /* lengths are already zero */
                    }
                }
                if (!lengths[256]) return -1; /* no end-of-block code */
                if (huff_build(&lit, lengths, hlit)) return -1;
                int dist_state = huff_build(&dist, lengths + hlit, hdist);
                if (dist_state < 0) return -1;
                if (dist_state > 0) dist.max = 0; /* no matches allowed */
            }
            for (;;) {
                int sym = huff_decode(br, &lit);
                if (sym < 0) return -1;
                if (sym < 256) {
                    if (out_byte(out, (unsigned char)sym)) return -1;
                } else if (sym == 256) {
                    break;
                } else {
                    if (sym > 285) return -1;
                    int slot = sym - 257;
                    int length = len_base[slot];
                    if (len_extra[slot]) {
                        int extra = br_bits(br, len_extra[slot]);
                        if (extra < 0) return -1;
                        length += extra;
                    }
                    int dsym = huff_decode(br, &dist);
                    if (dsym < 0 || dsym > 29) return -1;
                    int distance = dist_base[dsym];
                    if (dist_extra[dsym]) {
                        int extra = br_bits(br, dist_extra[dsym]);
                        if (extra < 0) return -1;
                        distance += extra;
                    }
                    if (out_match(out, (size_t)distance, (size_t)length)) return -1;
                }
            }
        }
        if (final) break;
    }
    br_align(br);
    return 0;
}

static int valid_cap(gc_int max_output) {
    return max_output >= 0 && max_output <= GC_DEFLATE_MAX;
}

gc_arr gc_zlib_decompress(gc_str data, gc_int max_output) {
    if (!valid_cap(max_output) || data.len < 8) return bytes_failure();
    const unsigned char *bytes = (const unsigned char *)data.data;
    unsigned int cmf = bytes[0], flg = bytes[1];
    if ((cmf & 0x0f) != 8 || (cmf >> 4) > 7) return bytes_failure();
    if (((cmf << 8) | flg) % 31 != 0) return bytes_failure();
    if (flg & 0x20) return bytes_failure(); /* preset dictionary: unsupported */
    BitReader br = {bytes, (size_t)data.len, 2, 0, 0};
    OutBuf out = {NULL, 0, 0, (size_t)max_output};
    if (inflate(&br, &out) || br_byte_pos(&br) + 4 != (size_t)data.len) {
        free(out.buf);
        return bytes_failure();
    }
    size_t at = br_byte_pos(&br);
    unsigned int adler = ((unsigned int)bytes[at] << 24) |
        ((unsigned int)bytes[at + 1] << 16) | ((unsigned int)bytes[at + 2] << 8) |
        bytes[at + 3];
    if (adler != adler32_of(out.buf, out.len)) {
        free(out.buf);
        return bytes_failure();
    }
    gc_arr result = bytes_result(out.buf, out.len);
    free(out.buf);
    return result;
}

gc_arr gc_gzip_decompress(gc_str data, gc_int max_output) {
    if (!valid_cap(max_output) || data.len < 20) return bytes_failure();
    const unsigned char *bytes = (const unsigned char *)data.data;
    size_t total = (size_t)data.len;
    size_t at = 0;
    OutBuf out = {NULL, 0, 0, (size_t)max_output};
    int members = 0;
    while (at < total) {
        size_t member_start = at;
        size_t member_len = out.len;
        if (total - at < 18 || bytes[at] != 0x1f || bytes[at + 1] != 0x8b ||
            bytes[at + 2] != 8 || (bytes[at + 3] & 0xe0)) {
            free(out.buf);
            return bytes_failure();
        }
        unsigned int flags = bytes[at + 3];
        at += 10;
        if (flags & 0x04) { /* FEXTRA */
            if (total - at < 2) { free(out.buf); return bytes_failure(); }
            unsigned int xlen = bytes[at] | (bytes[at + 1] << 8);
            at += 2;
            if (total - at < xlen) { free(out.buf); return bytes_failure(); }
            at += xlen;
        }
        for (int field = 0; field < 2; ++field) { /* FNAME, FCOMMENT */
            if (!(flags & (field ? 0x10 : 0x08))) continue;
            while (at < total && bytes[at]) at++;
            if (at >= total) { free(out.buf); return bytes_failure(); }
            at++; /* the NUL */
        }
        if (flags & 0x02) { /* FHCRC: low half of the header CRC32 */
            if (total - at < 2) { free(out.buf); return bytes_failure(); }
            unsigned int want = bytes[at] | (bytes[at + 1] << 8);
            if (want != (crc32_of(bytes + member_start, at - member_start) & 0xffff)) {
                free(out.buf);
                return bytes_failure();
            }
            at += 2;
        }
        BitReader br = {bytes, total, at, 0, 0};
        if (inflate(&br, &out)) {
            free(out.buf);
            return bytes_failure();
        }
        at = br_byte_pos(&br);
        if (total - at < 8) {
            free(out.buf);
            return bytes_failure();
        }
        unsigned int crc = (unsigned int)bytes[at] | ((unsigned int)bytes[at + 1] << 8) |
            ((unsigned int)bytes[at + 2] << 16) | ((unsigned int)bytes[at + 3] << 24);
        unsigned int isize = (unsigned int)bytes[at + 4] |
            ((unsigned int)bytes[at + 5] << 8) | ((unsigned int)bytes[at + 6] << 16) |
            ((unsigned int)bytes[at + 7] << 24);
        if (crc != crc32_of(out.buf ? out.buf + member_len : bytes, out.len - member_len) ||
            isize != (unsigned int)(out.len - member_len)) {
            free(out.buf);
            return bytes_failure();
        }
        at += 8;
        members++;
    }
    if (!members) {
        free(out.buf);
        return bytes_failure();
    }
    gc_arr result = bytes_result(out.buf, out.len);
    free(out.buf);
    return result;
}

/* Deflate: LZ77 hash chains + fixed Huffman, or stored blocks when
 * that is smaller (level 0 is always stored). Fixed Huffman keeps the
 * compressor small; ratio on text/node data is close to dynamic. */
typedef struct {
    unsigned char *buf;
    size_t len;
    size_t cap;
    unsigned int bitbuf;
    int bitcnt;
    int error;
} BitWriter;

static void bw_reserve(BitWriter *bw, size_t extra) {
    if (bw->error) return;
    if (extra > SIZE_MAX - bw->len) { bw->error = 1; return; }
    if (bw->len + extra <= bw->cap) return;
    size_t cap = bw->cap ? bw->cap : 8192;
    while (cap < bw->len + extra) {
        size_t next = cap * 2;
        if (next < cap) { bw->error = 1; return; }
        cap = next;
    }
    unsigned char *buf = realloc(bw->buf, cap);
    if (!buf) { bw->error = 1; return; }
    bw->buf = buf;
    bw->cap = cap;
}
static void bw_byte(BitWriter *bw, unsigned char byte) {
    bw_reserve(bw, 1);
    if (!bw->error) bw->buf[bw->len++] = byte;
}
static void bw_bits(BitWriter *bw, unsigned int value, int count) {
    bw->bitbuf |= value << bw->bitcnt;
    bw->bitcnt += count;
    while (bw->bitcnt >= 8) {
        bw_byte(bw, (unsigned char)(bw->bitbuf & 0xff));
        bw->bitbuf >>= 8;
        bw->bitcnt -= 8;
    }
}
static void bw_align(BitWriter *bw) {
    if (bw->bitcnt) bw_bits(bw, 0, 8 - bw->bitcnt);
}
/* Huffman codes are written most-significant bit first. */
static void bw_code(BitWriter *bw, unsigned int code, int count) {
    unsigned int reversed = 0;
    for (int i = 0; i < count; ++i) {
        reversed = (reversed << 1) | (code & 1U);
        code >>= 1;
    }
    bw_bits(bw, reversed, count);
}

static void fixed_codes(unsigned int lit_code[288], unsigned char lit_len[288],
                        unsigned int dist_code[32]) {
    for (int i = 0; i < 288; ++i)
        lit_len[i] = i < 144 ? 8 : i < 256 ? 9 : i < 280 ? 7 : 8;
    unsigned int code = 0;
    for (int len = 1; len <= 15; ++len) {
        for (int i = 0; i < 288; ++i)
            if (lit_len[i] == len) lit_code[i] = code++;
        code <<= 1;
    }
    for (int i = 0; i < 32; ++i) dist_code[i] = (unsigned int)i; /* 5 bits each */
}

static void emit_length(BitWriter *bw, const unsigned int lit_code[288],
                        const unsigned char lit_len[288], int length) {
    int slot = 28;
    if (length < 258) {
        slot = 0;
        while (slot < 27 && length >= len_base[slot + 1]) slot++;
    }
    bw_code(bw, lit_code[257 + slot], lit_len[257 + slot]);
    if (len_extra[slot])
        bw_bits(bw, (unsigned int)(length - len_base[slot]), len_extra[slot]);
}
static void emit_distance(BitWriter *bw, const unsigned int dist_code[32], int dist) {
    int slot = 0;
    while (slot < 29 && dist >= dist_base[slot + 1]) slot++;
    bw_code(bw, dist_code[slot], 5);
    if (dist_extra[slot])
        bw_bits(bw, (unsigned int)(dist - dist_base[slot]), dist_extra[slot]);
}

#define HASH_BITS 15
#define HASH_SIZE (1 << HASH_BITS)
static unsigned int hash3(const unsigned char *data) {
    unsigned int value = ((unsigned int)data[0] << 16) |
        ((unsigned int)data[1] << 8) | data[2];
    return (value * 2654435761U) >> (32 - HASH_BITS);
}

static int deflate_fixed(const unsigned char *data, size_t len, gc_int level,
                         BitWriter *bw) {
    unsigned int lit_code[288], dist_code[32];
    unsigned char lit_len[288];
    fixed_codes(lit_code, lit_len, dist_code);
    bw_bits(bw, 1, 1); /* BFINAL */
    bw_bits(bw, 1, 2); /* BTYPE=01 fixed Huffman */
    if (!len) {
        bw_code(bw, lit_code[256], lit_len[256]);
        bw_align(bw);
        return bw->error ? -1 : 0;
    }
    int *heads = malloc(sizeof(int) * HASH_SIZE);
    int *prev = malloc(sizeof(int) * len);
    if (!heads || !prev) {
        free(heads);
        free(prev);
        return -1;
    }
    for (int i = 0; i < HASH_SIZE; ++i) heads[i] = -1;
    int max_chain = level <= 1 ? 4 : level <= 3 ? 16 : level <= 5 ? 64 :
        level == 6 ? 128 : level <= 8 ? 256 : 1024;
    size_t pos = 0;
    while (pos < len) {
        int best_len = 0, best_dist = 0;
        size_t room = len - pos;
        if (room >= 3) {
            int candidate = heads[hash3(data + pos)];
            int chain = max_chain;
            int limit = room > 258 ? 258 : (int)room;
            while (candidate >= 0 && pos - (size_t)candidate <= 32768 && chain-- > 0) {
                /* Quick reject on the byte past the current best. */
                if (best_len < limit &&
                    data[candidate + best_len] == data[pos + best_len]) {
                    int match = 0;
                    while (match < limit && data[candidate + match] == data[pos + match])
                        match++;
                    if (match > best_len) {
                        best_len = match;
                        best_dist = (int)(pos - (size_t)candidate);
                        if (match >= limit) break;
                    }
                }
                candidate = prev[candidate];
            }
        }
        if (best_len >= 3 && level >= 2 && best_len < 258 && pos + 1 < len) {
            /* Lazy: a longer match one byte later wins over this one.
             * Insert pos first so the lookahead can reference it. */
            if (pos + 2 < len) {
                unsigned int hash = hash3(data + pos);
                prev[pos] = heads[hash];
                heads[hash] = (int)pos;
            }
            size_t next_room = len - pos - 1;
            int next_best = 0;
            if (next_room >= 3) {
                int candidate = heads[hash3(data + pos + 1)];
                int chain = max_chain;
                int limit = next_room > 258 ? 258 : (int)next_room;
                while (candidate >= 0 && pos + 1 - (size_t)candidate <= 32768 &&
                       chain-- > 0) {
                    if (next_best < limit &&
                        data[candidate + next_best] == data[pos + 1 + next_best]) {
                        int match = 0;
                        while (match < limit &&
                               data[candidate + match] == data[pos + 1 + match])
                            match++;
                        if (match > next_best) {
                            next_best = match;
                            if (match >= limit) break;
                        }
                    }
                    candidate = prev[candidate];
                }
            }
            if (next_best > best_len) {
                bw_code(bw, lit_code[data[pos]], lit_len[data[pos]]);
                pos++;
                continue; /* pos was already inserted above */
            }
            /* Take the match at pos; it is already inserted, insert
             * the rest of its span below. */
            emit_length(bw, lit_code, lit_len, best_len);
            emit_distance(bw, dist_code, best_dist);
            for (size_t i = pos + 1; i < pos + (size_t)best_len; ++i) {
                if (i + 2 < len) {
                    unsigned int hash = hash3(data + i);
                    prev[i] = heads[hash];
                    heads[hash] = (int)i;
                }
            }
            pos += (size_t)best_len;
            continue;
        }
        if (best_len >= 3) {
            emit_length(bw, lit_code, lit_len, best_len);
            emit_distance(bw, dist_code, best_dist);
            for (size_t i = pos; i < pos + (size_t)best_len; ++i) {
                if (i + 2 < len) {
                    unsigned int hash = hash3(data + i);
                    prev[i] = heads[hash];
                    heads[hash] = (int)i;
                }
            }
            pos += (size_t)best_len;
        } else {
            bw_code(bw, lit_code[data[pos]], lit_len[data[pos]]);
            if (pos + 2 < len) {
                unsigned int hash = hash3(data + pos);
                prev[pos] = heads[hash];
                heads[hash] = (int)pos;
            }
            pos++;
        }
        if (bw->error) break;
    }
    free(heads);
    free(prev);
    if (bw->error) return -1;
    bw_code(bw, lit_code[256], lit_len[256]);
    bw_align(bw);
    return bw->error ? -1 : 0;
}

static int deflate_stored(const unsigned char *data, size_t len, BitWriter *bw) {
    size_t pos = 0;
    do {
        size_t chunk = len - pos > 65535 ? 65535 : len - pos;
        bw_bits(bw, pos + chunk >= len ? 1 : 0, 1); /* BFINAL */
        bw_bits(bw, 0, 2);                          /* BTYPE=00 */
        bw_align(bw);
        bw_byte(bw, (unsigned char)(chunk & 0xff));
        bw_byte(bw, (unsigned char)((chunk >> 8) & 0xff));
        bw_byte(bw, (unsigned char)(~chunk & 0xff));
        bw_byte(bw, (unsigned char)((~chunk >> 8) & 0xff));
        bw_reserve(bw, chunk);
        if (!bw->error && chunk) {
            memcpy(bw->buf + bw->len, data + pos, chunk);
            bw->len += chunk;
        }
        pos += chunk;
    } while (pos < len);
    return bw->error ? -1 : 0;
}

/* Raw DEFLATE stream in scratch memory; caller frees. */
static unsigned char *deflate_raw(const unsigned char *data, size_t len,
                                  gc_int level, size_t *out_len) {
    BitWriter bw = {NULL, 0, 0, 0, 0, 0};
    if (level == 0) {
        if (deflate_stored(data, len, &bw)) {
            free(bw.buf);
            return NULL;
        }
    } else {
        if (deflate_fixed(data, len, level, &bw)) {
            free(bw.buf);
            return NULL;
        }
        size_t stored = len + 5 * (len / 65535 + 1);
        if (len && bw.len >= stored) {
            /* Incompressible: stored blocks are smaller and exact. */
            free(bw.buf);
            BitWriter stored_bw = {NULL, 0, 0, 0, 0, 0};
            if (deflate_stored(data, len, &stored_bw)) {
                free(stored_bw.buf);
                return NULL;
            }
            bw = stored_bw;
        }
    }
    *out_len = bw.len;
    return bw.buf;
}

static int valid_level(gc_int level) { return level >= 0 && level <= 9; }

gc_arr gc_zlib_compress(gc_str data, gc_int level) {
    if (!valid_level(level) || data.len > GC_DEFLATE_MAX) return bytes_failure();
    size_t raw_len = 0;
    unsigned char *raw = deflate_raw((const unsigned char *)data.data,
                                     (size_t)data.len, level, &raw_len);
    if (!raw) return bytes_failure();
    unsigned char *out = malloc(raw_len + 6);
    if (!out) {
        free(raw);
        return bytes_failure();
    }
    /* CMF=0x78 (32 KiB window); FLEVEL from the level, FCHECK fixed. */
    unsigned int flevel = level < 2 ? 0 : level < 6 ? 1 : level == 6 ? 2 : 3;
    unsigned int header = (0x78U << 8) | (flevel << 6);
    header |= 31 - (header % 31);
    out[0] = (unsigned char)(header >> 8);
    out[1] = (unsigned char)header;
    memcpy(out + 2, raw, raw_len);
    unsigned int adler = adler32_of((const unsigned char *)data.data, (size_t)data.len);
    out[raw_len + 2] = (unsigned char)(adler >> 24);
    out[raw_len + 3] = (unsigned char)(adler >> 16);
    out[raw_len + 4] = (unsigned char)(adler >> 8);
    out[raw_len + 5] = (unsigned char)adler;
    free(raw);
    gc_arr result = bytes_result(out, raw_len + 6);
    free(out);
    return result;
}

gc_arr gc_gzip_compress(gc_str data, gc_int level) {
    if (!valid_level(level) || data.len > GC_DEFLATE_MAX) return bytes_failure();
    size_t raw_len = 0;
    unsigned char *raw = deflate_raw((const unsigned char *)data.data,
                                     (size_t)data.len, level, &raw_len);
    if (!raw) return bytes_failure();
    unsigned char *out = malloc(raw_len + 18);
    if (!out) {
        free(raw);
        return bytes_failure();
    }
    /* Deterministic header: no name/comment, mtime 0, OS unknown. */
    static const unsigned char header[10] = {0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff};
    memcpy(out, header, 10);
    memcpy(out + 10, raw, raw_len);
    unsigned int crc = crc32_of((const unsigned char *)data.data, (size_t)data.len);
    unsigned int isize = (unsigned int)data.len;
    for (int i = 0; i < 4; ++i) {
        out[raw_len + 10 + i] = (unsigned char)(crc >> (8 * i));
        out[raw_len + 14 + i] = (unsigned char)(isize >> (8 * i));
    }
    free(raw);
    gc_arr result = bytes_result(out, raw_len + 18);
    free(out);
    return result;
}

/* ===== v0.8 stdlib ===== */
/* gw_stdlib.c -- proposed stdlib 0.7.0 body, isolated from gw.c.
 * Uses only the public gw.h API. Static gw.c helpers (width, make_str,
 * arena_copy, scratch_alloc) are duplicated as needed with an std_
 * prefix; when merged into gw.c, replace them with the originals and
 * delete the duplicates. Scratch malloc here is CHECKED (NULL gives a
 * recoverable error), unlike gw.c scratch_alloc which aborts R004:
 * external input must not crash a bot just because a temporary
 * allocation failed. Values returned to programs stay in the arena
 * (gc_sb_finish/gc_array/gc_record). */
#include <limits.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#if !defined(_WIN32)
#include <strings.h>
#endif

/* ---------- basic helpers ---------- */
static size_t std_width(int tag) {
    switch (tag) {
    case GC_BOOL: return sizeof(gc_bool);
    case GC_FLOAT: return sizeof(gc_float);
    case GC_STR:
    case GC_BYTES: return sizeof(gc_str);
    case GC_ARR: return sizeof(gc_arr);
    case GC_REC:
    case GC_MAP: return sizeof(void *);
    default: return sizeof(gc_int); /* INT and RANGES */
    }
}
static gc_str std_view(const char *data, gc_int len) {
    return gc_string(data, len); /* cap 0, cp computed again: correct */
}
static gc_str std_copy(const char *data, gc_int len) {
    gc_sb sb;
    gc_sb_init(&sb);
    gc_sb_append(&sb, data, len);
    return gc_sb_finish(&sb);
}
static gc_arr std_empty_arr(int tag, void *aux) {
    gc_arr a = gc_array(0, tag);
    a.aux = aux;
    return a;
}
/* Wrap one value as [T] (the decrypt_try pattern). */
static gc_arr std_wrap_slot(gc_slot v, int tag, void *aux) {
    gc_arr a = gc_array(1, tag);
    a.aux = aux;
    memcpy(a.data, &v, std_width(tag));
    return a;
}
static gc_arr std_wrap_str(gc_str s) {
    gc_slot v; memset(&v, 0, sizeof v); v.s = s;
    return std_wrap_slot(v, GC_STR, NULL);
}
static gc_arr std_wrap_int(gc_int n) {
    gc_slot v; memset(&v, 0, sizeof v); v.i = n;
    return std_wrap_slot(v, GC_INT, NULL);
}
static gc_arr std_wrap_float(gc_float f) {
    gc_slot v; memset(&v, 0, sizeof v); v.f = f;
    return std_wrap_slot(v, GC_FLOAT, NULL);
}
static gc_arr std_wrap_rec(gc_rec r) {
    gc_slot v; memset(&v, 0, sizeof v); v.r = r;
    return std_wrap_slot(v, GC_REC, NULL);
}
static gc_arr std_wrap_arr(gc_arr inner) {
    gc_slot v; memset(&v, 0, sizeof v); v.a = inner;
    return std_wrap_slot(v, GC_ARR, NULL);
}
static void *std_malloc(size_t bytes) { return malloc(bytes ? bytes : 1); }
static int std_is_space(unsigned char c) {
    return c == ' ' || c == '\t' || c == '\r' || c == '\n' || c == '\v' || c == '\f';
}

/* ---------- text ---------- */
gc_str gc_trim_left(gc_str s) {
    gc_int i = 0;
    while (i < s.len && std_is_space((unsigned char)s.data[i])) ++i;
    return std_view(s.data + i, s.len - i);
}
gc_str gc_trim_right(gc_str s) {
    gc_int n = s.len;
    while (n > 0 && std_is_space((unsigned char)s.data[n - 1])) --n;
    return std_view(s.data, n);
}
gc_str gc_trim(gc_str s) { return gc_trim_right(gc_trim_left(s)); }

gc_str gc_trim_chars(gc_str s, gc_str cutset) {
    if (!cutset.len) return s;
    unsigned char in[256];
    memset(in, 0, sizeof in);
    for (gc_int i = 0; i < cutset.len; ++i) in[(unsigned char)cutset.data[i]] = 1;
    gc_int lo = 0, hi = s.len;
    while (lo < hi && in[(unsigned char)s.data[lo]]) ++lo;
    while (hi > lo && in[(unsigned char)s.data[hi - 1]]) --hi;
    return std_view(s.data + lo, hi - lo);
}

static gc_str std_case(gc_str s, int upper) {
    gc_sb sb;
    gc_sb_init(&sb);
    /* Copy unchanged runs so large strings stay fast. */
    gc_int run = 0;
    for (gc_int i = 0; i < s.len; ++i) {
        unsigned char c = (unsigned char)s.data[i];
        unsigned char d = c;
        if (upper && c >= 'a' && c <= 'z') d = (unsigned char)(c - 'a' + 'A');
        if (!upper && c >= 'A' && c <= 'Z') d = (unsigned char)(c - 'A' + 'a');
        if (d != c) {
            gc_sb_append(&sb, s.data + run, i - run);
            gc_sb_append(&sb, (const char *)&d, 1);
            run = i + 1;
        }
    }
    gc_sb_append(&sb, s.data + run, s.len - run);
    return gc_sb_finish(&sb);
}
gc_str gc_lower(gc_str s) { return std_case(s, 0); }
gc_str gc_upper(gc_str s) { return std_case(s, 1); }

gc_arr gc_split_limit(gc_str s, gc_str sep, gc_int max_parts) {
    if (!sep.len || s.len > GC_STD_MAX_TEXT) return std_empty_arr(GC_STR, NULL);
    gc_int limit = max_parts > 0 ? max_parts : GC_STD_MAX_PARTS;
    if (limit > GC_STD_MAX_PARTS) limit = GC_STD_MAX_PARTS;
    /* Count first in scratch so the result array is exact-sized. */
    gc_int cap = 16, n = 0;
    gc_str *parts = std_malloc(sizeof(gc_str) * (size_t)cap);
    if (!parts) return std_empty_arr(GC_STR, NULL);
    gc_int start = 0;
    for (;;) {
        gc_int at = -1;
        /* Explicit limit: the rest goes in the last part. Without an
         * explicit limit, exceeding GC_STD_MAX_PARTS is an error
         * (below), not silently joined. */
        if (max_parts <= 0 || n + 1 < limit) {
            for (gc_int i = start; i + sep.len <= s.len; ++i) {
                if (memcmp(s.data + i, sep.data, (size_t)sep.len) == 0) { at = i; break; }
            }
        }
        gc_int end = at >= 0 ? at : s.len;
        if (n == cap) {
            gc_str *next = realloc(parts, sizeof(gc_str) * (size_t)cap * 2);
            if (!next) { free(parts); return std_empty_arr(GC_STR, NULL); }
            parts = next;
            cap *= 2;
        }
        parts[n++] = std_view(s.data + start, end - start);
        if (at < 0) break;
        if (n >= GC_STD_MAX_PARTS) { free(parts); return std_empty_arr(GC_STR, NULL); }
        start = at + sep.len;
    }
    gc_arr out = gc_array(n, GC_STR);
    memcpy(out.data, parts, sizeof(gc_str) * (size_t)n);
    free(parts);
    return out;
}
gc_arr gc_split(gc_str s, gc_str sep) { return gc_split_limit(s, sep, 0); }

gc_arr gc_split_ws(gc_str s) {
    if (s.len > GC_STD_MAX_TEXT) return std_empty_arr(GC_STR, NULL);
    gc_int cap = 16, n = 0;
    gc_str *parts = std_malloc(sizeof(gc_str) * (size_t)cap);
    if (!parts) return std_empty_arr(GC_STR, NULL);
    gc_int i = 0;
    while (i < s.len) {
        while (i < s.len && std_is_space((unsigned char)s.data[i])) ++i;
        if (i >= s.len) break;
        gc_int start = i;
        while (i < s.len && !std_is_space((unsigned char)s.data[i])) ++i;
        if (n >= GC_STD_MAX_PARTS) { free(parts); return std_empty_arr(GC_STR, NULL); }
        if (n == cap) {
            gc_str *next = realloc(parts, sizeof(gc_str) * (size_t)cap * 2);
            if (!next) { free(parts); return std_empty_arr(GC_STR, NULL); }
            parts = next;
            cap *= 2;
        }
        parts[n++] = std_view(s.data + start, i - start);
    }
    gc_arr out = gc_array(n, GC_STR);
    if (n) memcpy(out.data, parts, sizeof(gc_str) * (size_t)n);
    free(parts);
    return out;
}

gc_arr gc_join_try(gc_arr parts, gc_str sep) {
    if (parts.tag != GC_STR && parts.tag != GC_BYTES)
        return std_empty_arr(GC_STR, NULL);
    gc_int total = 0, cp = 0;
    for (gc_int i = 0; i < parts.len; ++i) {
        gc_str p = ((gc_str *)parts.data)[i];
        if (p.len < 0 || total > GC_STD_MAX_TEXT - p.len)
            return std_empty_arr(GC_STR, NULL);
        total += p.len; cp += p.cp;
        if (i && sep.len > 0) {
            if (total > GC_STD_MAX_TEXT - sep.len)
                return std_empty_arr(GC_STR, NULL);
            total += sep.len; cp += sep.cp;
        }
    }
    char *buf = allocate(total + 1), *dst = buf;
    for (gc_int i = 0; i < parts.len; ++i) {
        gc_str p = ((gc_str *)parts.data)[i];
        if (i && sep.len) { memcpy(dst, sep.data, sep.len); dst += sep.len; }
        if (p.len) { memcpy(dst, p.data, p.len); dst += p.len; }
    }
    return std_wrap_str(make_str(buf, total, 0, cp));
}
gc_int gc_count_substr(gc_str s, gc_str part) {
    if (!part.len || part.len > s.len) return 0;
    gc_int n = 0, last = s.len - part.len, i = 0;
    while (i <= last) {
        const char *hit =
            memchr(s.data + i, (unsigned char)part.data[0],
                   (size_t)(last - i + 1));
        if (!hit) break;
        i = (gc_int)(hit - s.data);
        if (part.len == 1 ||
            memcmp(s.data + i + 1, part.data + 1,
                   (size_t)(part.len - 1)) == 0) {
            ++n;
            i += part.len;
        } else ++i;
    }
    return n;
}

gc_arr gc_replace_try(gc_str s, gc_str from, gc_str to, gc_int max_count) {
    if (!from.len || s.len > GC_STD_MAX_TEXT) return std_empty_arr(GC_STR, NULL);
    gc_sb sb;
    gc_sb_init(&sb);
    gc_int done = 0, run = 0, i = 0;
    while (i + from.len <= s.len) {
        if ((max_count < 0 || done < max_count) &&
            memcmp(s.data + i, from.data, (size_t)from.len) == 0) {
            if (done >= GC_STD_MAX_REPLACE ||
                sb.len + (i - run) + to.len > GC_STD_MAX_TEXT) {
                free(sb.buf);
                return std_empty_arr(GC_STR, NULL);
            }
            gc_sb_append(&sb, s.data + run, i - run);
            gc_sb_append_str(&sb, to);
            ++done;
            i += from.len;
            run = i;
        } else ++i;
    }
    if (sb.len + (s.len - run) > GC_STD_MAX_TEXT) {
        free(sb.buf);
        return std_empty_arr(GC_STR, NULL);
    }
    gc_sb_append(&sb, s.data + run, s.len - run);
    return std_wrap_str(gc_sb_finish(&sb));
}

gc_arr gc_str_repeat_try(gc_str s, gc_int n) {
    if (n < 0) return std_empty_arr(GC_STR, NULL);
    if (s.len && n > GC_STD_MAX_REPEAT / s.len) return std_empty_arr(GC_STR, NULL);
    gc_sb sb;
    gc_sb_init(&sb);
    for (gc_int i = 0; i < n; ++i) gc_sb_append_str(&sb, s);
    return std_wrap_str(gc_sb_finish(&sb));
}

gc_arr gc_parse_int_try(gc_str s) {
    if (!s.len || s.len > 32) return std_empty_arr(GC_INT, NULL);
    gc_int i = 0;
    int neg = 0;
    if (s.data[0] == '+' || s.data[0] == '-') { neg = s.data[0] == '-'; i = 1; }
    if (i >= s.len) return std_empty_arr(GC_INT, NULL);
    gc_int value = 0; /* accumulate negatively, like gc_parse_int */
    for (; i < s.len; ++i) {
        unsigned char c = (unsigned char)s.data[i];
        if (c < '0' || c > '9') return std_empty_arr(GC_INT, NULL);
        if (value < (LLONG_MIN + (c - '0')) / 10) return std_empty_arr(GC_INT, NULL);
        value = value * 10 - (c - '0');
    }
    if (!neg) {
        if (value == LLONG_MIN) return std_empty_arr(GC_INT, NULL);
        value = -value;
    }
    return std_wrap_int(value);
}

gc_arr gc_parse_float_try(gc_str s) {
    if (!s.len || s.len > 512) return std_empty_arr(GC_FLOAT, NULL);
    for (gc_int i = 0; i < s.len; ++i) {
        unsigned char c = (unsigned char)s.data[i];
        if (std_is_space(c) || c == 0) return std_empty_arr(GC_FLOAT, NULL);
    }
    char buf[513];
    memcpy(buf, s.data, (size_t)s.len);
    buf[s.len] = 0;
    const char *word = buf + (buf[0] == '+' || buf[0] == '-' ? 1 : 0);
    if (!gw_plat_strncasecmp(word, "inf", 3) || !gw_plat_strncasecmp(word, "nan", 3))
        return std_empty_arr(GC_FLOAT, NULL);
    char *end = NULL;
    double v = strtod(buf, &end);
    if (end == buf || *end || isinf(v) || isnan(v))
        return std_empty_arr(GC_FLOAT, NULL);
    return std_wrap_float(v);
}

/* ---------- format ---------- */
/* One placeholder: {} / {<10} / {>10} / {^10} / {0>5} / {name}.
 * Returns the specification length (including braces) or -1. */
static gc_int std_fmt_spec(gc_str fmt, gc_int at, char *align, gc_int *width,
                           char *fill, gc_str *name) {
    *align = 0; *width = 0; *fill = ' '; name->data = NULL; name->len = 0;
    gc_int i = at + 1;
    if (i < fmt.len && fmt.data[i] == '}') return 2;
    /* name: [A-Za-z_][A-Za-z0-9_]* */
    unsigned char c0 = i < fmt.len ? (unsigned char)fmt.data[i] : 0;
    if ((c0 >= 'a' && c0 <= 'z') || (c0 >= 'A' && c0 <= 'Z') || c0 == '_') {
        gc_int start = i;
        while (i < fmt.len) {
            unsigned char c = (unsigned char)fmt.data[i];
            if (!((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
                  (c >= '0' && c <= '9') || c == '_')) break;
            ++i;
        }
        if (i < fmt.len && fmt.data[i] == '}') {
            *name = std_view(fmt.data + start, i - start);
            return i - at + 1;
        }
        return -1;
    }
    /* [fill]align width */
    if (i + 1 < fmt.len &&
        (fmt.data[i + 1] == '<' || fmt.data[i + 1] == '>' || fmt.data[i + 1] == '^') &&
        fmt.data[i] != '{' && fmt.data[i] != '}' &&
        !(fmt.data[i] >= '0' && fmt.data[i] <= '9' && fmt.data[i] != '0')) {
        *fill = fmt.data[i];
        *align = fmt.data[i + 1];
        i += 2;
    } else if (i < fmt.len &&
               (fmt.data[i] == '<' || fmt.data[i] == '>' || fmt.data[i] == '^')) {
        *align = fmt.data[i];
        ++i;
    } else return -1;
    if (i >= fmt.len || fmt.data[i] < '0' || fmt.data[i] > '9') return -1;
    gc_int w = 0;
    while (i < fmt.len && fmt.data[i] >= '0' && fmt.data[i] <= '9') {
        w = w * 10 + (fmt.data[i] - '0');
        if (w > GC_STD_MAX_FMT_WIDTH) return -1;
        ++i;
    }
    if (i >= fmt.len || fmt.data[i] != '}') return -1;
    *width = w;
    return i - at + 1;
}

static int std_sb_put(gc_sb *sb, const char *data, gc_int len) {
    if (len < 0 || sb->len + len > GC_STD_MAX_TEXT) return 0;
    gc_sb_append(sb, data, len);
    return 1;
}
static int std_fmt_put_arg(gc_sb *sb, gc_str arg, char align, gc_int width, char fill) {
    gc_int pad = width > arg.cp ? width - arg.cp : 0;
    gc_int left = align == '>' ? pad : align == '^' ? pad / 2 : 0;
    gc_int right = pad - left;
    for (gc_int i = 0; i < left; ++i) if (!std_sb_put(sb, &fill, 1)) return 0;
    if (!std_sb_put(sb, arg.data, arg.len)) return 0;
    for (gc_int i = 0; i < right; ++i) if (!std_sb_put(sb, &fill, 1)) return 0;
    return 1;
}

gc_arr gc_format_try(gc_str fmt, gc_arr args) {
    if (fmt.len > GC_STD_MAX_TEXT || (args.tag != GC_STR && args.tag != GC_BYTES))
        return std_empty_arr(GC_STR, NULL);
    gc_sb sb;
    gc_sb_init(&sb);
    gc_int used = 0, run = 0, i = 0;
    while (i < fmt.len) {
        if (fmt.data[i] == '{' && i + 1 < fmt.len && fmt.data[i + 1] == '{') {
            if (!std_sb_put(&sb, fmt.data + run, i - run) ||
                !std_sb_put(&sb, "{", 1)) goto fail;
            i += 2; run = i;
        } else if (fmt.data[i] == '}' && i + 1 < fmt.len && fmt.data[i + 1] == '}') {
            if (!std_sb_put(&sb, fmt.data + run, i - run) ||
                !std_sb_put(&sb, "}", 1)) goto fail;
            i += 2; run = i;
        } else if (fmt.data[i] == '{') {
            char align, fill;
            gc_int width;
            gc_str name;
            gc_int spec = std_fmt_spec(fmt, i, &align, &width, &fill, &name);
            if (spec < 0 || name.len || used >= args.len) goto fail;
            if (!std_sb_put(&sb, fmt.data + run, i - run) ||
                !std_fmt_put_arg(&sb, ((gc_str *)args.data)[used++], align, width, fill))
                goto fail;
            i += spec; run = i;
        } else if (fmt.data[i] == '}') goto fail;
        else ++i;
    }
    if (used != args.len) goto fail;
    if (!std_sb_put(&sb, fmt.data + run, fmt.len - run)) goto fail;
    return std_wrap_str(gc_sb_finish(&sb));
fail:
    free(sb.buf);
    return std_empty_arr(GC_STR, NULL);
}

gc_arr gc_format_map_try(gc_str fmt, gc_map *args) {
    if (!args || fmt.len > GC_STD_MAX_TEXT) return std_empty_arr(GC_STR, NULL);
    gc_sb sb;
    gc_sb_init(&sb);
    gc_int run = 0, i = 0;
    while (i < fmt.len) {
        if (fmt.data[i] == '{' && i + 1 < fmt.len && fmt.data[i + 1] == '{') {
            if (!std_sb_put(&sb, fmt.data + run, i - run) ||
                !std_sb_put(&sb, "{", 1)) goto fail;
            i += 2; run = i;
        } else if (fmt.data[i] == '}' && i + 1 < fmt.len && fmt.data[i + 1] == '}') {
            if (!std_sb_put(&sb, fmt.data + run, i - run) ||
                !std_sb_put(&sb, "}", 1)) goto fail;
            i += 2; run = i;
        } else if (fmt.data[i] == '{') {
            char align, fill;
            gc_int width;
            gc_str name;
            gc_int spec = std_fmt_spec(fmt, i, &align, &width, &fill, &name);
            if (spec < 0 || !name.len || !gc_map_has(args, name)) goto fail;
            gc_slot v = gc_map_get_or(args, name, (gc_slot){0});
            if (!std_sb_put(&sb, fmt.data + run, i - run) ||
                !std_fmt_put_arg(&sb, v.s, align, width, fill)) goto fail;
            i += spec; run = i;
        } else if (fmt.data[i] == '}') goto fail;
        else ++i;
    }
    if (!std_sb_put(&sb, fmt.data + run, fmt.len - run)) goto fail;
    return std_wrap_str(gc_sb_finish(&sb));
fail:
    free(sb.buf);
    return std_empty_arr(GC_STR, NULL);
}

/* ---------- generic arrays ---------- */
static gc_slot std_elem(gc_arr a, gc_int i) {
    gc_slot v;
    memset(&v, 0, sizeof v);
    if (a.tag == GC_RANGE) v.i = gc_get_int(a, i);
    else memcpy(&v, (char *)a.data + i * (gc_int)std_width(a.tag), std_width(a.tag));
    return v;
}
static int std_elem_tag(gc_arr a) { return a.tag == GC_RANGE ? GC_INT : a.tag; }

/* Copy an array (ranges materialized) to a new arena array. */
static int std_materialize(gc_arr a, gc_int cap, gc_arr *out) {
    if (a.len < 0 || a.len > cap) return 0;
    gc_arr r = gc_array(a.len, std_elem_tag(a));
    r.aux = a.aux;
    for (gc_int i = 0; i < a.len; ++i) {
        gc_slot v = std_elem(a, i);
        memcpy((char *)r.data + i * (gc_int)std_width(r.tag), &v, std_width(r.tag));
    }
    *out = r;
    return 1;
}

static int std_cmp_slot(gc_slot x, gc_slot y, int tag) {
    switch (tag) {
    case GC_BOOL: return (x.b > y.b) - (x.b < y.b);
    case GC_FLOAT: {
        int xn = isnan(x.f), yn = isnan(y.f);
        if (xn || yn) return xn == yn ? 0 : xn ? 1 : -1; /* NaN last */
        return (x.f > y.f) - (x.f < y.f);
    }
    case GC_STR:
    case GC_BYTES: {
        gc_int n = x.s.len < y.s.len ? x.s.len : y.s.len;
        int c = n ? memcmp(x.s.data, y.s.data, (size_t)n) : 0;
        if (c) return c < 0 ? -1 : 1;
        return (x.s.len > y.s.len) - (x.s.len < y.s.len);
    }
    default: return (x.i > y.i) - (x.i < y.i);
    }
}

/* Stable mergesort in checked scratch; qsort is not stable and its
 * comparator would need a global for the tag. */
static int std_mergesort(char *base, char *tmp, gc_int n, size_t w, int tag) {
    if (n < 2) return 1;
    gc_int mid = n / 2;
    if (!std_mergesort(base, tmp, mid, w, tag)) return 0;
    if (!std_mergesort(base + mid * (gc_int)w, tmp, n - mid, w, tag)) return 0;
    memcpy(tmp, base, (size_t)n * w);
    gc_int i = 0, j = mid, k = 0;
    while (i < mid && j < n) {
        gc_slot x, y;
        memset(&x, 0, sizeof x); memset(&y, 0, sizeof y);
        memcpy(&x, tmp + i * (gc_int)w, w);
        memcpy(&y, tmp + j * (gc_int)w, w);
        if (std_cmp_slot(x, y, tag) <= 0) {
            memcpy(base + k++ * (gc_int)w, tmp + i++ * (gc_int)w, w);
        } else {
            memcpy(base + k++ * (gc_int)w, tmp + j++ * (gc_int)w, w);
        }
    }
    while (i < mid) { memcpy(base + k++ * (gc_int)w, tmp + i++ * (gc_int)w, w); }
    while (j < n) { memcpy(base + k++ * (gc_int)w, tmp + j++ * (gc_int)w, w); }
    return 1;
}

gc_arr gc_sort_try(gc_arr a) {
    int tag = std_elem_tag(a);
    if (tag != GC_INT && tag != GC_FLOAT && tag != GC_BOOL &&
        tag != GC_STR && tag != GC_BYTES)
        return std_empty_arr(GC_ARR, NULL);
    gc_arr out;
    if (!std_materialize(a, GC_STD_MAX_SORT, &out))
        return std_empty_arr(GC_ARR, NULL);
    if (out.len > 1) {
        char *tmp = std_malloc((size_t)out.len * std_width(tag));
        if (!tmp) return std_empty_arr(GC_ARR, NULL);
        std_mergesort((char *)out.data, tmp, out.len, std_width(tag), tag);
        free(tmp);
    }
    return std_wrap_arr(out);
}

gc_arr gc_reverse_try(gc_arr a) {
    gc_arr out;
    if (!std_materialize(a, GC_STD_MAX_SORT, &out))
        return std_empty_arr(GC_ARR, NULL);
    size_t w = std_width(out.tag);
    char swap[sizeof(gc_arr)]; /* widest element: gc_arr/gc_str */
    for (gc_int i = 0, j = out.len - 1; i < j; ++i, --j) {
        memcpy(swap, (char *)out.data + i * (gc_int)w, w);
        memcpy((char *)out.data + i * (gc_int)w, (char *)out.data + j * (gc_int)w, w);
        memcpy((char *)out.data + j * (gc_int)w, swap, w);
    }
    return std_wrap_arr(out);
}

gc_arr gc_unique_try(gc_arr a) {
    int tag = std_elem_tag(a);
    if (a.len < 0 || a.len > GC_STD_MAX_UNIQUE) return std_empty_arr(GC_ARR, NULL);
    gc_arr out = gc_array(a.len, tag);
    out.aux = a.aux;
    gc_int n = 0;
    for (gc_int i = 0; i < a.len; ++i) {
        gc_slot v = std_elem(a, i);
        int seen = 0;
        for (gc_int j = 0; j < n && !seen; ++j) {
            gc_slot u;
            memset(&u, 0, sizeof u);
            memcpy(&u, (char *)out.data + j * (gc_int)std_width(tag), std_width(tag));
            seen = gc_slot_eq(u, v, tag, a.aux);
        }
        if (!seen) {
            memcpy((char *)out.data + n * (gc_int)std_width(tag), &v, std_width(tag));
            ++n;
        }
    }
    out.len = n;
    return std_wrap_arr(out);
}

gc_int gc_arr_find(gc_arr a, gc_slot elem, int elem_tag) {
    if (elem_tag != std_elem_tag(a)) return -1;
    if (a.tag == GC_RANGE) {
        /* O(1): ranges can be i64-long; do not loop. */
        if (elem.i >= a.first &&
            (uint64_t)elem.i - (uint64_t)a.first < (uint64_t)a.len)
            return (gc_int)((uint64_t)elem.i - (uint64_t)a.first);
        return -1;
    }
    for (gc_int i = 0; i < a.len; ++i)
        if (gc_slot_eq(std_elem(a, i), elem, elem_tag, a.aux)) return i;
    return -1;
}
gc_bool gc_arr_contains(gc_arr a, gc_slot elem, int elem_tag) {
    return gc_arr_find(a, elem, elem_tag) >= 0;
}
gc_int gc_arr_count(gc_arr a, gc_slot elem, int elem_tag) {
    if (elem_tag != std_elem_tag(a)) return 0;
    if (a.tag == GC_RANGE) return gc_arr_find(a, elem, elem_tag) >= 0 ? 1 : 0;
    gc_int n = 0;
    for (gc_int i = 0; i < a.len; ++i)
        n += gc_slot_eq(std_elem(a, i), elem, elem_tag, a.aux) ? 1 : 0;
    return n;
}

/* ---------- JSON ---------- */
static gc_rec std_json_new(gc_int kind) {
    gc_rec j = gc_record(GC_JSON_SLOTS);
    j[0].i = kind;
    j[4].s = std_view("", 0);
    j[5].a = std_empty_arr(GC_REC, NULL);
    j[6].m = gc_map_new(GC_REC, NULL);
    return j;
}
gc_rec gc_json_null(void) { return std_json_new(GC_JSON_NULL); }
gc_rec gc_json_bool(gc_bool v) { gc_rec j = std_json_new(GC_JSON_BOOL); j[1].b = v; return j; }
gc_rec gc_json_int(gc_int v) { gc_rec j = std_json_new(GC_JSON_INT); j[2].i = v; return j; }
gc_rec gc_json_float(gc_float v) { gc_rec j = std_json_new(GC_JSON_FLOAT); j[3].f = v; return j; }
gc_rec gc_json_str(gc_str v) { gc_rec j = std_json_new(GC_JSON_STR); j[4].s = v; return j; }
gc_rec gc_json_array(void) { return std_json_new(GC_JSON_ARR); }
gc_rec gc_json_object(void) { return std_json_new(GC_JSON_OBJ); }

gc_int gc_json_kind(gc_rec j) { return j ? j[0].i : -1; }
gc_bool gc_json_is_null(gc_rec j) { return j && j[0].i == GC_JSON_NULL; }
gc_bool gc_json_push(gc_rec arr, gc_rec value) {
    if (!arr || !value || arr[0].i != GC_JSON_ARR) return 0;
    if (arr[5].a.len >= GC_STD_MAX_JSON_NODES) return 0;
    arr[5].a = gc_append(arr[5].a, &value, GC_REC);
    return 1;
}
gc_bool gc_json_set(gc_rec obj, gc_str key, gc_rec value) {
    if (!obj || !value || obj[0].i != GC_JSON_OBJ) return 0;
    if (key.len > GC_STD_MAX_JSON_STR) return 0;
    if (!gc_map_has(obj[6].m, key) && gc_map_len(obj[6].m) >= GC_STD_MAX_JSON_NODES)
        return 0;
    gc_slot v; memset(&v, 0, sizeof v); v.r = value;
    gc_map_set(obj[6].m, key, v);
    return 1;
}
gc_str gc_json_as_str_or(gc_rec j, gc_str fallback) {
    return j && j[0].i == GC_JSON_STR ? j[4].s : fallback;
}
gc_int gc_json_as_int_or(gc_rec j, gc_int fallback) {
    if (!j) return fallback;
    if (j[0].i == GC_JSON_INT) return j[2].i;
    if (j[0].i == GC_JSON_FLOAT && isfinite(j[3].f) &&
        j[3].f >= -9223372036854775808.0 && j[3].f < 9223372036854775808.0)
        return (gc_int)j[3].f;
    return fallback;
}
gc_float gc_json_as_float_or(gc_rec j, gc_float fallback) {
    if (!j) return fallback;
    if (j[0].i == GC_JSON_FLOAT) return j[3].f;
    if (j[0].i == GC_JSON_INT) return (gc_float)j[2].i;
    return fallback;
}
gc_bool gc_json_as_bool_or(gc_rec j, gc_bool fallback) {
    return j && j[0].i == GC_JSON_BOOL ? j[1].b : fallback;
}
gc_arr gc_json_get(gc_rec obj, gc_str key) {
    if (!obj || obj[0].i != GC_JSON_OBJ || !gc_map_has(obj[6].m, key))
        return std_empty_arr(GC_REC, NULL);
    return std_wrap_rec(gc_map_get_or(obj[6].m, key, (gc_slot){0}).r);
}
gc_arr gc_json_at(gc_rec arr, gc_int index) {
    if (!arr || arr[0].i != GC_JSON_ARR || index < 0 || index >= arr[5].a.len)
        return std_empty_arr(GC_REC, NULL);
    return std_wrap_rec(((gc_rec *)arr[5].a.data)[index]);
}
gc_int gc_json_len(gc_rec j) {
    if (!j) return -1;
    if (j[0].i == GC_JSON_ARR) return j[5].a.len;
    if (j[0].i == GC_JSON_OBJ) return gc_map_len(j[6].m);
    return -1;
}
gc_arr gc_json_keys(gc_rec j) {
    if (!j || j[0].i != GC_JSON_OBJ) return std_empty_arr(GC_STR, NULL);
    return gc_map_keys(j[6].m);
}

/* UTF-8 strict: reject overlong, surrogates, > U+10FFFF, truncated. */
static int std_utf8_valid(const char *data, gc_int len) {
    gc_int i = 0;
    while (i < len) {
        unsigned char c = (unsigned char)data[i];
        if (c < 0x80) { ++i; continue; }
        uint32_t cp;
        gc_int extra;
        if ((c & 0xe0) == 0xc0) { cp = c & 0x1f; extra = 1; if (cp < 2) return 0; }
        else if ((c & 0xf0) == 0xe0) { cp = c & 0x0f; extra = 2; }
        else if ((c & 0xf8) == 0xf0) { cp = c & 0x07; extra = 3; if (cp > 4) return 0; }
        else return 0;
        if (i + extra >= len) return 0;
        for (gc_int k = 1; k <= extra; ++k) {
            unsigned char d = (unsigned char)data[i + k];
            if ((d & 0xc0) != 0x80) return 0;
            cp = (cp << 6) | (d & 0x3f);
        }
        if (extra == 2 && cp < 0x800) return 0;
        if (extra == 3 && cp < 0x10000) return 0;
        if (cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff)) return 0;
        i += extra + 1;
    }
    return 1;
}
static void std_utf8_encode(gc_sb *sb, uint32_t cp) {
    char buf[4];
    int n;
    if (cp < 0x80) { buf[0] = (char)cp; n = 1; }
    else if (cp < 0x800) {
        buf[0] = (char)(0xc0 | (cp >> 6)); buf[1] = (char)(0x80 | (cp & 0x3f)); n = 2;
    } else if (cp < 0x10000) {
        buf[0] = (char)(0xe0 | (cp >> 12)); buf[1] = (char)(0x80 | ((cp >> 6) & 0x3f));
        buf[2] = (char)(0x80 | (cp & 0x3f)); n = 3;
    } else {
        buf[0] = (char)(0xf0 | (cp >> 18)); buf[1] = (char)(0x80 | ((cp >> 12) & 0x3f));
        buf[2] = (char)(0x80 | ((cp >> 6) & 0x3f)); buf[3] = (char)(0x80 | (cp & 0x3f)); n = 4;
    }
    gc_sb_append(sb, buf, n);
}

typedef struct {
    const char *data;
    gc_int len;
    gc_int pos;
    gc_int nodes;
    int failed;
} JsonParser;

static void std_json_ws(JsonParser *p) {
    while (p->pos < p->len) {
        char c = p->data[p->pos];
        if (c == ' ' || c == '\t' || c == '\n' || c == '\r') ++p->pos;
        else break;
    }
}
static int std_hex4(JsonParser *p, uint32_t *out) {
    if (p->pos + 4 > p->len) return 0;
    uint32_t v = 0;
    for (int i = 0; i < 4; ++i) {
        char c = p->data[p->pos + i];
        v <<= 4;
        if (c >= '0' && c <= '9') v |= (uint32_t)(c - '0');
        else if (c >= 'a' && c <= 'f') v |= (uint32_t)(c - 'a' + 10);
        else if (c >= 'A' && c <= 'F') v |= (uint32_t)(c - 'A' + 10);
        else return 0;
    }
    p->pos += 4;
    *out = v;
    return 1;
}
/* JSON string at the opening quote; arena result, failure when bad. */
static gc_str std_json_parse_string(JsonParser *p) {
    gc_sb sb;
    gc_sb_init(&sb);
    ++p->pos; /* opening quote */
    gc_int run = p->pos;
    for (;;) {
        if (p->pos >= p->len) goto fail;
        unsigned char c = (unsigned char)p->data[p->pos];
        if (c == '"') {
            gc_sb_append(&sb, p->data + run, p->pos - run);
            ++p->pos;
            break;
        }
        if (c < 0x20) goto fail; /* controls must be escaped */
        if (c != '\\') { ++p->pos; continue; }
        gc_sb_append(&sb, p->data + run, p->pos - run);
        ++p->pos;
        if (p->pos >= p->len) goto fail;
        char e = p->data[p->pos++];
        switch (e) {
        case '"': gc_sb_append(&sb, "\"", 1); break;
        case '\\': gc_sb_append(&sb, "\\", 1); break;
        case '/': gc_sb_append(&sb, "/", 1); break;
        case 'b': gc_sb_append(&sb, "\b", 1); break;
        case 'f': gc_sb_append(&sb, "\f", 1); break;
        case 'n': gc_sb_append(&sb, "\n", 1); break;
        case 'r': gc_sb_append(&sb, "\r", 1); break;
        case 't': gc_sb_append(&sb, "\t", 1); break;
        case 'u': {
            uint32_t cp;
            if (!std_hex4(p, &cp)) goto fail;
            if (cp >= 0xd800 && cp <= 0xdbff) {
                uint32_t lo;
                if (p->pos + 2 > p->len || p->data[p->pos] != '\\' ||
                    p->data[p->pos + 1] != 'u') goto fail;
                p->pos += 2;
                if (!std_hex4(p, &lo) || lo < 0xdc00 || lo > 0xdfff) goto fail;
                cp = 0x10000 + ((cp - 0xd800) << 10) + (lo - 0xdc00);
            } else if (cp >= 0xdc00 && cp <= 0xdfff) goto fail;
            std_utf8_encode(&sb, cp);
            break;
        }
        default: goto fail;
        }
        if (sb.len > GC_STD_MAX_JSON_STR) goto fail;
        run = p->pos;
    }
    if (sb.len > GC_STD_MAX_JSON_STR || !std_utf8_valid(sb.buf, sb.len)) goto fail;
    return gc_sb_finish(&sb);
fail:
    free(sb.buf);
    p->failed = 1;
    return std_view("", 0);
}

static gc_rec std_json_parse_value(JsonParser *p, gc_int depth);

static gc_rec std_json_parse_number(JsonParser *p) {
    gc_int start = p->pos;
    if (p->pos < p->len && p->data[p->pos] == '-') ++p->pos;
    if (p->pos >= p->len) goto fail;
    if (p->data[p->pos] == '0') ++p->pos;
    else if (p->data[p->pos] >= '1' && p->data[p->pos] <= '9') {
        while (p->pos < p->len && p->data[p->pos] >= '0' && p->data[p->pos] <= '9')
            ++p->pos;
    } else goto fail;
    int is_float = 0;
    if (p->pos < p->len && p->data[p->pos] == '.') {
        is_float = 1;
        ++p->pos;
        if (p->pos >= p->len || p->data[p->pos] < '0' || p->data[p->pos] > '9')
            goto fail;
        while (p->pos < p->len && p->data[p->pos] >= '0' && p->data[p->pos] <= '9')
            ++p->pos;
    }
    if (p->pos < p->len && (p->data[p->pos] == 'e' || p->data[p->pos] == 'E')) {
        is_float = 1;
        ++p->pos;
        if (p->pos < p->len && (p->data[p->pos] == '+' || p->data[p->pos] == '-'))
            ++p->pos;
        if (p->pos >= p->len || p->data[p->pos] < '0' || p->data[p->pos] > '9')
            goto fail;
        while (p->pos < p->len && p->data[p->pos] >= '0' && p->data[p->pos] <= '9')
            ++p->pos;
    }
    gc_str text = std_view(p->data + start, p->pos - start);
    if (!is_float) {
        gc_arr v = gc_parse_int_try(text);
        if (v.len) return gc_json_int(((gc_int *)v.data)[0]);
        /* Too large for i64: fall back to float below. */
    }
    {
        gc_arr v = gc_parse_float_try(text);
        if (!v.len) goto fail;
        return gc_json_float(((gc_float *)v.data)[0]);
    }
fail:
    p->failed = 1;
    return NULL;
}

static gc_rec std_json_parse_value(JsonParser *p, gc_int depth) {
    if (depth > GC_STD_MAX_JSON_DEPTH || ++p->nodes > GC_STD_MAX_JSON_NODES) {
        p->failed = 1;
        return NULL;
    }
    std_json_ws(p);
    if (p->pos >= p->len) { p->failed = 1; return NULL; }
    char c = p->data[p->pos];
    if (c == '{') {
        ++p->pos;
        gc_rec obj = gc_json_object();
        std_json_ws(p);
        if (p->pos < p->len && p->data[p->pos] == '}') { ++p->pos; return obj; }
        for (;;) {
            std_json_ws(p);
            if (p->pos >= p->len || p->data[p->pos] != '"') { p->failed = 1; return NULL; }
            gc_str key = std_json_parse_string(p);
            if (p->failed) return NULL;
            std_json_ws(p);
            if (p->pos >= p->len || p->data[p->pos] != ':') { p->failed = 1; return NULL; }
            ++p->pos;
            gc_rec value = std_json_parse_value(p, depth + 1);
            if (p->failed) return NULL;
            if (!gc_json_set(obj, key, value)) { p->failed = 1; return NULL; }
            std_json_ws(p);
            if (p->pos < p->len && p->data[p->pos] == ',') { ++p->pos; continue; }
            if (p->pos < p->len && p->data[p->pos] == '}') { ++p->pos; return obj; }
            p->failed = 1;
            return NULL;
        }
    }
    if (c == '[') {
        ++p->pos;
        gc_rec arr = gc_json_array();
        std_json_ws(p);
        if (p->pos < p->len && p->data[p->pos] == ']') { ++p->pos; return arr; }
        for (;;) {
            gc_rec value = std_json_parse_value(p, depth + 1);
            if (p->failed) return NULL;
            if (!gc_json_push(arr, value)) { p->failed = 1; return NULL; }
            std_json_ws(p);
            if (p->pos < p->len && p->data[p->pos] == ',') { ++p->pos; continue; }
            if (p->pos < p->len && p->data[p->pos] == ']') { ++p->pos; return arr; }
            p->failed = 1;
            return NULL;
        }
    }
    if (c == '"') {
        gc_str s = std_json_parse_string(p);
        if (p->failed) return NULL;
        return gc_json_str(s);
    }
    if (c == '-' || (c >= '0' && c <= '9')) return std_json_parse_number(p);
    if (p->len - p->pos >= 4 && memcmp(p->data + p->pos, "true", 4) == 0) {
        p->pos += 4;
        return gc_json_bool(1);
    }
    if (p->len - p->pos >= 5 && memcmp(p->data + p->pos, "false", 5) == 0) {
        p->pos += 5;
        return gc_json_bool(0);
    }
    if (p->len - p->pos >= 4 && memcmp(p->data + p->pos, "null", 4) == 0) {
        p->pos += 4;
        return gc_json_null();
    }
    p->failed = 1;
    return NULL;
}

gc_arr gc_json_parse(gc_str text) {
    if (text.len < 0 || text.len > GC_STD_MAX_JSON_IN)
        return std_empty_arr(GC_REC, NULL);
    JsonParser p = { text.data, text.len, 0, 0, 0 };
    gc_rec value = std_json_parse_value(&p, 0);
    if (p.failed) return std_empty_arr(GC_REC, NULL);
    std_json_ws(&p);
    if (p.pos != p.len) return std_empty_arr(GC_REC, NULL);
    return std_wrap_rec(value);
}

static int std_json_quote_into(gc_sb *sb, gc_str s) {
    if (s.len > GC_STD_MAX_JSON_STR || !std_utf8_valid(s.data, s.len)) return 0;
    if (sb->len + s.len + 2 > GC_STD_MAX_JSON_OUT) return 0;
    gc_sb_append(sb, "\"", 1);
    gc_int run = 0;
    for (gc_int i = 0; i < s.len; ++i) {
        unsigned char c = (unsigned char)s.data[i];
        const char *esc = NULL;
        char ubuf[8];
        switch (c) {
        case '"': esc = "\\\""; break;
        case '\\': esc = "\\\\"; break;
        case '\b': esc = "\\b"; break;
        case '\f': esc = "\\f"; break;
        case '\n': esc = "\\n"; break;
        case '\r': esc = "\\r"; break;
        case '\t': esc = "\\t"; break;
        default:
            if (c < 0x20) {
                snprintf(ubuf, sizeof ubuf, "\\u%04x", c);
                esc = ubuf;
            }
        }
        if (esc) {
            gc_sb_append(sb, s.data + run, i - run);
            gc_sb_append(sb, esc, (gc_int)strlen(esc));
            run = i + 1;
            if (sb->len > GC_STD_MAX_JSON_OUT) return 0;
        }
    }
    gc_sb_append(sb, s.data + run, s.len - run);
    gc_sb_append(sb, "\"", 1);
    return sb->len <= GC_STD_MAX_JSON_OUT;
}

gc_arr gc_json_quote_try(gc_str s) {
    gc_sb sb;
    gc_sb_init(&sb);
    if (!std_json_quote_into(&sb, s)) {
        free(sb.buf);
        return std_empty_arr(GC_STR, NULL);
    }
    return std_wrap_str(gc_sb_finish(&sb));
}

static int std_json_stringify_into(gc_sb *sb, gc_rec j, gc_int depth, gc_int *nodes) {
    if (!j || depth > GC_STD_MAX_JSON_DEPTH || ++*nodes > GC_STD_MAX_JSON_NODES)
        return 0;
    if (sb->len > GC_STD_MAX_JSON_OUT) return 0;
    char buf[48];
    switch (j[0].i) {
    case GC_JSON_NULL: gc_sb_append(sb, "null", 4); break;
    case GC_JSON_BOOL: gc_sb_append(sb, j[1].b ? "true" : "false", j[1].b ? 4 : 5); break;
    case GC_JSON_INT:
        snprintf(buf, sizeof buf, "%lld", j[2].i);
        gc_sb_append(sb, buf, (gc_int)strlen(buf));
        break;
    case GC_JSON_FLOAT: {
        if (!isfinite(j[3].f)) return 0;
        /* %.17g round-trips exactly; gc_from_float %.15g can shift values. */
        snprintf(buf, sizeof buf, "%.17g", j[3].f);
        gc_sb_append(sb, buf, (gc_int)strlen(buf));
        if (!strpbrk(buf, ".eE")) gc_sb_append(sb, ".0", 2);
        break;
    }
    case GC_JSON_STR:
        if (!std_json_quote_into(sb, j[4].s)) return 0;
        break;
    case GC_JSON_ARR: {
        gc_sb_append(sb, "[", 1);
        for (gc_int i = 0; i < j[5].a.len; ++i) {
            if (i) gc_sb_append(sb, ",", 1);
            if (!std_json_stringify_into(sb, ((gc_rec *)j[5].a.data)[i], depth + 1, nodes))
                return 0;
        }
        gc_sb_append(sb, "]", 1);
        break;
    }
    case GC_JSON_OBJ: {
        gc_sb_append(sb, "{", 1);
        gc_arr keys = gc_map_keys(j[6].m);
        for (gc_int i = 0; i < keys.len; ++i) {
            if (i) gc_sb_append(sb, ",", 1);
            gc_str key = ((gc_str *)keys.data)[i];
            if (!std_json_quote_into(sb, key)) return 0;
            gc_sb_append(sb, ":", 1);
            gc_rec value = gc_map_get_or(j[6].m, key, (gc_slot){0}).r;
            if (!std_json_stringify_into(sb, value, depth + 1, nodes)) return 0;
        }
        gc_sb_append(sb, "}", 1);
        break;
    }
    default: return 0;
    }
    return sb->len <= GC_STD_MAX_JSON_OUT;
}

gc_arr gc_json_stringify_try(gc_rec j) {
    gc_sb sb;
    gc_sb_init(&sb);
    gc_int nodes = 0;
    if (!std_json_stringify_into(&sb, j, 0, &nodes)) {
        free(sb.buf);
        return std_empty_arr(GC_STR, NULL);
    }
    return std_wrap_str(gc_sb_finish(&sb));
}

/* ---------- date/time ---------- */
/* Civil-from-days (Howard Hinnant's algorithm), proleptic Gregorian,
 * day 0 = 1970-01-01. Floor division for negative values. */
static gc_int std_floor_div(gc_int a, gc_int b) {
    gc_int q = a / b;
    if ((a % b != 0) && ((a < 0) != (b < 0))) --q;
    return q;
}
static int std_is_leap(gc_int y) {
    return (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
}
static gc_int std_days_in_month(gc_int y, gc_int m) {
    static const gc_int days[] = {31,28,31,30,31,30,31,31,30,31,30,31};
    if (m == 2 && std_is_leap(y)) return 29;
    return days[m - 1];
}
/* Split epoch+offset; 0 when the offset is out of range/overflows. */
static int std_date_split(gc_int epoch, gc_int offset_min,
                          gc_int *year, gc_int *month, gc_int *day,
                          gc_int *hour, gc_int *minute, gc_int *second,
                          gc_int *weekday, gc_int *yearday) {
    if (offset_min < -720 || offset_min > 840) return 0;
    __int128 shifted = (__int128)epoch + (__int128)offset_min * 60;
    if (shifted > (__int128)LLONG_MAX || shifted < (__int128)LLONG_MIN) return 0;
    gc_int t = (gc_int)shifted;
    gc_int days = std_floor_div(t, 86400);
    gc_int secs = t - days * 86400;
    *hour = secs / 3600;
    *minute = (secs % 3600) / 60;
    *second = secs % 60;
    *weekday = ((days % 7) + 11) % 7; /* 1970-01-01 Thursday (4) */
    gc_int z = days + 719468;
    gc_int era = std_floor_div(z, 146097);
    gc_int doe = z - era * 146097;                        /* [0, 146096] */
    gc_int yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    gc_int y = yoe + era * 400;
    gc_int doy = doe - (365 * yoe + yoe / 4 - yoe / 100); /* Mar 1 = 0 */
    gc_int mp = (5 * doy + 2) / 153;                      /* Mar=0..Feb=11 */
    *day = doy - (153 * mp + 2) / 5 + 1;
    *month = mp + (mp < 10 ? 3 : -9);
    *year = y + (*month <= 2);
    /* yearday: days since Jan 1 of the same year. */
    gc_int before = 0;
    for (gc_int m = 1; m < *month; ++m) before += std_days_in_month(*year, m);
    *yearday = before + *day;
    return 1;
}

gc_arr gc_date_parts_try(gc_int epoch_sec, gc_int offset_min) {
    gc_int y, mo, d, h, mi, s, wd, yd;
    if (!std_date_split(epoch_sec, offset_min, &y, &mo, &d, &h, &mi, &s, &wd, &yd))
        return std_empty_arr(GC_REC, NULL);
    gc_rec r = gc_record(GC_DATETIME_SLOTS);
    r[0].i = y; r[1].i = mo; r[2].i = d; r[3].i = h;
    r[4].i = mi; r[5].i = s; r[6].i = wd; r[7].i = yd;
    return std_wrap_rec(r);
}

gc_arr gc_epoch_from_parts(gc_int year, gc_int month, gc_int day,
                           gc_int hour, gc_int minute, gc_int second,
                           gc_int offset_min) {
    if (offset_min < -720 || offset_min > 840) return std_empty_arr(GC_INT, NULL);
    if (month < 1 || month > 12 || day < 1 || day > std_days_in_month(year, month))
        return std_empty_arr(GC_INT, NULL);
    if (hour < 0 || hour > 23 || minute < 0 || minute > 59 ||
        second < 0 || second > 59)
        return std_empty_arr(GC_INT, NULL);
    gc_int y = year - (month <= 2);
    gc_int era = std_floor_div(y, 400);
    gc_int yoe = y - era * 400;
    gc_int mp = month + (month > 2 ? -3 : 9);
    gc_int doy = (153 * mp + 2) / 5 + day - 1;
    gc_int doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    __int128 days = (__int128)era * 146097 + doe - 719468;
    __int128 epoch = days * 86400 + hour * 3600 + minute * 60 + second -
                     (__int128)offset_min * 60;
    if (epoch > (__int128)LLONG_MAX || epoch < (__int128)LLONG_MIN)
        return std_empty_arr(GC_INT, NULL);
    return std_wrap_int((gc_int)epoch);
}

gc_arr gc_iso8601_try(gc_int epoch_sec, gc_int offset_min) {
    gc_int y, mo, d, h, mi, s, wd, yd;
    if (!std_date_split(epoch_sec, offset_min, &y, &mo, &d, &h, &mi, &s, &wd, &yd))
        return std_empty_arr(GC_STR, NULL);
    if (y < 1 || y > 9999) return std_empty_arr(GC_STR, NULL);
    char buf[160];
    gc_int ao = offset_min < 0 ? -offset_min : offset_min;
    snprintf(buf, sizeof buf, "%04lld-%02lld-%02lldT%02lld:%02lld:%02lld%c%02lld:%02lld",
             y, mo, d, h, mi, s, offset_min < 0 ? '-' : '+', ao / 60, ao % 60);
    return std_wrap_str(std_copy(buf, (gc_int)strlen(buf)));
}

gc_arr gc_date_format_try(gc_int epoch_sec, gc_int offset_min, gc_str fmt) {
    gc_int y, mo, d, h, mi, s, wd, yd;
    if (fmt.len > 4096 ||
        !std_date_split(epoch_sec, offset_min, &y, &mo, &d, &h, &mi, &s, &wd, &yd))
        return std_empty_arr(GC_STR, NULL);
    if (y < 1 || y > 9999) return std_empty_arr(GC_STR, NULL);
    gc_sb sb;
    gc_sb_init(&sb);
    for (gc_int i = 0; i < fmt.len; ++i) {
        if (fmt.data[i] != '%') {
            gc_sb_append(&sb, fmt.data + i, 1);
            continue;
        }
        if (++i >= fmt.len) goto fail;
        char buf[24];
        gc_int ao = offset_min < 0 ? -offset_min : offset_min;
        switch (fmt.data[i]) {
        case 'Y': snprintf(buf, sizeof buf, "%04lld", y); break;
        case 'm': snprintf(buf, sizeof buf, "%02lld", mo); break;
        case 'd': snprintf(buf, sizeof buf, "%02lld", d); break;
        case 'H': snprintf(buf, sizeof buf, "%02lld", h); break;
        case 'M': snprintf(buf, sizeof buf, "%02lld", mi); break;
        case 'S': snprintf(buf, sizeof buf, "%02lld", s); break;
        case 'z':
            snprintf(buf, sizeof buf, "%c%02lld%02lld",
                     offset_min < 0 ? '-' : '+', ao / 60, ao % 60);
            break;
        case '%': snprintf(buf, sizeof buf, "%%"); break;
        default: goto fail;
        }
        gc_sb_append(&sb, buf, (gc_int)strlen(buf));
        if (sb.len > GC_STD_MAX_TEXT) goto fail;
    }
    return std_wrap_str(gc_sb_finish(&sb));
fail:
    free(sb.buf);
    return std_empty_arr(GC_STR, NULL);
}

gc_str gc_duration_str(gc_int seconds) {
    int neg = seconds < 0;
    /* LLONG_MIN: take magnitude as unsigned. */
    uint64_t t = neg ? (uint64_t)(-(seconds + 1)) + 1 : (uint64_t)seconds;
    uint64_t days = t / 86400;
    uint64_t h = (t % 86400) / 3600, mi = (t % 3600) / 60, s = t % 60;
    char buf[48];
    if (days)
        snprintf(buf, sizeof buf, "%s%llud %02llu:%02llu:%02llu",
                 neg ? "-" : "", (unsigned long long)days,
                 (unsigned long long)h, (unsigned long long)mi,
                 (unsigned long long)s);
    else
        snprintf(buf, sizeof buf, "%s%02llu:%02llu:%02llu",
                 neg ? "-" : "", (unsigned long long)h,
                 (unsigned long long)mi, (unsigned long long)s);
    return std_copy(buf, (gc_int)strlen(buf));
}

/* ---------- math ---------- */
gc_float gc_sqrt(gc_float x) { return sqrt(x); }
gc_float gc_pow(gc_float x, gc_float y) { return pow(x, y); }
gc_float gc_exp(gc_float x) { return exp(x); }
gc_float gc_log(gc_float x) { return log(x); }
gc_float gc_log10(gc_float x) { return log10(x); }
gc_float gc_sin(gc_float x) { return sin(x); }
gc_float gc_cos(gc_float x) { return cos(x); }
gc_float gc_tan(gc_float x) { return tan(x); }
gc_float gc_asin(gc_float x) { return asin(x); }
gc_float gc_acos(gc_float x) { return acos(x); }
gc_float gc_atan(gc_float x) { return atan(x); }
gc_float gc_atan2(gc_float y, gc_float x) { return atan2(y, x); }
gc_float gc_floor(gc_float x) { return floor(x); }
gc_float gc_ceil(gc_float x) { return ceil(x); }
gc_float gc_round(gc_float x) { return round(x); }
gc_float gc_trunc(gc_float x) { return trunc(x); }
gc_float gc_fabs(gc_float x) { return fabs(x); }
gc_float gc_hypot(gc_float x, gc_float y) { return hypot(x, y); }
gc_bool gc_is_nan(gc_float x) { return isnan(x); }
gc_bool gc_is_inf(gc_float x) { return isinf(x); }
gc_bool gc_is_finite(gc_float x) { return isfinite(x); }
gc_float gc_clamp_float(gc_float x, gc_float lo, gc_float hi) {
    if (lo > hi) { gc_float t = lo; lo = hi; hi = t; }
    return x < lo ? lo : x > hi ? hi : x; /* NaN passes through as-is */
}
gc_int gc_clamp_int(gc_int x, gc_int lo, gc_int hi) {
    if (lo > hi) { gc_int t = lo; lo = hi; hi = t; }
    return x < lo ? lo : x > hi ? hi : x;
}
gc_int gc_abs_int(gc_int x) { return x < 0 && x != LLONG_MIN ? -x : x; }
gc_int gc_gcd(gc_int a, gc_int b) {
    uint64_t x = a < 0 ? (uint64_t)(-(a + 1)) + 1 : (uint64_t)a;
    uint64_t y = b < 0 ? (uint64_t)(-(b + 1)) + 1 : (uint64_t)b;
    while (y) { uint64_t r = x % y; x = y; y = r; }
    /* gcd(LLONG_MIN,0) = 2^63 does not fit: saturate to LLONG_MAX. */
    return x > (uint64_t)LLONG_MAX ? LLONG_MAX : (gc_int)x;
}
gc_arr gc_lcm_try(gc_int a, gc_int b) {
    if (!a || !b) return std_wrap_int(0);
    gc_int g = gc_gcd(a, b);
    __int128 v = (__int128)(a / g) * b;
    if (v < 0) v = -v;
    if (v > (__int128)LLONG_MAX) return std_empty_arr(GC_INT, NULL);
    return std_wrap_int((gc_int)v);
}
gc_arr gc_pow_int_try(gc_int base, gc_int exp) {
    if (exp < 0) return std_empty_arr(GC_INT, NULL);
    __int128 result = 1, b = base;
    gc_int e = exp;
    while (e) {
        if (e & 1) {
            result *= b;
            if (result > (__int128)LLONG_MAX || result < (__int128)LLONG_MIN)
                return std_empty_arr(GC_INT, NULL);
        }
        e >>= 1;
        if (e) {
            b *= b;
            if (b > (__int128)LLONG_MAX || b < (__int128)LLONG_MIN) {
                /* The base overflows but remaining bits may be zero:
                 * only fail when a 1 bit is still left. */
                if (e) return std_empty_arr(GC_INT, NULL);
            }
        }
    }
    return std_wrap_int((gc_int)result);
}

/* ---------- random ---------- */
static int std_rand_u64(uint64_t *out) {
    return gw_plat_random_bytes(out, sizeof *out) == 0;
}
/* Uniform values in [0, span), span>0, unbiased rejection sampling. */
static int std_rand_below(uint64_t span, uint64_t *out) {
    if (span == 1) { *out = 0; return 1; }
    uint64_t limit = (uint64_t)(-(int64_t)span) % span; /* 2^64 mod span */
    for (int tries = 0; tries < 128; ++tries) {
        uint64_t v;
        if (!std_rand_u64(&v)) return 0;
        if (v >= limit) { *out = v % span; return 1; }
    }
    return 0; /* practically impossible; do not loop forever */
}
gc_arr gc_rand_int_try(gc_int lo, gc_int hi) {
    if (lo > hi) return std_empty_arr(GC_INT, NULL);
    uint64_t span = (uint64_t)hi - (uint64_t)lo + 1; /* 0 = whole i64 */
    uint64_t draw;
    if (span == 0) {
        if (!std_rand_u64(&draw)) return std_empty_arr(GC_INT, NULL);
        return std_wrap_int((gc_int)draw);
    }
    if (!std_rand_below(span, &draw)) return std_empty_arr(GC_INT, NULL);
    return std_wrap_int((gc_int)((uint64_t)lo + draw));
}
gc_arr gc_rand_float_try(void) {
    uint64_t v;
    if (!std_rand_u64(&v)) return std_empty_arr(GC_FLOAT, NULL);
    return std_wrap_float((gc_float)(v >> 11) * (1.0 / 9007199254740992.0));
}
gc_arr gc_shuffle_try(gc_arr a) {
    gc_arr out;
    if (!std_materialize(a, GC_STD_MAX_SORT, &out))
        return std_empty_arr(GC_ARR, NULL);
    size_t w = std_width(out.tag);
    char swap[sizeof(gc_arr)];
    for (gc_int i = out.len - 1; i > 0; --i) {
        uint64_t j;
        if (!std_rand_below((uint64_t)i + 1, &j))
            return std_empty_arr(GC_ARR, NULL);
        if ((gc_int)j != i) {
            memcpy(swap, (char *)out.data + i * (gc_int)w, w);
            memcpy((char *)out.data + i * (gc_int)w,
                   (char *)out.data + (gc_int)j * (gc_int)w, w);
            memcpy((char *)out.data + (gc_int)j * (gc_int)w, swap, w);
        }
    }
    return std_wrap_arr(out);
}
gc_arr gc_choice_try(gc_arr a) {
    if (a.len <= 0) return std_empty_arr(std_elem_tag(a), a.aux);
    uint64_t i;
    if (!std_rand_below((uint64_t)a.len, &i))
        return std_empty_arr(std_elem_tag(a), a.aux);
    return std_wrap_slot(std_elem(a, (gc_int)i), std_elem_tag(a), a.aux);
}

/* splitmix64: fast, deterministic, not cryptographic. */
static uint64_t std_splitmix64(uint64_t *state) {
    uint64_t z = (*state += 0x9e3779b97f4a7c15ULL);
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
    return z ^ (z >> 31);
}
gc_rec gc_rng_new(gc_int seed) {
    gc_rec r = gc_record(1);
    r[0].i = seed;
    return r;
}
gc_arr gc_rng_int(gc_rec rng, gc_int lo, gc_int hi) {
    if (!rng || lo > hi) return std_empty_arr(GC_INT, NULL);
    uint64_t state = (uint64_t)rng[0].i;
    uint64_t span = (uint64_t)hi - (uint64_t)lo + 1;
    uint64_t draw;
    if (span == 0) {
        draw = std_splitmix64(&state);
        rng[0].i = (gc_int)state;
        return std_wrap_int((gc_int)draw);
    }
    uint64_t limit = (uint64_t)(-(int64_t)span) % span;
    for (;;) {
        uint64_t v = std_splitmix64(&state);
        if (v >= limit) { draw = v % span; break; }
    }
    rng[0].i = (gc_int)state;
    return std_wrap_int((gc_int)((uint64_t)lo + draw));
}
gc_float gc_rng_float(gc_rec rng) {
    if (!rng) return NAN;
    uint64_t state = (uint64_t)rng[0].i;
    uint64_t v = std_splitmix64(&state);
    rng[0].i = (gc_int)state;
    return (gc_float)(v >> 11) * (1.0 / 9007199254740992.0);
}

/* ---------- paths ---------- */
gc_bool gc_path_valid(gc_str p) {
    for (gc_int i = 0; i < p.len; ++i) if (!p.data[i]) return 0;
    return 1;
}
gc_bool gc_path_is_absolute(gc_str p) { return p.len > 0 && p.data[0] == '/'; }

gc_str gc_path_join(gc_str a, gc_str b) {
    if (!b.len) return a;
    if (gc_path_is_absolute(b) || !a.len) return b;
    gc_sb sb;
    gc_sb_init(&sb);
    gc_sb_append_str(&sb, a);
    if (a.data[a.len - 1] != '/') gc_sb_append(&sb, "/", 1);
    gc_sb_append_str(&sb, b);
    return gc_sb_finish(&sb);
}

gc_str gc_path_basename(gc_str p) {
    gc_int end = p.len;
    while (end > 1 && p.data[end - 1] == '/') --end; /* trailing slashes */
    if (!end) return std_view(".", 1);
    gc_int slash = -1;
    for (gc_int i = end - 1; i >= 0; --i) if (p.data[i] == '/') { slash = i; break; }
    if (slash == end - 1) return std_view("/", 1); /* p is only slashes */
    return std_view(p.data + slash + 1, end - slash - 1);
}
gc_str gc_path_dirname(gc_str p) {
    gc_int end = p.len;
    while (end > 1 && p.data[end - 1] == '/') --end;
    gc_int slash = -1;
    for (gc_int i = end - 1; i >= 0; --i) if (p.data[i] == '/') { slash = i; break; }
    if (slash < 0) return std_view(".", 1);
    if (slash == 0) return std_view("/", 1);
    gc_int dir_end = slash;
    while (dir_end > 1 && p.data[dir_end - 1] == '/') --dir_end;
    return std_view(p.data, dir_end);
}
gc_str gc_path_ext(gc_str p) {
    gc_str base = gc_path_basename(p);
    for (gc_int i = base.len - 1; i > 0; --i)
        if (base.data[i] == '.') return std_view(base.data + i, base.len - i);
    return std_view("", 0);
}
gc_str gc_path_stem(gc_str p) {
    gc_str base = gc_path_basename(p);
    gc_str ext = gc_path_ext(p);
    return std_view(base.data, base.len - ext.len);
}

gc_str gc_path_clean(gc_str p) {
    if (!p.len) return std_view(".", 1);
    int absolute = gc_path_is_absolute(p);
    /* Component stack as (offset,len) into p; checked scratch,
     * allocation failure returns p as-is (do not abort). */
    gc_int cap = 16, n = 0;
    gc_int *offs = std_malloc(sizeof(gc_int) * (size_t)cap * 2);
    if (!offs) return p;
    gc_int i = 0;
    while (i < p.len) {
        while (i < p.len && p.data[i] == '/') ++i;
        if (i >= p.len) break;
        gc_int start = i;
        while (i < p.len && p.data[i] != '/') ++i;
        gc_int len = i - start;
        if (len == 1 && p.data[start] == '.') continue;
        if (len == 2 && p.data[start] == '.' && p.data[start + 1] == '.') {
            if (n > 0 && !(offs[(n - 1) * 2 + 1] == 2 &&
                           p.data[offs[(n - 1) * 2]] == '.')) {
                --n; /* undo the previous component */
                continue;
            }
            if (absolute) continue; /* .. at the root is dropped */
            /* relative: keep .. */
        }
        if (n == cap) {
            gc_int *next = realloc(offs, sizeof(gc_int) * (size_t)cap * 4);
            if (!next) { free(offs); return p; }
            offs = next;
            cap *= 2;
        }
        offs[n * 2] = start;
        offs[n * 2 + 1] = len;
        ++n;
    }
    gc_sb sb;
    gc_sb_init(&sb);
    if (absolute) gc_sb_append(&sb, "/", 1);
    for (gc_int k = 0; k < n; ++k) {
        if (k) gc_sb_append(&sb, "/", 1);
        gc_sb_append(&sb, p.data + offs[k * 2], offs[k * 2 + 1]);
    }
    free(offs);
    if (!sb.len) {
        free(sb.buf);
        return std_view(".", 1);
    }
    return gc_sb_finish(&sb);
}

gc_bool gc_path_is_within(gc_str base, gc_str p) {
    if (!gc_path_valid(base) || !gc_path_valid(p)) return 0;
    gc_str b = gc_path_clean(base);
    gc_str q = gc_path_clean(p);
    if (gc_path_is_absolute(b) != gc_path_is_absolute(q)) return 0;
    if (b.len == 1 && b.data[0] == '/') return gc_path_is_absolute(q);
    if (b.len == 1 && b.data[0] == '.')
        return !(q.len >= 2 && q.data[0] == '.' && q.data[1] == '.' &&
                 (q.len == 2 || q.data[2] == '/'));
    if (q.len < b.len || memcmp(q.data, b.data, (size_t)b.len) != 0) return 0;
    return q.len == b.len || q.data[b.len] == '/';
}

/* ---------- assert / tests ---------- */
static void std_fail_at(gc_int loc, const char *what, gc_str msg) {
    if (loc) fprintf(stderr, "%s:%lld:%lld ", gc_file, loc >> 32,
                     loc & 0xffffffffLL);
    fprintf(stderr, "%s", what);
    if (msg.len) {
        fprintf(stderr, ": ");
        fwrite(msg.data, 1, (size_t)msg.len, stderr);
    }
    fprintf(stderr, "\n");
    exit(1);
}
void gc_assert(gc_bool cond, gc_str msg, gc_int loc) {
    if (!cond) std_fail_at(loc, "R011 assertion failed", msg);
}
void gc_assert_eq_slot(gc_slot a, gc_slot b, int tag, void *aux,
                       gc_str msg, gc_int loc) {
    if (gc_slot_eq(a, b, tag, aux)) return;
    gc_str sa = gc_slot_str(a, tag, aux);
    gc_str sb = gc_slot_str(b, tag, aux);
    if (loc) fprintf(stderr, "%s:%lld:%lld ", gc_file, loc >> 32,
                     loc & 0xffffffffLL);
    fprintf(stderr, "R011 assertion failed: ");
    fwrite(sa.data, 1, (size_t)sa.len, stderr);
    fprintf(stderr, " != ");
    fwrite(sb.data, 1, (size_t)sb.len, stderr);
    if (msg.len) {
        fprintf(stderr, " (");
        fwrite(msg.data, 1, (size_t)msg.len, stderr);
        fprintf(stderr, ")");
    }
    fprintf(stderr, "\n");
    exit(1);
}

gc_rec gc_test_new(void) { return gc_record(2); } /* passed, failed */
void gc_test_check(gc_rec ctx, gc_bool cond, gc_str name) {
    if (!ctx) return;
    if (cond) ++ctx[0].i; else ++ctx[1].i;
    printf("%s - ", cond ? "ok" : "FAIL");
    fwrite(name.data, 1, (size_t)name.len, stdout);
    printf("\n");
    fflush(stdout);
}
gc_int gc_test_done(gc_rec ctx) {
    if (!ctx) return 1;
    printf("%lld passed, %lld failed\n", ctx[0].i, ctx[1].i);
    fflush(stdout);
    return ctx[1].i;
}

/* ===== v0.8 regex (Thompson NFA + Pike VM) ===== */
/* gw_regex.h -- safe regex for Gwejh Code 0.7.0 (proposal, isolated).
 *
 * Engine: Thompson NFA compiled to instructions, executed by a Pike VM
 * (simultaneous state set, priority ordered). There is NO backtracking,
 * so match time is O(text_codepoints x program_size) worst case and
 * patterns like (a+)+$ cannot blow up (anti-ReDoS by construction).
 * Backreferences and lookaround are deliberately unsupported: they are
 * what forces exponential backtracking in other engines.
 *
 * Two layers:
 *   1. Core gwre_* API: plain C, no runtime dependency. This is the part
 *      meant to be pasted into runtime/gw.c (all static names carry a
 *      gwre_ prefix, so they do not collide with gw.c internals).
 *   2. Glue gc_regex_* API (GW_REGEX_WITH_GC): thin wrappers returning
 *      gc_str/gc_arr, meant for runtime/gw.h + gw.c. Include gw.h BEFORE
 *      this header (gw.h has no include guard) and compile gw_regex.c
 *      with -DGW_REGEX_WITH_GC -I<runtime dir> to test the glue as-is.
 *
 * Semantics (leftmost-first, like Perl/Python/JS, not POSIX longest):
 *   - Search, not full match: the pattern may match anywhere in text.
 *     Use ^...$ (or \A...\z) to anchor. regex_match is "contains a match".
 *   - ^/$ are text start/end; with flag m they also match after/before
 *     '\n'. $ does NOT match before a trailing newline unless m is set
 *     (RE2 semantics, unlike Python).
 *   - '.' matches one codepoint except '\n'; flag s makes it match '\n'.
 *   - \d \w \s are ASCII: [0-9], [0-9A-Za-z_], [ \t\n\f\r\v].
 *     \D \W \S are their complements (also inside [...]).
 *   - Flag i folds ASCII and Latin-1 letters only (A-Z, a-z,
 *     U+00C0..U+00DE except x, U+00E0..U+00FE except division sign,
 *     U+0178/U+00FF). Other codepoints compare exactly.
 *   - Text and pattern are UTF-8, matched per codepoint. Spans are byte
 *     offsets. An invalid UTF-8 byte in text counts as one codepoint
 *     that only '.', negated classes, \D, \W, \S can match; its bytes
 *     are preserved verbatim by replace/split. Invalid UTF-8 in the
 *     pattern is a compile error.
 *   - Inline flags (?i), (?i:...), (?-i) and named groups (?P<n>...),
 *     (?<n>...) are accepted; group names are ignored (positional API).
 *   - \b \B word boundary (ASCII \w), \A \z absolute anchors.
 *   - Replacement template: $0 full match, $1..$9 groups, ${n} any
 *     group, $$ literal '$'. A group that did not participate expands
 *     to "". '$' before anything else is a literal '$'.
 *
 * Hard limits (defaults; gwre_compile_ex can lower/raise within caps):
 *   pattern <= 8192 bytes, text <= 16 MiB, program <= 8192 instructions
 *   (quantifier expansion counts, so (a{1000}){1000} is rejected at
 *   compile time), groups <= 32, {n,m} bounds <= 1000, nesting <= 128,
 *   Pike steps <= 32M per top-level operation (find_all/replace/split
 *   share one budget across their internal searches), matches/parts
 *   <= 100000, replace output <= 64 MiB, replacement <= 64 KiB.
 * Exceeding any limit is an error (GWRE_ERR_LIMIT), never a hang.
 */

#define GWRE_MAX_PATTERN 8192L
#define GWRE_MAX_TEXT (16L * 1024 * 1024)
#define GWRE_MAX_PROG 8192
#define GWRE_MAX_GROUPS 32
#define GWRE_MAX_STEPS 32000000L
#define GWRE_MAX_MATCHES 100000L
#define GWRE_MAX_OUTPUT (64L * 1024 * 1024)
#define GWRE_MAX_REPLACEMENT 65536L
#define GWRE_MAX_QUANT 1000
#define GWRE_MAX_NESTING 128

enum {
    GWRE_OK = 0,
    GWRE_ERR_PATTERN = -1, /* invalid pattern/flags/replacement */
    GWRE_ERR_LIMIT = -2,   /* a hard limit above was exceeded */
    GWRE_ERR_NOMEM = -3
};

typedef struct gwre_prog gwre_prog;

/* Byte offsets into the text; start/end are -1 for a group that did
 * not participate in the match. */
typedef struct { long start, end; } gwre_span;

typedef struct {
    long max_pattern; /* bytes */
    long max_text;    /* bytes */
    int max_prog;     /* instructions */
    int max_groups;
    long max_steps;   /* Pike VM thread steps per operation */
    long max_matches; /* find_all matches / split+replace iterations */
    long max_output;  /* replace output bytes */
} gwre_limits;

/* find_all result: count matches, each ngroups+1 spans (full match
 * first, then groups 1..ngroups), row-major in spans[]. */
typedef struct { gwre_span *spans; long count; int ngroups; } gwre_matches;

/* split result: count parts (spans into text; capture groups of each
 * separator are included as their own parts, Python-style). */
typedef struct { gwre_span *spans; long count; } gwre_spans;

extern const gwre_limits gwre_default_limits;

/* flags is a string over "ims" (may be "" or NULL when flags_len is 0);
 * unknown flag letters are an error. On error, *out is NULL and err
 * (if non-NULL) receives "regex error at byte N: ..." or a limit note.
 * Returns GWRE_OK or a negative GWRE_ERR_*. */
int gwre_compile(const char *pattern, long pattern_len,
                 const char *flags, long flags_len,
                 gwre_prog **out, char *err, long err_cap);
int gwre_compile_ex(const char *pattern, long pattern_len,
                    const char *flags, long flags_len,
                    const gwre_limits *limits,
                    gwre_prog **out, char *err, long err_cap);
void gwre_free(gwre_prog *prog);
int gwre_ngroups(const gwre_prog *prog);

/* Compile-check only: GWRE_OK if the pattern+flags are valid. */
int gwre_valid(const char *pattern, long pattern_len,
               const char *flags, long flags_len, char *err, long err_cap);

/* Leftmost-first search starting at byte offset start_pos (must be a
 * codepoint boundary, 0 <= start_pos <= text_len). spans must hold
 * ngroups+1 entries. Returns 1 match, 0 no match, <0 error. */
int gwre_search(const gwre_prog *prog, const char *text, long text_len,
                long start_pos, gwre_span *spans, char *err, long err_cap);

/* All non-overlapping matches. An empty match advances the scan by one
 * codepoint (so a* on "ba" yields "", "a", ""). */
int gwre_find_all(const gwre_prog *prog, const char *text, long text_len,
                  gwre_matches *out, char *err, long err_cap);
void gwre_matches_free(gwre_matches *matches);

/* Replace every match using the $ template described above. *out is a
 * malloc'd buffer of *out_len bytes (not NUL-terminated semantically;
 * a NUL is appended for convenience). Caller frees. */
int gwre_replace(const gwre_prog *prog, const char *text, long text_len,
                 const char *replacement, long replacement_len,
                 char **out, long *out_len, char *err, long err_cap);

/* Split on every match; leading/trailing empty parts are kept, and
 * separator capture groups appear as parts (non-participating group =
 * span -1,-1). */
int gwre_split(const gwre_prog *prog, const char *text, long text_len,
               gwre_spans *out, char *err, long err_cap);
void gwre_spans_free(gwre_spans *spans);


#define GW_REGEX_WITH_GC 1
/* gw_regex.c -- Thompson NFA + Pike VM regex. See gw_regex.h.
 * Standalone core (gwre_*); the gc_regex_* glue at the bottom compiles
 * only with GW_REGEX_WITH_GC and gw.h on the include path. To paste
 * into runtime/gw.c: drop the gw_regex.h include, keep everything else,
 * and put the gc_regex_* declarations from gw_regex.h into gw.h.
 * All static names are gwre_-prefixed to avoid gw.c collisions. */
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

const gwre_limits gwre_default_limits = {
    GWRE_MAX_PATTERN, GWRE_MAX_TEXT, GWRE_MAX_PROG, GWRE_MAX_GROUPS,
    GWRE_MAX_STEPS, GWRE_MAX_MATCHES, GWRE_MAX_OUTPUT
};

/* Invalid UTF-8 byte b in text decodes to GWRE_CP_INVALID + b: above
 * every real codepoint, so only '.', negated classes and \D\W\S match
 * it. Complement class ranges extend to GWRE_CP_MAX to cover it. */
#define GWRE_CP_INVALID 0x110000L
#define GWRE_CP_MAX 0x1100FFL

#define GWRE_F_I 1
#define GWRE_F_M 2
#define GWRE_F_S 4

static void gwre_set_err(char *err, long err_cap, const char *msg) {
    if (err && err_cap > 0) snprintf(err, (size_t)err_cap, "%s", msg);
}
static void gwre_set_err_at(char *err, long err_cap, long pos,
                            const char *msg) {
    if (err && err_cap > 0)
        snprintf(err, (size_t)err_cap, "regex error at byte %ld: %s", pos,
                 msg);
}

/* Decode one UTF-8 codepoint at s[0..len). Returns byte length 1..4.
 * Strict: overlong forms, surrogates and > U+10FFFF are invalid.
 * On invalid input *cp is GWRE_CP_INVALID+byte, length 1, and
 * *valid (if given) is 0. */
static int gwre_decode(const unsigned char *s, long len, long *cp,
                       int *valid) {
    unsigned char c = s[0];
    long v;
    int n, i;
    if (valid) *valid = 1;
    if (c < 0x80) { *cp = c; return 1; }
    if (c >= 0xC2 && c <= 0xDF) { n = 2; v = c & 0x1F; }
    else if (c >= 0xE0 && c <= 0xEF) { n = 3; v = c & 0x0F; }
    else if (c >= 0xF0 && c <= 0xF4) { n = 4; v = c & 0x07; }
    else goto invalid;
    if (len < n) goto invalid;
    for (i = 1; i < n; i++) {
        if ((s[i] & 0xC0) != 0x80) goto invalid;
        v = (v << 6) | (s[i] & 0x3F);
    }
    if ((n == 3 && v < 0x800) || (n == 4 && v < 0x10000) ||
        v > 0x10FFFF || (v >= 0xD800 && v <= 0xDFFF))
        goto invalid;
    *cp = v;
    return n;
invalid:
    if (valid) *valid = 0;
    *cp = GWRE_CP_INVALID + c;
    return 1;
}

static long gwre_fold(long cp) { /* to lowercase, ASCII + Latin-1 */
    if (cp >= 'A' && cp <= 'Z') return cp + 32;
    if (cp >= 0xC0 && cp <= 0xDE && cp != 0xD7) return cp + 32;
    if (cp == 0x178) return 0xFF;
    return cp;
}
static long gwre_unfold(long cp) { /* to uppercase, ASCII + Latin-1 */
    if (cp >= 'a' && cp <= 'z') return cp - 32;
    if (cp >= 0xE0 && cp <= 0xFE && cp != 0xF7) return cp - 32;
    if (cp == 0xFF) return 0x178;
    return cp;
}
static int gwre_is_word(long cp) {
    return (cp >= '0' && cp <= '9') || (cp >= 'A' && cp <= 'Z') ||
           (cp >= 'a' && cp <= 'z') || cp == '_';
}

/* ---------------- character classes ---------------- */

typedef struct { long lo, hi; } GwreRange;
typedef struct {
    GwreRange *ranges; /* sorted, merged, disjoint */
    int nranges;
    int negate;
    unsigned char ascii[128]; /* raw membership for cp < 128 */
    unsigned char ascii_eff[128]; /* membership with negate applied */
} GwreClass;

typedef struct {
    GwreRange *v;
    int n, cap;
    int oom;
} GwreRangeVec;

static void gwre_rv_push(GwreRangeVec *rv, long lo, long hi) {
    if (rv->oom) return;
    if (rv->n == rv->cap) {
        int cap = rv->cap ? rv->cap * 2 : 16;
        GwreRange *v = realloc(rv->v, (size_t)cap * sizeof *v);
        if (!v) { rv->oom = 1; return; }
        rv->v = v;
        rv->cap = cap;
    }
    rv->v[rv->n].lo = lo;
    rv->v[rv->n].hi = hi;
    rv->n++;
}

/* kind: 'd' 'w' 's' or complements 'D' 'W' 'S'. */
static void gwre_rv_pred(GwreRangeVec *rv, int kind) {
    switch (kind) {
    case 'd': gwre_rv_push(rv, '0', '9'); break;
    case 'D':
        gwre_rv_push(rv, 0, '0' - 1);
        gwre_rv_push(rv, '9' + 1, GWRE_CP_MAX);
        break;
    case 'w':
        gwre_rv_push(rv, '0', '9');
        gwre_rv_push(rv, 'A', 'Z');
        gwre_rv_push(rv, '_', '_');
        gwre_rv_push(rv, 'a', 'z');
        break;
    case 'W':
        gwre_rv_push(rv, 0, '0' - 1);
        gwre_rv_push(rv, '9' + 1, 'A' - 1);
        gwre_rv_push(rv, 'Z' + 1, '_' - 1);
        gwre_rv_push(rv, '_' + 1, 'a' - 1);
        gwre_rv_push(rv, 'z' + 1, GWRE_CP_MAX);
        break;
    case 's':
        gwre_rv_push(rv, '\t', '\r'); /* \t \n \v \f \r */
        gwre_rv_push(rv, ' ', ' ');
        break;
    case 'S':
        gwre_rv_push(rv, 0, '\t' - 1);
        gwre_rv_push(rv, '\r' + 1, ' ' - 1);
        gwre_rv_push(rv, ' ' + 1, GWRE_CP_MAX);
        break;
    }
}

static int gwre_range_cmp(const void *a, const void *b) {
    const GwreRange *x = a, *y = b;
    if (x->lo != y->lo) return x->lo < y->lo ? -1 : 1;
    if (x->hi != y->hi) return x->hi < y->hi ? -1 : 1;
    return 0;
}

/* Sort + merge in place; returns new count. */
static int gwre_ranges_merge(GwreRange *v, int n) {
    int i, out;
    if (n <= 1) return n;
    qsort(v, (size_t)n, sizeof *v, gwre_range_cmp);
    out = 0;
    for (i = 1; i < n; i++) {
        if (v[i].lo <= v[out].hi + 1) {
            if (v[i].hi > v[out].hi) v[out].hi = v[i].hi;
        } else {
            v[++out] = v[i];
        }
    }
    return out + 1;
}

static int gwre_class_contains(const GwreClass *cls, long cp) {
    int lo = 0, hi = cls->nranges - 1;
    while (lo <= hi) {
        int mid = lo + (hi - lo) / 2;
        if (cp < cls->ranges[mid].lo) hi = mid - 1;
        else if (cp > cls->ranges[mid].hi) lo = mid + 1;
        else return 1;
    }
    return 0;
}

static int gwre_class_match(const GwreClass *cls, long cp, int fold) {
    int inside = cp >= 0 && cp < 128 ? cls->ascii[cp]
                                      : gwre_class_contains(cls, cp);
    if (!inside && fold)
        inside = gwre_class_contains(cls, gwre_fold(cp)) ||
                 gwre_class_contains(cls, gwre_unfold(cp));
    return inside != cls->negate;
}

/* ---------------- AST + parser ---------------- */

enum {
    GWRE_NODE_EMPTY, GWRE_NODE_CHAR, GWRE_NODE_ANY, GWRE_NODE_CLASS,
    GWRE_NODE_CONCAT, GWRE_NODE_ALT, GWRE_NODE_REPEAT, GWRE_NODE_GROUP,
    GWRE_NODE_ASSERT, GWRE_NODE_DIRECTIVE
};
enum {
    GWRE_ASSERT_BOL, GWRE_ASSERT_EOL, GWRE_ASSERT_BOT, GWRE_ASSERT_EOT,
    GWRE_ASSERT_WB, GWRE_ASSERT_NWB
};

typedef struct GwreNode GwreNode;
struct GwreNode {
    int type;
    long cp;          /* CHAR */
    int cls;          /* CLASS: index into parser/prog class table */
    int fold;         /* CHAR/CLASS: flag i was on */
    int dotall;       /* ANY: flag s was on */
    int assert_kind;  /* ASSERT */
    int multi;        /* ASSERT BOL/EOL: flag m was on */
    int group;        /* GROUP: 1..ngroups, or -1 non-capturing */
    int min, max;     /* REPEAT: max -1 = unbounded */
    int greedy;       /* REPEAT */
    GwreNode *child;  /* REPEAT/GROUP */
    GwreNode **kids;  /* CONCAT/ALT */
    int nkids, capkids;
};

static GwreNode *gwre_node_new(int type) {
    GwreNode *node = calloc(1, sizeof *node);
    if (node) node->type = type;
    return node;
}
static void gwre_node_free(GwreNode *node) {
    int i;
    if (!node) return;
    gwre_node_free(node->child);
    for (i = 0; i < node->nkids; i++) gwre_node_free(node->kids[i]);
    free(node->kids);
    free(node);
}
static int gwre_node_add(GwreNode *parent, GwreNode *kid) {
    if (parent->nkids == parent->capkids) {
        int cap = parent->capkids ? parent->capkids * 2 : 8;
        GwreNode **kids = realloc(parent->kids, (size_t)cap * sizeof *kids);
        if (!kids) return 0;
        parent->kids = kids;
        parent->capkids = cap;
    }
    parent->kids[parent->nkids++] = kid;
    return 1;
}

typedef struct {
    const unsigned char *pat;
    long len, pos;
    int flags; /* current, mutated by (?i) directives */
    int ngroups;
    int depth;
    GwreClass *classes;
    int nclasses, capclasses;
    int pred_cls[256]; /* cached class index per \d\D\w\W\s\S, -1 none */
    gwre_limits limits;
    char *err;
    long err_cap;
    int err_code; /* 0 while ok */
} GwreParser;

static GwreNode *gwre_parse_alt(GwreParser *p);

static int gwre_parse_fail(GwreParser *p, long pos, const char *msg) {
    if (!p->err_code) {
        p->err_code = GWRE_ERR_PATTERN;
        gwre_set_err_at(p->err, p->err_cap, pos, msg);
    }
    return 0;
}
static int gwre_parse_limit(GwreParser *p, const char *msg) {
    if (!p->err_code) {
        p->err_code = GWRE_ERR_LIMIT;
        gwre_set_err(p->err, p->err_cap, msg);
    }
    return 0;
}
static int gwre_parse_oom(GwreParser *p) {
    if (!p->err_code) {
        p->err_code = GWRE_ERR_NOMEM;
        gwre_set_err(p->err, p->err_cap, "regex: out of memory");
    }
    return 0;
}

static int gwre_peek(GwreParser *p) {
    return p->pos < p->len ? p->pat[p->pos] : -1;
}
static int gwre_peek2(GwreParser *p) {
    return p->pos + 1 < p->len ? p->pat[p->pos + 1] : -1;
}

/* Register a finished class; returns index or -1 (error set). */
static int gwre_add_class(GwreParser *p, GwreRangeVec *rv, int negate) {
    GwreClass *cls;
    if (rv->oom) { gwre_parse_oom(p); return -1; }
    rv->n = gwre_ranges_merge(rv->v, rv->n);
    if (rv->n > 512) {
        gwre_parse_limit(p, "regex: character class too large (limit 512 ranges)");
        return -1;
    }
    if (p->nclasses >= 1024) {
        gwre_parse_limit(p, "regex: too many character classes (limit 1024)");
        return -1;
    }
    if (p->nclasses == p->capclasses) {
        int cap = p->capclasses ? p->capclasses * 2 : 16;
        GwreClass *v = realloc(p->classes, (size_t)cap * sizeof *v);
        if (!v) { gwre_parse_oom(p); return -1; }
        p->classes = v;
        p->capclasses = cap;
    }
    cls = &p->classes[p->nclasses];
    cls->ranges = rv->v;
    cls->nranges = rv->n;
    cls->negate = negate;
    memset(cls->ascii, 0, sizeof cls->ascii);
    for (int r2 = 0; r2 < cls->nranges; r2++)
        for (long c2 = cls->ranges[r2].lo < 0 ? 0 : cls->ranges[r2].lo;
             c2 <= cls->ranges[r2].hi && c2 < 128; c2++)
            cls->ascii[c2] = 1;
    for (int c2 = 0; c2 < 128; c2++)
        cls->ascii_eff[c2] = (unsigned char)(cls->ascii[c2] != negate);
    rv->v = NULL;
    rv->n = rv->cap = 0;
    return p->nclasses++;
}

static int gwre_pred_class(GwreParser *p, int kind) {
    GwreRangeVec rv = {NULL, 0, 0, 0};
    int idx;
    if (p->pred_cls[kind] >= 0) return p->pred_cls[kind];
    gwre_rv_pred(&rv, kind);
    idx = gwre_add_class(p, &rv, 0);
    free(rv.v);
    if (idx >= 0) p->pred_cls[kind] = idx;
    return idx;
}

static int gwre_hex_val(int c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

/* Parse \xHH, \x{H...}, \uHHHH, \u{H...}; p->pos is just past the
 * letter. Returns codepoint or -1 (error set). */
static long gwre_parse_hex_escape(GwreParser *p, int letter, long esc_pos) {
    long v = 0;
    int digits = 0, want = (letter == 'x') ? 2 : 4;
    if (gwre_peek(p) == '{') {
        p->pos++;
        while (gwre_hex_val(gwre_peek(p)) >= 0) {
            v = v * 16 + gwre_hex_val(gwre_peek(p));
            p->pos++;
            digits++;
            if (v > 0x10FFFF) {
                gwre_parse_fail(p, esc_pos, "escape codepoint out of range");
                return -1;
            }
        }
        if (!digits || gwre_peek(p) != '}') {
            gwre_parse_fail(p, esc_pos, "bad \\x{...} / \\u{...} escape");
            return -1;
        }
        p->pos++;
    } else {
        while (digits < want && gwre_hex_val(gwre_peek(p)) >= 0) {
            v = v * 16 + gwre_hex_val(gwre_peek(p));
            p->pos++;
            digits++;
        }
        if (digits != want) {
            gwre_parse_fail(p, esc_pos,
                            letter == 'x' ? "bad \\xHH escape"
                                          : "bad \\uHHHH escape");
            return -1;
        }
    }
    if (v >= 0xD800 && v <= 0xDFFF) {
        gwre_parse_fail(p, esc_pos, "escape is a surrogate codepoint");
        return -1;
    }
    return v;
}

/* One escape sequence; p->pos is just past the backslash.
 * Result kinds: returns node for use as an atom, or NULL on error.
 * Inside a class, gwre_parse_class_escape below is used instead. */
static GwreNode *gwre_parse_escape(GwreParser *p, long esc_pos) {
    int c = gwre_peek(p);
    GwreNode *node;
    long cp;
    if (c < 0) {
        gwre_parse_fail(p, esc_pos, "trailing backslash");
        return NULL;
    }
    p->pos++;
    switch (c) {
    case 'd': case 'D': case 'w': case 'W': case 's': case 'S': {
        int idx = gwre_pred_class(p, c);
        if (idx < 0) return NULL;
        node = gwre_node_new(GWRE_NODE_CLASS);
        if (!node) { gwre_parse_oom(p); return NULL; }
        node->cls = idx;
        node->cp = !p->classes[idx].negate;
        for (int r3 = 0; r3 < p->classes[idx].nranges; r3++)
            if (p->classes[idx].ranges[r3].hi >= 128) node->cp = 0;
        node->fold = (p->flags & GWRE_F_I) != 0;
        return node;
    }
    case 'b': case 'B': case 'A': case 'z':
        node = gwre_node_new(GWRE_NODE_ASSERT);
        if (!node) { gwre_parse_oom(p); return NULL; }
        node->assert_kind = c == 'b' ? GWRE_ASSERT_WB
                            : c == 'B' ? GWRE_ASSERT_NWB
                            : c == 'A' ? GWRE_ASSERT_BOT
                                       : GWRE_ASSERT_EOT;
        return node;
    case 'n': cp = '\n'; break;
    case 'r': cp = '\r'; break;
    case 't': cp = '\t'; break;
    case 'f': cp = '\f'; break;
    case 'v': cp = '\v'; break;
    case 'a': cp = '\a'; break;
    case 'e': cp = 0x1B; break;
    case '0': cp = 0; break;
    case 'x': case 'u':
        cp = gwre_parse_hex_escape(p, c, esc_pos);
        if (cp < 0) return NULL;
        break;
    case '1': case '2': case '3': case '4': case '5':
    case '6': case '7': case '8': case '9':
        gwre_parse_fail(p, esc_pos,
                        "backreferences are not supported (anti-ReDoS)");
        return NULL;
    case 'p': case 'P':
        gwre_parse_fail(p, esc_pos,
                        "unicode property escapes \\p{...} are not supported");
        return NULL;
    default:
        if ((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z')) {
            char msg[64];
            snprintf(msg, sizeof msg, "unknown escape \\%c", c);
            gwre_parse_fail(p, esc_pos, msg);
            return NULL;
        }
        cp = c; /* escaped punctuation is a literal */
        break;
    }
    node = gwre_node_new(GWRE_NODE_CHAR);
    if (!node) { gwre_parse_oom(p); return NULL; }
    node->cp = cp;
    node->fold = (p->flags & GWRE_F_I) != 0;
    return node;
}

/* One item inside [...]: either a single codepoint (*is_pred=0,
 * *cp set) or a \d-style set already pushed into rv (*is_pred=1).
 * Returns 0 on error. */
static int gwre_parse_class_item(GwreParser *p, GwreRangeVec *rv,
                                 long *cp, int *is_pred) {
    long pos = p->pos;
    int c = gwre_peek(p);
    *is_pred = 0;
    if (c == '\\') {
        int e;
        p->pos++;
        e = gwre_peek(p);
        if (e < 0) return gwre_parse_fail(p, pos, "trailing backslash in class");
        p->pos++;
        switch (e) {
        case 'd': case 'D': case 'w': case 'W': case 's': case 'S':
            gwre_rv_pred(rv, e);
            *is_pred = 1;
            return 1;
        case 'n': *cp = '\n'; return 1;
        case 'r': *cp = '\r'; return 1;
        case 't': *cp = '\t'; return 1;
        case 'f': *cp = '\f'; return 1;
        case 'v': *cp = '\v'; return 1;
        case 'a': *cp = '\a'; return 1;
        case 'e': *cp = 0x1B; return 1;
        case 'b': *cp = '\b'; return 1; /* backspace inside a class */
        case '0': *cp = 0; return 1;
        case 'x': case 'u': {
            long v = gwre_parse_hex_escape(p, e, pos);
            if (v < 0) return 0;
            *cp = v;
            return 1;
        }
        case '1': case '2': case '3': case '4': case '5':
        case '6': case '7': case '8': case '9':
            return gwre_parse_fail(p, pos,
                                   "backreferences are not supported (anti-ReDoS)");
        case 'p': case 'P':
            return gwre_parse_fail(p, pos,
                                   "unicode property escapes \\p{...} are not supported");
        default:
            if ((e >= 'A' && e <= 'Z') || (e >= 'a' && e <= 'z')) {
                char msg[64];
                snprintf(msg, sizeof msg, "unknown escape \\%c in class", e);
                return gwre_parse_fail(p, pos, msg);
            }
            *cp = e;
            return 1;
        }
    }
    {
        int valid, n = gwre_decode(p->pat + p->pos, p->len - p->pos, cp,
                                   &valid);
        if (!valid)
            return gwre_parse_fail(p, pos, "invalid UTF-8 in pattern");
        p->pos += n;
        return 1;
    }
}

/* POSIX [:name:] inside a class; p->pos at '['. Returns 1 if consumed
 * (ranges pushed), 0 if not a POSIX form, -1 on error. */
static int gwre_parse_posix(GwreParser *p, GwreRangeVec *rv) {
    static const struct { const char *name; int kind; } table[] = {
        {"alpha", 1}, {"digit", 2}, {"alnum", 3}, {"space", 4},
        {"upper", 5}, {"lower", 6}, {"xdigit", 7}, {"punct", 8},
        {"word", 9}, {"blank", 10}, {"cntrl", 11}, {"print", 12},
        {"graph", 13}, {NULL, 0}
    };
    long i, start = p->pos;
    char name[16];
    int kind = 0, t;
    if (gwre_peek2(p) != ':') return 0;
    i = p->pos + 2;
    while (i < p->len && p->pat[i] >= 'a' && p->pat[i] <= 'z' &&
           i - (p->pos + 2) < 15)
        i++;
    if (i + 1 >= p->len || p->pat[i] != ':' || p->pat[i + 1] != ']')
        return 0;
    memcpy(name, p->pat + p->pos + 2, (size_t)(i - (p->pos + 2)));
    name[i - (p->pos + 2)] = '\0';
    for (t = 0; table[t].name; t++)
        if (strcmp(name, table[t].name) == 0) kind = table[t].kind;
    if (!kind) {
        char msg[64];
        snprintf(msg, sizeof msg, "unknown POSIX class [:%s:]", name);
        gwre_parse_fail(p, start, msg);
        return -1;
    }
    p->pos = i + 2;
    switch (kind) {
    case 1: gwre_rv_push(rv, 'A', 'Z'); gwre_rv_push(rv, 'a', 'z'); break;
    case 2: gwre_rv_push(rv, '0', '9'); break;
    case 3:
        gwre_rv_push(rv, '0', '9'); gwre_rv_push(rv, 'A', 'Z');
        gwre_rv_push(rv, 'a', 'z');
        break;
    case 4: gwre_rv_pred(rv, 's'); break;
    case 5: gwre_rv_push(rv, 'A', 'Z'); break;
    case 6: gwre_rv_push(rv, 'a', 'z'); break;
    case 7:
        gwre_rv_push(rv, '0', '9'); gwre_rv_push(rv, 'A', 'F');
        gwre_rv_push(rv, 'a', 'f');
        break;
    case 8: /* ASCII punctuation */
        gwre_rv_push(rv, '!', '/'); gwre_rv_push(rv, ':', '@');
        gwre_rv_push(rv, '[', '`'); gwre_rv_push(rv, '{', '~');
        break;
    case 9: gwre_rv_pred(rv, 'w'); break;
    case 10: gwre_rv_push(rv, '\t', '\t'); gwre_rv_push(rv, ' ', ' '); break;
    case 11: gwre_rv_push(rv, 0, 0x1F); gwre_rv_push(rv, 0x7F, 0x7F); break;
    case 12: gwre_rv_push(rv, ' ', '~'); break;
    case 13: gwre_rv_push(rv, '!', '~'); break;
    }
    return 1;
}

static GwreNode *gwre_parse_class(GwreParser *p) {
    long start = p->pos;
    GwreRangeVec rv = {NULL, 0, 0, 0};
    GwreNode *node;
    int negate = 0, first = 1, idx;
    p->pos++; /* '[' */
    if (gwre_peek(p) == '^') { negate = 1; p->pos++; }
    for (;;) {
        long lo, hi;
        int is_pred;
        if (p->pos >= p->len) {
            free(rv.v);
            gwre_parse_fail(p, start, "unclosed character class");
            return NULL;
        }
        if (gwre_peek(p) == ']' && !first) { p->pos++; break; }
        first = 0;
        if (gwre_peek(p) == '[') {
            int r = gwre_parse_posix(p, &rv);
            if (r < 0) { free(rv.v); return NULL; }
            if (r > 0) continue;
        }
        if (!gwre_parse_class_item(p, &rv, &lo, &is_pred)) {
            free(rv.v);
            return NULL;
        }
        if (is_pred) continue;
        /* range? '-' followed by something other than ']' or end */
        if (gwre_peek(p) == '-' && gwre_peek2(p) >= 0 &&
            gwre_peek2(p) != ']') {
            long dash = p->pos;
            int hi_pred;
            p->pos++;
            if (!gwre_parse_class_item(p, &rv, &hi, &hi_pred)) {
                free(rv.v);
                return NULL;
            }
            if (hi_pred) {
                free(rv.v);
                gwre_parse_fail(p, dash, "bad character class range");
                return NULL;
            }
            if (lo > hi) {
                free(rv.v);
                gwre_parse_fail(p, dash, "character class range out of order");
                return NULL;
            }
            gwre_rv_push(&rv, lo, hi);
        } else {
            gwre_rv_push(&rv, lo, lo);
        }
        if (rv.n > 4096) {
            free(rv.v);
            gwre_parse_limit(p, "regex: character class too large");
            return NULL;
        }
    }
    idx = gwre_add_class(p, &rv, negate);
    free(rv.v);
    if (idx < 0) return NULL;
    node = gwre_node_new(GWRE_NODE_CLASS);
    if (!node) { gwre_parse_oom(p); return NULL; }
    node->cls = idx;
    node->cp = !p->classes[idx].negate;
    for (int r3 = 0; r3 < p->classes[idx].nranges; r3++)
        if (p->classes[idx].ranges[r3].hi >= 128) node->cp = 0;
    node->fold = (p->flags & GWRE_F_I) != 0;
    return node;
}

/* Parse (?...) after '(' and '?'. Handles (?: (?i) (?i: (?-i: (?P<n>
 * (?<n> and rejects lookaround. *group is the capture index or -1;
 * *directive is 1 for (?i) form (no group body). Returns 1 ok. */
static int gwre_parse_group_head(GwreParser *p, long start, int *group,
                                 int *directive) {
    int c = gwre_peek(p);
    *group = -1;
    *directive = 0;
    if (c == ':') { p->pos++; return 1; }
    if (c == '=' || c == '!') {
        gwre_parse_fail(p, start, "lookahead is not supported (anti-ReDoS)");
        return 0;
    }
    if (c == 'P' && gwre_peek2(p) == '<') {
        p->pos += 2;
        goto named;
    }
    if (c == '<') {
        int d = gwre_peek2(p);
        if (d == '=' || d == '!') {
            gwre_parse_fail(p, start,
                            "lookbehind is not supported (anti-ReDoS)");
            return 0;
        }
        p->pos++;
        goto named;
    }
    if (c == 'i' || c == 'm' || c == 's' || c == '-') {
        int set = 0, clear = 0, neg = 0, seen = 0;
        while (c == 'i' || c == 'm' || c == 's' || c == '-') {
            if (c == '-') {
                if (neg) {
                    gwre_parse_fail(p, start, "bad inline flags");
                    return 0;
                }
                neg = 1;
            } else {
                int bit = c == 'i' ? GWRE_F_I : c == 'm' ? GWRE_F_M : GWRE_F_S;
                if (neg) clear |= bit; else set |= bit;
                seen = 1;
            }
            p->pos++;
            c = gwre_peek(p);
        }
        if (!seen || (c != ':' && c != ')')) {
            gwre_parse_fail(p, start, "bad inline flags");
            return 0;
        }
        p->flags = (p->flags | set) & ~clear;
        p->pos++;
        *directive = (c == ')');
        return 1;
    }
    gwre_parse_fail(p, start, "unsupported group (?...)");
    return 0;
named:
    /* name is accepted and ignored; groups stay positional */
    if (!(gwre_peek(p) == '_' ||
          (gwre_peek(p) >= 'A' && gwre_peek(p) <= 'Z') ||
          (gwre_peek(p) >= 'a' && gwre_peek(p) <= 'z'))) {
        gwre_parse_fail(p, start, "bad group name");
        return 0;
    }
    while (gwre_peek(p) == '_' ||
           (gwre_peek(p) >= 'A' && gwre_peek(p) <= 'Z') ||
           (gwre_peek(p) >= 'a' && gwre_peek(p) <= 'z') ||
           (gwre_peek(p) >= '0' && gwre_peek(p) <= '9'))
        p->pos++;
    if (gwre_peek(p) != '>') {
        gwre_parse_fail(p, start, "unclosed group name");
        return 0;
    }
    p->pos++;
    if (++p->ngroups > p->limits.max_groups) {
        gwre_parse_limit(p, "regex: too many capture groups");
        return 0;
    }
    *group = p->ngroups;
    return 1;
}

static GwreNode *gwre_parse_atom(GwreParser *p) {
    long start = p->pos;
    int c = gwre_peek(p);
    GwreNode *node;
    if (c == '(') {
        int saved_flags = p->flags, group = -1, directive = 0;
        GwreNode *body;
        p->pos++;
        if (gwre_peek(p) == '?') {
            p->pos++;
            if (!gwre_parse_group_head(p, start, &group, &directive))
                return NULL;
            if (directive) {
                node = gwre_node_new(GWRE_NODE_DIRECTIVE);
                if (!node) gwre_parse_oom(p);
                return node;
            }
        } else {
            if (++p->ngroups > p->limits.max_groups) {
                gwre_parse_limit(p, "regex: too many capture groups");
                return NULL;
            }
            group = p->ngroups;
        }
        if (++p->depth > GWRE_MAX_NESTING) {
            gwre_parse_limit(p, "regex: groups nested too deeply");
            return NULL;
        }
        body = gwre_parse_alt(p);
        p->depth--;
        p->flags = saved_flags;
        if (!body) return NULL;
        if (gwre_peek(p) != ')') {
            gwre_node_free(body);
            gwre_parse_fail(p, start, "unclosed group");
            return NULL;
        }
        p->pos++;
        node = gwre_node_new(GWRE_NODE_GROUP);
        if (!node) {
            gwre_node_free(body);
            gwre_parse_oom(p);
            return NULL;
        }
        node->group = group;
        node->child = body;
        return node;
    }
    if (c == '[') return gwre_parse_class(p);
    if (c == '\\') {
        p->pos++;
        return gwre_parse_escape(p, start);
    }
    if (c == '.' || c == '^' || c == '$') {
        p->pos++;
        node = gwre_node_new(c == '.' ? GWRE_NODE_ANY : GWRE_NODE_ASSERT);
        if (!node) { gwre_parse_oom(p); return NULL; }
        if (c == '.') node->dotall = (p->flags & GWRE_F_S) != 0;
        else {
            node->assert_kind = c == '^' ? GWRE_ASSERT_BOL : GWRE_ASSERT_EOL;
            node->multi = (p->flags & GWRE_F_M) != 0;
        }
        return node;
    }
    if (c == '*' || c == '+' || c == '?') {
        char msg[48];
        snprintf(msg, sizeof msg, "quantifier '%c' has nothing to repeat", c);
        gwre_parse_fail(p, start, msg);
        return NULL;
    }
    {
        long cp;
        int valid, n = gwre_decode(p->pat + p->pos, p->len - p->pos, &cp,
                                   &valid);
        if (!valid) {
            gwre_parse_fail(p, start, "invalid UTF-8 in pattern");
            return NULL;
        }
        p->pos += n;
        node = gwre_node_new(GWRE_NODE_CHAR);
        if (!node) { gwre_parse_oom(p); return NULL; }
        node->cp = cp;
        node->fold = (p->flags & GWRE_F_I) != 0;
        return node;
    }
}

/* Try {n} {n,} {n,m} at p->pos ('{'). Only called when the next byte
 * is a digit, so a malformed form is an error, while a{,5} and a{x}
 * keep '{' as a literal (handled by the caller not calling us). */
static int gwre_parse_brace_quant(GwreParser *p, int *min, int *max) {
    long start = p->pos;
    long n = 0, m = -1;
    p->pos++; /* '{' */
    while (gwre_peek(p) >= '0' && gwre_peek(p) <= '9') {
        n = n * 10 + (gwre_peek(p) - '0');
        if (n > GWRE_MAX_QUANT) {
            gwre_parse_limit(p, "regex: quantifier bound too large (limit 1000)");
            return 0;
        }
        p->pos++;
    }
    if (gwre_peek(p) == ',') {
        p->pos++;
        if (gwre_peek(p) >= '0' && gwre_peek(p) <= '9') {
            m = 0;
            while (gwre_peek(p) >= '0' && gwre_peek(p) <= '9') {
                m = m * 10 + (gwre_peek(p) - '0');
                if (m > GWRE_MAX_QUANT) {
                    gwre_parse_limit(p,
                                     "regex: quantifier bound too large (limit 1000)");
                    return 0;
                }
                p->pos++;
            }
        }
    } else {
        m = n;
    }
    if (gwre_peek(p) != '}') {
        gwre_parse_fail(p, start, "bad {n,m} quantifier");
        return 0;
    }
    p->pos++;
    if (m >= 0 && n > m) {
        gwre_parse_fail(p, start, "quantifier {n,m} with n greater than m");
        return 0;
    }
    *min = (int)n;
    *max = (int)m;
    return 1;
}

static GwreNode *gwre_parse_repeat(GwreParser *p) {
    long start = p->pos;
    GwreNode *atom = gwre_parse_atom(p);
    GwreNode *node;
    int c, min, max, greedy = 1;
    if (!atom) return NULL;
    c = gwre_peek(p);
    if (c == '*') { min = 0; max = -1; p->pos++; }
    else if (c == '+') { min = 1; max = -1; p->pos++; }
    else if (c == '?') { min = 0; max = 1; p->pos++; }
    else if (c == '{' && gwre_peek2(p) >= '0' && gwre_peek2(p) <= '9') {
        if (!gwre_parse_brace_quant(p, &min, &max)) {
            gwre_node_free(atom);
            return NULL;
        }
    } else {
        return atom;
    }
    if (atom->type == GWRE_NODE_ASSERT || atom->type == GWRE_NODE_DIRECTIVE) {
        gwre_node_free(atom);
        gwre_parse_fail(p, start, "quantifier cannot follow an anchor");
        return NULL;
    }
    if (gwre_peek(p) == '?') { greedy = 0; p->pos++; }
    c = gwre_peek(p);
    if (c == '*' || c == '+' || c == '?' ||
        (c == '{' && gwre_peek2(p) >= '0' && gwre_peek2(p) <= '9')) {
        gwre_node_free(atom);
        gwre_parse_fail(p, p->pos,
                        "double quantifier (possessive quantifiers are not supported)");
        return NULL;
    }
    node = gwre_node_new(GWRE_NODE_REPEAT);
    if (!node) {
        gwre_node_free(atom);
        gwre_parse_oom(p);
        return NULL;
    }
    node->child = atom;
    node->min = min;
    node->max = max;
    node->greedy = greedy;
    return node;
}

static GwreNode *gwre_parse_concat(GwreParser *p) {
    GwreNode *node = NULL;
    while (p->pos < p->len && gwre_peek(p) != ')' && gwre_peek(p) != '|') {
        GwreNode *item = gwre_parse_repeat(p);
        if (!item) {
            gwre_node_free(node);
            return NULL;
        }
        if (!node) {
            node = item;
        } else {
            if (node->type != GWRE_NODE_CONCAT) {
                GwreNode *cat = gwre_node_new(GWRE_NODE_CONCAT);
                if (!cat || !gwre_node_add(cat, node)) {
                    gwre_node_free(cat);
                    gwre_node_free(node);
                    gwre_node_free(item);
                    gwre_parse_oom(p);
                    return NULL;
                }
                node = cat;
            }
            if (!gwre_node_add(node, item)) {
                gwre_node_free(node);
                gwre_node_free(item);
                gwre_parse_oom(p);
                return NULL;
            }
        }
    }
    if (!node) {
        node = gwre_node_new(GWRE_NODE_EMPTY);
        if (!node) gwre_parse_oom(p);
    }
    return node;
}

static GwreNode *gwre_parse_alt(GwreParser *p) {
    GwreNode *first = gwre_parse_concat(p);
    GwreNode *alt;
    if (!first) return NULL;
    if (gwre_peek(p) != '|') return first;
    alt = gwre_node_new(GWRE_NODE_ALT);
    if (!alt || !gwre_node_add(alt, first)) {
        gwre_node_free(alt);
        gwre_node_free(first);
        gwre_parse_oom(p);
        return NULL;
    }
    while (gwre_peek(p) == '|') {
        GwreNode *branch;
        p->pos++;
        branch = gwre_parse_concat(p);
        if (!branch || !gwre_node_add(alt, branch)) {
            gwre_node_free(branch);
            gwre_node_free(alt);
            if (!p->err_code) gwre_parse_oom(p);
            return NULL;
        }
    }
    return alt;
}

/* ---------------- compiler: AST -> Thompson instructions ---------------- */

enum {
    GWRE_OP_CHAR, GWRE_OP_ANY, GWRE_OP_CLASS, GWRE_OP_SPLIT, GWRE_OP_JMP,
    GWRE_OP_SAVE, GWRE_OP_ASSERT, GWRE_OP_MATCH
};

typedef struct {
    int op;
    int x, y;    /* SPLIT/JMP targets; SAVE slot; ASSERT kind; CLASS idx */
    long cp;     /* CHAR */
    int fold;    /* CHAR/CLASS */
    int dotall;  /* ANY */
    int multi;   /* ASSERT BOL/EOL */
    const unsigned char *ascii; /* CLASS: raw membership table */
    int negate;                 /* CLASS */
} GwreInst;

/* Epsilon closure of one pc: consuming/match pcs reachable without
 * input, in priority order, with the SAVE slots to stamp. Built once
 * at compile time (depends only on the program) and shared read-only
 * by every VM run; closures through ASSERT (position-dependent) or
 * with >8 saves are dynamic and use the recursive path. */
typedef struct {
    int pc;
    int nsaves;
    int saves[8];
} GwreClosureEntry;
typedef struct {
    GwreClosureEntry *entries;
    int n;
    int dynamic;
    int charge; /* step-budget charge for one addthread call */
} GwreClosure;

/* Deterministic sequence fast path: a concat of quantified ASCII
 * char/class atoms (min >= 1, no groups/alternation/asserts) whose
 * neighbouring byte sets are disjoint. Then every atom boundary in a
 * match is forced to a run end, so leftmost-first Pike semantics
 * reduce to run scanning: O(text x atoms), no backtracking, and the
 * greedy/lazy choice only matters for the last atom (greedy takes
 * the longest allowed run prefix, lazy the minimum). Anything else
 * keeps the Pike VM below. */
typedef struct {
    unsigned char set[256]; /* bytes >= 128 are never in the set */
    int min, max;           /* max -1 = unbounded */
    int greedy;
    int lo, hi; /* set is exactly lo..hi when lo >= 0: range scans
                 * beat dependent table lookups and can vectorize */
} GwreSeqAtom;

struct gwre_prog {
    GwreInst *inst;
    int ninst;
    GwreClass *classes;
    int nclasses;
    int ngroups;
    gwre_limits limits;
    int req_byte; /* mandatory ASCII byte at fixed offset, or -1 */
    long req_off;
    GwreClosure *closures;
    GwreClosureEntry *entries_pool;
    unsigned char first_ascii[128];
    unsigned char first_table[256]; /* first_ascii + stop on >= 128 */
    int first_any;
    int all_static; /* no dynamic closure: fast addthread everywhere */
    int start_pcs[16];
    int nstart; /* -1 = dynamic/too many: never skip injection */
    GwreSeqAtom *seq; /* non-NULL: deterministic sequence fast path */
    int nseq;
};

typedef struct {
    GwreInst *inst;
    int ninst, cap;
    int max_prog;
    int req_byte;
    long req_off;
    int depth;
    char *err;
    long err_cap;
    int err_code;
} GwreCompiler;

static int gwre_emit(GwreCompiler *c, int op) {
    GwreInst *in;
    if (c->err_code) return -1;
    if (c->ninst >= c->max_prog) {
        c->err_code = GWRE_ERR_LIMIT;
        gwre_set_err(c->err, c->err_cap,
                     "regex: pattern compiles too large (instruction limit; "
                     "quantifier expansion counts)");
        return -1;
    }
    if (c->ninst == c->cap) {
        int cap = c->cap ? c->cap * 2 : 64;
        GwreInst *v = realloc(c->inst, (size_t)cap * sizeof *v);
        if (!v) {
            c->err_code = GWRE_ERR_NOMEM;
            gwre_set_err(c->err, c->err_cap, "regex: out of memory");
            return -1;
        }
        c->inst = v;
        c->cap = cap;
    }
    in = &c->inst[c->ninst];
    memset(in, 0, sizeof *in);
    in->op = op;
    return c->ninst++;
}

static int gwre_compile_node(GwreCompiler *c, GwreNode *node);

/* (child)* with priority order by greediness. */
static int gwre_compile_star(GwreCompiler *c, GwreNode *child, int greedy) {
    int split = gwre_emit(c, GWRE_OP_SPLIT);
    int body, jmp;
    if (split < 0) return 0;
    body = c->ninst;
    if (!gwre_compile_node(c, child)) return 0;
    jmp = gwre_emit(c, GWRE_OP_JMP);
    if (jmp < 0) return 0;
    c->inst[jmp].x = split;
    c->inst[split].x = greedy ? body : c->ninst;
    c->inst[split].y = greedy ? c->ninst : body;
    return 1;
}

/* Nested optionals: (child (child ...)?)? -- k copies at most, in
 * order, so {n,m} captures and priority match a real repeat. */
static int gwre_compile_opt(GwreCompiler *c, GwreNode *child, int k,
                            int greedy) {
    int split, body;
    if (k == 0) return 1;
    if (++c->depth > 4096) {
        c->err_code = GWRE_ERR_LIMIT;
        gwre_set_err(c->err, c->err_cap, "regex: pattern nested too deeply");
        return 0;
    }
    split = gwre_emit(c, GWRE_OP_SPLIT);
    if (split < 0) { c->depth--; return 0; }
    body = c->ninst;
    if (!gwre_compile_node(c, child) ||
        !gwre_compile_opt(c, child, k - 1, greedy)) {
        c->depth--;
        return 0;
    }
    c->inst[split].x = greedy ? body : c->ninst;
    c->inst[split].y = greedy ? c->ninst : body;
    c->depth--;
    return 1;
}

static int gwre_compile_node(GwreCompiler *c, GwreNode *node) {
    int pc, i;
    if (c->err_code) return 0;
    if (++c->depth > 4096) {
        c->err_code = GWRE_ERR_LIMIT;
        gwre_set_err(c->err, c->err_cap, "regex: pattern nested too deeply");
        c->depth--;
        return 0;
    }
    switch (node->type) {
    case GWRE_NODE_EMPTY:
    case GWRE_NODE_DIRECTIVE:
        break;
    case GWRE_NODE_CHAR:
        pc = gwre_emit(c, GWRE_OP_CHAR);
        if (pc < 0) goto fail;
        c->inst[pc].cp = node->cp;
        c->inst[pc].fold = node->fold;
        break;
    case GWRE_NODE_ANY:
        pc = gwre_emit(c, GWRE_OP_ANY);
        if (pc < 0) goto fail;
        c->inst[pc].dotall = node->dotall;
        break;
    case GWRE_NODE_CLASS:
        pc = gwre_emit(c, GWRE_OP_CLASS);
        if (pc < 0) goto fail;
        c->inst[pc].x = node->cls;
        c->inst[pc].fold = node->fold;
        break;
    case GWRE_NODE_ASSERT:
        pc = gwre_emit(c, GWRE_OP_ASSERT);
        if (pc < 0) goto fail;
        c->inst[pc].x = node->assert_kind;
        c->inst[pc].multi = node->multi;
        break;
    case GWRE_NODE_CONCAT:
        for (i = 0; i < node->nkids; i++)
            if (!gwre_compile_node(c, node->kids[i])) goto fail;
        break;
    case GWRE_NODE_ALT: {
        int *jmps = malloc((size_t)node->nkids * sizeof *jmps);
        int njmps = 0;
        if (!jmps) {
            c->err_code = GWRE_ERR_NOMEM;
            gwre_set_err(c->err, c->err_cap, "regex: out of memory");
            goto fail;
        }
        for (i = 0; i < node->nkids; i++) {
            if (i + 1 < node->nkids) {
                int split = gwre_emit(c, GWRE_OP_SPLIT);
                int jmp;
                if (split < 0) { free(jmps); goto fail; }
                c->inst[split].x = c->ninst; /* this branch first */
                if (!gwre_compile_node(c, node->kids[i])) {
                    free(jmps);
                    goto fail;
                }
                jmp = gwre_emit(c, GWRE_OP_JMP);
                if (jmp < 0) { free(jmps); goto fail; }
                jmps[njmps++] = jmp;
                c->inst[split].y = c->ninst; /* next branch */
            } else {
                if (!gwre_compile_node(c, node->kids[i])) {
                    free(jmps);
                    goto fail;
                }
            }
        }
        for (i = 0; i < njmps; i++) c->inst[jmps[i]].x = c->ninst;
        free(jmps);
        break;
    }
    case GWRE_NODE_GROUP:
        if (node->group >= 0) {
            pc = gwre_emit(c, GWRE_OP_SAVE);
            if (pc < 0) goto fail;
            c->inst[pc].x = 2 * node->group;
        }
        if (!gwre_compile_node(c, node->child)) goto fail;
        if (node->group >= 0) {
            pc = gwre_emit(c, GWRE_OP_SAVE);
            if (pc < 0) goto fail;
            c->inst[pc].x = 2 * node->group + 1;
        }
        break;
    case GWRE_NODE_REPEAT:
        for (i = 0; i < node->min; i++)
            if (!gwre_compile_node(c, node->child)) goto fail;
        if (node->max < 0) {
            if (!gwre_compile_star(c, node->child, node->greedy)) goto fail;
        } else if (!gwre_compile_opt(c, node->child, node->max - node->min,
                                     node->greedy)) {
            goto fail;
        }
        break;
    }
    c->depth--;
    return 1;
fail:
    c->depth--;
    return 0;
}

static gwre_limits gwre_clamp_limits(const gwre_limits *in) {
    gwre_limits lim = in ? *in : gwre_default_limits;
    if (lim.max_pattern <= 0 || lim.max_pattern > 1024L * 1024)
        lim.max_pattern = GWRE_MAX_PATTERN;
    if (lim.max_text <= 0 || lim.max_text > 256L * 1024 * 1024)
        lim.max_text = GWRE_MAX_TEXT;
    if (lim.max_prog <= 0 || lim.max_prog > 65536)
        lim.max_prog = GWRE_MAX_PROG;
    if (lim.max_groups < 0 || lim.max_groups > GWRE_MAX_GROUPS)
        lim.max_groups = GWRE_MAX_GROUPS;
    if (lim.max_steps <= 0) lim.max_steps = GWRE_MAX_STEPS;
    if (lim.max_matches <= 0) lim.max_matches = GWRE_MAX_MATCHES;
    if (lim.max_output <= 0 || lim.max_output > 1024L * 1024 * 1024)
        lim.max_output = GWRE_MAX_OUTPUT;
    return lim;
}

static long gwre_exact_len(GwreNode *n) {
    switch (n->type) {
    case GWRE_NODE_CHAR: return n->cp < 128 ? 1 : -1;
    case GWRE_NODE_CLASS: return n->cp ? 1 : -1;
    case GWRE_NODE_ANY: return -1;
    case GWRE_NODE_ASSERT: case GWRE_NODE_EMPTY: case GWRE_NODE_DIRECTIVE: return 0;
    case GWRE_NODE_GROUP: return gwre_exact_len(n->child);
    case GWRE_NODE_CONCAT: {
        long total = 0;
        for (int i = 0; i < n->nkids; i++) {
            long k = gwre_exact_len(n->kids[i]);
            if (k < 0) return -1;
            total += k;
        }
        return total;
    }
    case GWRE_NODE_ALT: {
        long first = -1;
        for (int i = 0; i < n->nkids; i++) {
            long k = gwre_exact_len(n->kids[i]);
            if (k < 0 || (first >= 0 && k != first)) return -1;
            first = k;
        }
        return first;
    }
    case GWRE_NODE_REPEAT: {
        if (n->min != n->max) return -1;
        long k = gwre_exact_len(n->child);
        return k < 0 ? -1 : k * n->min;
    }
    }
    return -1;
}
static void gwre_find_req(GwreNode *n, long off, int *best_byte,
                          long *best_off, int *best_score) {
    if (off < 0) return;
    switch (n->type) {
    case GWRE_NODE_CHAR:
        if (n->cp < 128 && !n->fold) {
            int c = (int)n->cp;
            int score = (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') ||
                        (c >= 'A' && c <= 'Z') ? 1 : c == ' ' ? 2 : 3;
            if (score > *best_score) {
                *best_score = score; *best_byte = c; *best_off = off;
            }
        }
        break;
    case GWRE_NODE_GROUP:
        gwre_find_req(n->child, off, best_byte, best_off, best_score);
        break;
    case GWRE_NODE_REPEAT:
        if (n->min >= 1)
            gwre_find_req(n->child, off, best_byte, best_off, best_score);
        break;
    case GWRE_NODE_CONCAT:
        for (int i = 0; i < n->nkids; i++) {
            gwre_find_req(n->kids[i], off, best_byte, best_off, best_score);
            long k = gwre_exact_len(n->kids[i]);
            if (k < 0) break;
            off += k;
        }
        break;
    default: break;
    }
}

/* Compile-time tables: first-byte prefilter, epsilon closures, and
 * per-instruction class tables. They depend only on the program, so
 * building them once here (instead of per VM run) keeps repeated
 * searches cheap and lets every thread share them read-only.
 * First-byte set: ASCII codepoints a new start thread could consume;
 * ANY/MATCH/ASSERT or a class that can match >=128 disables it
 * (first_any). Negated classes contribute their complement: the raw
 * ranges alone would skip starts the class actually matches. This
 * only skips injecting a start thread that would die on this
 * codepoint anyway; Pike VM order and captures are unchanged. */
static int gwre_prog_build_tables(gwre_prog *prog) {
    int ninst = prog->ninst;
    int ncaps = 2 * (prog->ngroups + 1);
    int step_cost = 1 + ncaps / 8;
    int i;
    for (i = 0; i < ninst; i++) {
        GwreInst *in = &prog->inst[i];
        if (in->op == GWRE_OP_CLASS) {
            in->ascii = prog->classes[in->x].ascii_eff;
            in->negate = prog->classes[in->x].negate;
        }
    }
    {
        int *seen = calloc((size_t)ninst, sizeof(int));
        int *stack = malloc((size_t)ninst * sizeof(int));
        if (!seen || !stack) { free(seen); free(stack); return 0; }
        int sp2 = 0; stack[sp2++] = 0;
        while (sp2) {
            int pc = stack[--sp2];
            if (pc < 0 || pc >= ninst || seen[pc]) continue;
            seen[pc] = 1;
            const GwreInst *in = &prog->inst[pc];
            if (in->op == GWRE_OP_JMP) stack[sp2++] = in->x;
            else if (in->op == GWRE_OP_SPLIT) { stack[sp2++] = in->x; stack[sp2++] = in->y; }
            else if (in->op == GWRE_OP_SAVE) stack[sp2++] = pc + 1;
            else if (in->op == GWRE_OP_CHAR) {
                if (in->cp < 128) {
                    prog->first_ascii[in->cp] = 1;
                    if (in->fold) {
                        if (in->cp >= 97 && in->cp <= 122) prog->first_ascii[in->cp - 32] = 1;
                        if (in->cp >= 65 && in->cp <= 90) prog->first_ascii[in->cp + 32] = 1;
                    }
                } else prog->first_any = 1;
            } else if (in->op == GWRE_OP_CLASS) {
                const GwreClass *cls = &prog->classes[in->x];
                for (int c = 0; c < 128; c++)
                    if (gwre_class_match(cls, c, in->fold))
                        prog->first_ascii[c] = 1;
                if (cls->negate) prog->first_any = 1;
                for (int r = 0; r < cls->nranges; r++)
                    if (cls->ranges[r].hi >= 128) prog->first_any = 1;
            } else prog->first_any = 1;
        }
        free(seen); free(stack);
    }
    prog->closures = calloc((size_t)ninst, sizeof(GwreClosure));
    if (!prog->closures) return 0;
    prog->all_static = 1;
    for (int start = 0; start < ninst; start++) {
        GwreClosure *cl = &prog->closures[start];
        int *seen = calloc((size_t)ninst, sizeof(int));
        typedef struct { int pc; int nsaves; int saves[8]; } Item;
        Item *stack = malloc((size_t)(ninst * 2 + 16) * sizeof(Item));
        if (!seen || !stack) { free(seen); free(stack); return 0; }
        int sp2 = 0;
        stack[sp2].pc = start; stack[sp2].nsaves = 0; sp2++;
        while (sp2) {
            Item it = stack[--sp2];
            int pc = it.pc;
            if (pc < 0 || pc >= ninst) { cl->dynamic = 1; continue; }
            if (seen[pc]) continue;
            seen[pc] = 1;
            const GwreInst *in = &prog->inst[pc];
            if (in->op == GWRE_OP_JMP) {
                stack[sp2] = it; stack[sp2].pc = in->x; sp2++;
            } else if (in->op == GWRE_OP_SPLIT) {
                stack[sp2] = it; stack[sp2].pc = in->y; sp2++;
                stack[sp2] = it; stack[sp2].pc = in->x; sp2++;
            } else if (in->op == GWRE_OP_SAVE) {
                if (it.nsaves >= 8) { cl->dynamic = 1; continue; }
                stack[sp2] = it; stack[sp2].pc = pc + 1;
                stack[sp2].saves[it.nsaves] = in->x;
                stack[sp2].nsaves = it.nsaves + 1; sp2++;
            } else if (in->op == GWRE_OP_ASSERT) {
                cl->dynamic = 1;
            } else {
                GwreClosureEntry *e = realloc(cl->entries,
                    (size_t)(cl->n + 1) * sizeof *e);
                if (!e) { free(seen); free(stack); return 0; }
                cl->entries = e;
                e = &cl->entries[cl->n++];
                e->pc = pc; e->nsaves = it.nsaves;
                for (int k = 0; k < it.nsaves; k++) e->saves[k] = it.saves[k];
            }
            if (sp2 > ninst * 2 + 8) { cl->dynamic = 1; break; }
        }
        free(seen); free(stack);
        if (cl->dynamic) {
            free(cl->entries); cl->entries = NULL; cl->n = 0;
            prog->all_static = 0;
        }
        cl->charge = step_cost * (cl->n + 1);
    }
    /* Flatten every closure entries array into one pool so the VM
     * hot loop touches one allocation instead of one per pc. */
    {
        long total = 0, at = 0;
        for (i = 0; i < ninst; i++) total += prog->closures[i].n;
        if (total > 0) {
            prog->entries_pool = malloc((size_t)total * sizeof(GwreClosureEntry));
            if (!prog->entries_pool) return 0;
            for (i = 0; i < ninst; i++) {
                GwreClosure *cl = &prog->closures[i];
                if (cl->n > 0) {
                    memcpy(prog->entries_pool + at, cl->entries,
                           (size_t)cl->n * sizeof(GwreClosureEntry));
                    free(cl->entries);
                    cl->entries = prog->entries_pool + at;
                    at += cl->n;
                } else cl->entries = NULL;
            }
        }
    }
    if (prog->closures[0].dynamic || prog->closures[0].n > 16)
        prog->nstart = -1;
    else {
        prog->nstart = prog->closures[0].n;
        for (i = 0; i < prog->nstart; i++)
            prog->start_pcs[i] = prog->closures[0].entries[i].pc;
    }
    for (i = 0; i < 128; i++) prog->first_table[i] = prog->first_ascii[i];
    for (i = 128; i < 256; i++) prog->first_table[i] = 1;
    return 1;
}

/* Build the deterministic-sequence descriptor from the AST, or leave
 * prog->seq NULL when the pattern is not eligible (see GwreSeqAtom).
 * Classes must be positive ASCII-only (node->cp == 1, set by the
 * parser); a negated or non-ASCII class could match a codepoint the
 * byte scanner would skip, so it stays on the Pike VM. */
static int gwre_seq_atom(GwreNode *node, const GwreClass *classes,
                         GwreSeqAtom *atom) {
    GwreNode *inner = node;
    atom->min = 1;
    atom->max = 1;
    atom->greedy = 1;
    if (node->type == GWRE_NODE_REPEAT) {
        if (node->min < 1) return 0;
        atom->min = node->min;
        atom->max = node->max;
        atom->greedy = node->greedy;
        inner = node->child;
    }
    memset(atom->set, 0, sizeof atom->set);
    if (inner->type == GWRE_NODE_CHAR) {
        if (inner->cp < 0 || inner->cp >= 128) return 0;
        atom->set[inner->cp] = 1;
        if (inner->fold) {
            atom->set[gwre_fold(inner->cp)] = 1;
            atom->set[gwre_unfold(inner->cp)] = 1;
        }
        return 1;
    }
    if (inner->type == GWRE_NODE_CLASS) {
        const GwreClass *cls = &classes[inner->cls];
        int any = 0;
        if (!inner->cp) return 0; /* negated or non-ASCII class */
        for (int c = 0; c < 128; c++)
            if (gwre_class_match(cls, c, inner->fold)) {
                atom->set[c] = 1;
                any = 1;
            }
        return any;
    }
    return 0;
}

static int gwre_seq_collect(GwreNode *node, const GwreClass *classes,
                            GwreSeqAtom *atoms, int *n, int cap) {
    if (node->type == GWRE_NODE_EMPTY ||
        node->type == GWRE_NODE_DIRECTIVE)
        return 1;
    if (node->type == GWRE_NODE_CONCAT) {
        for (int i = 0; i < node->nkids; i++)
            if (!gwre_seq_collect(node->kids[i], classes, atoms, n, cap))
                return 0;
        return 1;
    }
    if (node->type == GWRE_NODE_GROUP && node->group < 0)
        return gwre_seq_collect(node->child, classes, atoms, n, cap);
    if (*n >= cap) return 0;
    if (!gwre_seq_atom(node, classes, &atoms[*n])) return 0;
    (*n)++;
    return 1;
}

static void gwre_prog_build_seq(gwre_prog *prog, GwreNode *ast) {
    GwreSeqAtom atoms[32];
    int n = 0;
    if (prog->ngroups != 0 || !ast) return;
    if (!gwre_seq_collect(ast, prog->classes, atoms, &n, 32) || n == 0)
        return;
    for (int i = 1; i < n; i++)
        for (int c = 0; c < 128; c++)
            if (atoms[i - 1].set[c] && atoms[i].set[c]) return;
    for (int i = 0; i < n; i++) {
        int lo = -1, hi = -1, holes = 0;
        for (int c = 0; c < 128; c++)
            if (atoms[i].set[c]) {
                if (lo < 0) lo = c;
                else if (c > hi + 1) holes = 1;
                hi = c;
            }
        atoms[i].lo = holes ? -1 : lo;
        atoms[i].hi = hi;
    }
    prog->seq = malloc((size_t)n * sizeof *prog->seq);
    if (!prog->seq) return; /* OOM here only loses the fast path */
    memcpy(prog->seq, atoms, (size_t)n * sizeof *prog->seq);
    prog->nseq = n;
}

int gwre_compile_ex(const char *pattern, long pattern_len,
                    const char *flags, long flags_len,
                    const gwre_limits *limits,
                    gwre_prog **out, char *err, long err_cap) {
    GwreParser p;
    GwreCompiler c;
    GwreNode *ast = NULL;
    gwre_prog *prog;
    long i;
    int pc;
    if (out) *out = NULL;
    if (!pattern || pattern_len < 0 || !out) {
        gwre_set_err(err, err_cap, "regex: bad argument");
        return GWRE_ERR_PATTERN;
    }
    memset(&p, 0, sizeof p);
    p.pat = (const unsigned char *)pattern;
    p.len = pattern_len;
    p.limits = gwre_clamp_limits(limits);
    p.err = err;
    p.err_cap = err_cap;
    for (i = 0; i < 256; i++) p.pred_cls[i] = -1;
    if (pattern_len > p.limits.max_pattern) {
        gwre_set_err(err, err_cap, "regex: pattern too long (limit exceeded)");
        return GWRE_ERR_LIMIT;
    }
    if (flags_len < 0 || flags_len > 16 || (flags_len > 0 && !flags)) {
        gwre_set_err(err, err_cap, "regex: bad flags");
        return GWRE_ERR_PATTERN;
    }
    for (i = 0; i < flags_len; i++) {
        if (flags[i] == 'i') p.flags |= GWRE_F_I;
        else if (flags[i] == 'm') p.flags |= GWRE_F_M;
        else if (flags[i] == 's') p.flags |= GWRE_F_S;
        else {
            char msg[64];
            snprintf(msg, sizeof msg,
                     "regex error: unknown flag '%c' (use i, m, s)",
                     flags[i] >= 32 && flags[i] < 127 ? flags[i] : '?');
            gwre_set_err(err, err_cap, msg);
            return GWRE_ERR_PATTERN;
        }
    }
    ast = gwre_parse_alt(&p);
    if (ast && p.pos < p.len) {
        /* parse_concat stops only at ')' or end here */
        gwre_parse_fail(&p, p.pos, "unmatched ')'");
    }
    if (!ast || p.err_code) {
        int code = p.err_code ? p.err_code : GWRE_ERR_PATTERN;
        gwre_node_free(ast);
        for (i = 0; i < p.nclasses; i++) free(p.classes[i].ranges);
        free(p.classes);
        return code;
    }
    memset(&c, 0, sizeof c);
    c.max_prog = p.limits.max_prog;
    c.err = err;
    c.err_cap = err_cap;
    pc = gwre_emit(&c, GWRE_OP_SAVE);
    if (pc >= 0) c.inst[pc].x = 0;
    if (pc >= 0 && gwre_compile_node(&c, ast)) {
        pc = gwre_emit(&c, GWRE_OP_SAVE);
        if (pc >= 0) {
            c.inst[pc].x = 1;
            gwre_emit(&c, GWRE_OP_MATCH);
        }
    }
    {
        int rb = -1, rs = 0; long ro = -1;
        if (ast) gwre_find_req(ast, 0, &rb, &ro, &rs);
        /* stash in compiler-adjacent globals via prog below */
        c.req_byte = rb; c.req_off = ro;
    }
    if (c.err_code) {
        gwre_node_free(ast);
        free(c.inst);
        for (i = 0; i < p.nclasses; i++) free(p.classes[i].ranges);
        free(p.classes);
        return c.err_code;
    }
    prog = calloc(1, sizeof *prog);
    if (!prog) {
        gwre_node_free(ast);
        free(c.inst);
        for (i = 0; i < p.nclasses; i++) free(p.classes[i].ranges);
        free(p.classes);
        gwre_set_err(err, err_cap, "regex: out of memory");
        return GWRE_ERR_NOMEM;
    }
    prog->inst = c.inst;
    prog->ninst = c.ninst;
    prog->classes = p.classes;
    prog->nclasses = p.nclasses;
    prog->ngroups = p.ngroups;
    prog->limits = p.limits;
    prog->req_byte = c.req_byte;
    prog->req_off = c.req_off;
    if (!gwre_prog_build_tables(prog)) {
        gwre_node_free(ast);
        gwre_free(prog);
        gwre_set_err(err, err_cap, "regex: out of memory");
        return GWRE_ERR_NOMEM;
    }
    gwre_prog_build_seq(prog, ast);
    gwre_node_free(ast);
    *out = prog;
    return GWRE_OK;
}

int gwre_compile(const char *pattern, long pattern_len,
                 const char *flags, long flags_len,
                 gwre_prog **out, char *err, long err_cap) {
    return gwre_compile_ex(pattern, pattern_len, flags, flags_len, NULL,
                           out, err, err_cap);
}

void gwre_free(gwre_prog *prog) {
    int i;
    if (!prog) return;
    if (prog->closures && !prog->entries_pool)
        for (i = 0; i < prog->ninst; i++) free(prog->closures[i].entries);
    free(prog->entries_pool);
    free(prog->seq);
    free(prog->closures);
    free(prog->inst);
    for (i = 0; i < prog->nclasses; i++) free(prog->classes[i].ranges);
    free(prog->classes);
    free(prog);
}

int gwre_ngroups(const gwre_prog *prog) { return prog ? prog->ngroups : 0; }

int gwre_valid(const char *pattern, long pattern_len,
               const char *flags, long flags_len, char *err, long err_cap) {
    gwre_prog *prog = NULL;
    int rc = gwre_compile(pattern, pattern_len, flags, flags_len, &prog,
                          err, err_cap);
    gwre_free(prog);
    return rc;
}

/* ---------------- Pike VM ----------------
 * Thread lists hold at most one thread per instruction (visited set),
 * in priority order. Each step consumes one codepoint and moves every
 * thread simultaneously: no backtracking, O(text x prog) worst case.
 * A MATCH thread records the match and cuts all lower-priority
 * threads; higher-priority threads already queued for the next step
 * may still overwrite it with a preferred (e.g. longer greedy) match. */

typedef struct {
    int pc;
    long *caps; /* 2*(ngroups+1) byte offsets, -1 = unset */
} GwreThread;

typedef struct {
    GwreThread *t;
    int n;
    int *visited; /* visited[pc] == gen means pc already in this list */
    int gen;
    long *caps_base; /* capture-copy slots, one per list position */
} GwreTList;

typedef struct {
    const gwre_prog *prog;
    const unsigned char *text;
    long len;
    GwreTList clist, nlist;
    long steps;
    int ncaps;
    int step_cost;
    int err_code;
    void *workspace;
    char *err;
    long err_cap;
} GwreVM;

static __attribute__((always_inline)) inline void gwre_tlist_clear(
        GwreVM *vm, GwreTList *list) {
    list->n = 0;
    if (++list->gen == INT_MAX) {
        memset(list->visited, 0, (size_t)vm->prog->ninst * sizeof(int));
        list->gen = 1;
    }
}

static int gwre_vm_init(GwreVM *vm, const gwre_prog *prog,
                        const char *text, long len, char *err, long err_cap) {
    int ninst = prog->ninst;
    memset(vm, 0, sizeof *vm);
    vm->prog = prog;
    vm->text = (const unsigned char *)text;
    vm->len = len;
    vm->ncaps = 2 * (prog->ngroups + 1);
    vm->step_cost = 1 + vm->ncaps / 8;
    vm->err = err;
    vm->err_cap = err_cap;
    if (prog->seq) return 1; /* seq search uses no thread lists */
    /* One workspace block: both thread lists, both visited sets, and
     * the capture-copy slots, so the hot loop touches one allocation
     * and init is a single calloc. */
    size_t t_bytes = (size_t)ninst * sizeof(GwreThread);
    size_t caps_bytes = (size_t)ninst * 2 * (size_t)vm->ncaps * sizeof(long);
    size_t vis_bytes = (size_t)ninst * sizeof(int);
    char *ws = calloc(1, t_bytes * 2 + caps_bytes + vis_bytes * 2);
    if (!ws) {
        gwre_set_err(err, err_cap, "regex: out of memory");
        return 0;
    }
    vm->workspace = ws;
    vm->clist.t = (GwreThread *)ws;
    vm->nlist.t = (GwreThread *)(ws + t_bytes);
    vm->clist.caps_base = (long *)(ws + t_bytes * 2);
    vm->nlist.caps_base = vm->clist.caps_base + (size_t)ninst * vm->ncaps;
    vm->clist.visited = (int *)(ws + t_bytes * 2 + caps_bytes);
    vm->nlist.visited = (int *)(ws + t_bytes * 2 + caps_bytes + vis_bytes);
    vm->clist.gen = 1;
    vm->nlist.gen = 1;
    return 1;
}

static void gwre_vm_free(GwreVM *vm) {
    free(vm->workspace);
    vm->workspace = NULL;
}

static long gwre_prev_cp(GwreVM *vm, long sp) {
    long start = sp - 1, cp;
    int valid, n;
    if (sp <= 0) return -1;
    while (start > 0 && (vm->text[start] & 0xC0) == 0x80 && sp - start < 4)
        start--;
    n = gwre_decode(vm->text + start, sp - start, &cp, &valid);
    if (!valid || start + n != sp) return GWRE_CP_INVALID + vm->text[sp - 1];
    return cp;
}

static int gwre_assert_ok(GwreVM *vm, const GwreInst *in, long sp) {
    long prev, next;
    switch (in->x) {
    case GWRE_ASSERT_BOL:
        return sp == 0 || (in->multi && vm->text[sp - 1] == '\n');
    case GWRE_ASSERT_EOL:
        return sp == vm->len || (in->multi && vm->text[sp] == '\n');
    case GWRE_ASSERT_BOT:
        return sp == 0;
    case GWRE_ASSERT_EOT:
        return sp == vm->len;
    case GWRE_ASSERT_WB:
    case GWRE_ASSERT_NWB:
        prev = gwre_prev_cp(vm, sp);
        next = -1;
        if (sp < vm->len) gwre_decode(vm->text + sp, vm->len - sp, &next,
                                      NULL);
        return (gwre_is_word(prev) != gwre_is_word(next)) ==
               (in->x == GWRE_ASSERT_WB);
    }
    return 0;
}

/* Epsilon closure: add pc (and everything reachable without consuming
 * input) to list, in priority order. The visited set both dedups
 * threads (keeping the highest-priority one) and makes empty loops
 * like (a*)* terminate. */
static void gwre_addthread_rec(GwreVM *vm, GwreTList *list, int pc, long sp,
                           const long *caps, int depth) {
    const GwreInst *in;
    if (vm->err_code) return;
    /* Capture copies cost O(ngroups); charge steps accordingly so the
     * budget bounds real work, not just thread count. */
    vm->steps += vm->step_cost;
    if (vm->steps > vm->prog->limits.max_steps) {
        vm->err_code = GWRE_ERR_LIMIT;
        gwre_set_err(vm->err, vm->err_cap,
                     "regex: step limit exceeded (pattern/text too costly)");
        return;
    }
    if (depth > vm->prog->ninst + 16) {
        vm->err_code = GWRE_ERR_LIMIT;
        gwre_set_err(vm->err, vm->err_cap, "regex: epsilon loop too deep");
        return;
    }
    if (list->visited[pc] == list->gen) return;
    list->visited[pc] = list->gen;
    in = &vm->prog->inst[pc];
    switch (in->op) {
    case GWRE_OP_JMP:
        gwre_addthread_rec(vm, list, in->x, sp, caps, depth + 1);
        break;
    case GWRE_OP_SPLIT:
        gwre_addthread_rec(vm, list, in->x, sp, caps, depth + 1);
        gwre_addthread_rec(vm, list, in->y, sp, caps, depth + 1);
        break;
    case GWRE_OP_SAVE: {
        long stack_copy[66];
        long *copy = stack_copy;
        if (vm->ncaps > 66) {
            copy = malloc((size_t)vm->ncaps * sizeof(long));
            if (!copy) {
                vm->err_code = GWRE_ERR_NOMEM;
                gwre_set_err(vm->err, vm->err_cap, "regex: out of memory");
                return;
            }
        }
        memcpy(copy, caps, (size_t)vm->ncaps * sizeof(long));
        copy[in->x] = sp;
        gwre_addthread_rec(vm, list, pc + 1, sp, copy, depth + 1);
        if (copy != stack_copy) free(copy);
        break;
    }
    case GWRE_OP_ASSERT:
        if (gwre_assert_ok(vm, in, sp))
            gwre_addthread_rec(vm, list, pc + 1, sp, caps, depth + 1);
        break;
    default: { /* CHAR / ANY / CLASS / MATCH: a real thread */
        long *dst = list->caps_base + (size_t)list->n * vm->ncaps;
        list->t[list->n].pc = pc;
        memcpy(dst, caps, (size_t)vm->ncaps * sizeof(long));
        list->t[list->n].caps = dst;
        list->n++;
        break;
    }
    }
}

static __attribute__((always_inline)) inline void gwre_addthread(
        GwreVM *vm, GwreTList *list, int pc, long sp,
        const long *caps, long *steps) {
    if (vm->err_code) return;
    if (pc < 0 || pc >= vm->prog->ninst ||
        vm->prog->closures[pc].dynamic) {
        vm->steps = *steps;
        gwre_addthread_rec(vm, list, pc, sp, caps, 0);
        *steps = vm->steps;
        return;
    }
    const GwreClosure *cl = &vm->prog->closures[pc];
    /* The step-limit check is hoisted to gwre_vm_search (once per
     * position): one position adds at most ninst+1 threads, so the
     * budget still bounds total work and the error is the same. */
    *steps += cl->charge;
    long *dst = list->caps_base + (size_t)list->n * vm->ncaps;
    int gen = list->gen;
    for (int i = 0; i < cl->n; i++) {
        const GwreClosureEntry *e = &cl->entries[i];
        if (list->visited[e->pc] == gen) continue;
        list->visited[e->pc] = gen;
        if (vm->ncaps == 2) { dst[0] = caps[0]; dst[1] = caps[1]; }
        else for (int k = 0; k < vm->ncaps; k++) dst[k] = caps[k];
        for (int k = 0; k < e->nsaves; k++) dst[e->saves[k]] = sp;
        list->t[list->n].caps = dst;
        dst += vm->ncaps;
        list->t[list->n].pc = e->pc;
        list->n++;
    }
}

static inline int gwre_inst_matches(GwreVM *vm, const GwreInst *in, long cp) {
    switch (in->op) {
    case GWRE_OP_CHAR:
        return in->fold ? gwre_fold(cp) == gwre_fold(in->cp) : cp == in->cp;
    case GWRE_OP_ANY:
        return in->dotall || cp != 10;
    case GWRE_OP_CLASS:
        if (cp >= 0 && cp < 128 && !in->fold)
            return in->ascii[cp];
        return gwre_class_match(&vm->prog->classes[in->x], cp, in->fold);
    }
    return 0;
}

/* Deterministic-sequence search (see GwreSeqAtom). The first atom's
 * run fixes the only candidate start in that run: with a following
 * atom, the first atom must end exactly at its run end (a shorter
 * take would put a first-set byte where the disjoint second set must
 * match), so the leftmost feasible start is run_start, or
 * run_end - max when the run is longer than max. Later atoms are
 * forced the same way; only the last atom chooses greedy-longest vs
 * lazy-minimum. A failed attempt resumes after the first run, so
 * total work is O(text x atoms) even on adversarial text like a
 * megabyte of letters with no digits. Steps are charged per byte
 * examined (x2, roughly Pike's per-position thread charge) so the
 * shared step budget still bounds the operation. */
static __attribute__((always_inline)) inline long gwre_seq_run(
        const GwreSeqAtom *atom, const unsigned char *text, long pos,
        long len) {
    if (atom->lo >= 0) {
        unsigned lo = (unsigned)atom->lo;
        unsigned span = (unsigned)(atom->hi - atom->lo);
        while (pos < len && (unsigned)(text[pos] - lo) <= span) pos++;
    } else {
        while (pos < len && atom->set[text[pos]]) pos++;
    }
    return pos;
}
static __attribute__((always_inline)) inline long gwre_seq_skip(
        const GwreSeqAtom *atom, const unsigned char *text, long pos,
        long len) {
    if (atom->lo >= 0) {
        unsigned lo = (unsigned)atom->lo;
        unsigned span = (unsigned)(atom->hi - atom->lo);
        while (pos < len && (unsigned)(text[pos] - lo) > span) pos++;
    } else {
        while (pos < len && !atom->set[text[pos]]) pos++;
    }
    return pos;
}
GW_HOT static int gwre_seq_search(GwreVM *vm, long start_pos, gwre_span *spans) {
    const gwre_prog *prog = vm->prog;
    const GwreSeqAtom *atoms = prog->seq;
    const unsigned char *text = vm->text;
    long len = vm->len;
    long pos = start_pos;
    long examined = 0;
    while (pos < len) {
        long run_start = pos, run_end, s, cur;
        int i, ok = 1;
        run_start = gwre_seq_skip(&atoms[0], text, run_start, len);
        if (run_start >= len) { examined += len - pos; break; }
        run_end = gwre_seq_run(&atoms[0], text, run_start + 1, len);
        examined += run_end - pos;
        s = run_start;
        if (prog->nseq > 1 && atoms[0].max >= 0 &&
            run_end - s > atoms[0].max)
            s = run_end - atoms[0].max;
        if (run_end - s < atoms[0].min) { pos = run_end; continue; }
        cur = run_end;
        for (i = 1; i < prog->nseq; i++) {
            long e, cnt, take;
            e = gwre_seq_run(&atoms[i], text, cur, len);
            examined += e - cur;
            cnt = e - cur;
            if (cnt < atoms[i].min) { ok = 0; break; }
            if (i + 1 < prog->nseq) {
                if (atoms[i].max >= 0 && cnt > atoms[i].max) {
                    ok = 0;
                    break;
                }
                cur = e;
            } else {
                take = atoms[i].greedy
                    ? (atoms[i].max >= 0 && cnt > atoms[i].max
                           ? atoms[i].max : cnt)
                    : atoms[i].min;
                cur += take;
            }
        }
        if (ok) {
            long end = cur;
            if (prog->nseq == 1) {
                long cnt = run_end - s;
                end = s + (atoms[0].greedy
                    ? (atoms[0].max >= 0 && cnt > atoms[0].max
                           ? atoms[0].max : cnt)
                    : atoms[0].min);
            }
            vm->steps += examined * 2 + prog->nseq;
            if (vm->steps > prog->limits.max_steps) {
                vm->err_code = GWRE_ERR_LIMIT;
                gwre_set_err(vm->err, vm->err_cap,
                    "regex: step limit exceeded (pattern/text too costly)");
                return GWRE_ERR_LIMIT;
            }
            if (spans) { spans[0].start = s; spans[0].end = end; }
            return 1;
        }
        pos = run_end;
        if (examined > prog->limits.max_steps) break;
    }
    vm->steps += examined * 2;
    if (vm->steps > prog->limits.max_steps) {
        vm->err_code = GWRE_ERR_LIMIT;
        gwre_set_err(vm->err, vm->err_cap,
            "regex: step limit exceeded (pattern/text too costly)");
        return GWRE_ERR_LIMIT;
    }
    return 0;
}

/* Search from start_pos. vm->steps is NOT reset here: top-level
 * operations reset it once, so find_all/replace/split share one budget
 * across their internal searches. Returns 1/0/<0. */
GW_HOT static int gwre_vm_search(GwreVM *vm, long start_pos, gwre_span *spans) {
    long caps0_stack[66], match_stack[66];
    long *caps0 = caps0_stack, *match_caps = match_stack;
    long sp = start_pos;
    int matched = 0, i;
    const gwre_prog *prog = vm->prog;
    const GwreInst *inst = prog->inst;
    const unsigned char *text = vm->text;
    long len = vm->len;
    long steps = vm->steps;
    GwreTList *clist = &vm->clist, *nlist = &vm->nlist;
    if (prog->seq) return gwre_seq_search(vm, start_pos, spans);
    if (vm->ncaps > 66) {
        caps0 = malloc((size_t)vm->ncaps * sizeof(long));
        match_caps = malloc((size_t)vm->ncaps * sizeof(long));
        if (!caps0 || !match_caps) {
            if (caps0 != caps0_stack) free(caps0);
            if (match_caps != match_stack) free(match_caps);
            gwre_set_err(vm->err, vm->err_cap, "regex: out of memory");
            return GWRE_ERR_NOMEM;
        }
    }
    for (i = 0; i < vm->ncaps; i++) caps0[i] = -1;
    gwre_tlist_clear(vm, clist);
    gwre_tlist_clear(vm, nlist);
    for (;;) {
        long cp = -1;
        int cplen = 0;
        if (!matched && clist->n == 0 && !prog->first_any && sp < len &&
            !prog->first_table[text[sp]]) {
            /* No live thread and this byte cannot start a match:
             * skip straight to the next candidate byte. first_any is
             * set whenever an empty match, an assert, ANY, or a
             * non-ASCII first atom is reachable from the start, so
             * this cannot skip a match start (bytes >= 128 stop the
             * scan via first_table). */
            do { sp++; } while (sp < len && !prog->first_table[text[sp]]);
            if (sp >= len) break;
        }
        if (sp < len) {
            unsigned char b0 = text[sp];
            if (b0 < 128) { cp = b0; cplen = 1; }
            else cplen = gwre_decode(text + sp, len - sp, &cp, NULL);
        }
        if (!matched && clist->n == 0 && prog->req_byte >= 0 &&
            sp + prog->req_off < len &&
            text[sp + prog->req_off] != prog->req_byte) {
            const unsigned char *hit = memchr(
                text + sp + prog->req_off, prog->req_byte,
                (size_t)(len - sp - prog->req_off));
            if (!hit) break;
            sp = (hit - text) - prog->req_off;
            continue;
        }
        if (!matched && (prog->req_byte < 0 ||
                         (sp + prog->req_off < len &&
                          text[sp + prog->req_off] == prog->req_byte)) &&
            (prog->first_any || sp >= len || cp >= 128 ||
             prog->first_ascii[cp])) {
            /* Inject a new start thread at lowest priority: threads
             * already in clist started earlier and win (leftmost).
             * Skip when every start-closure pc is already in clist:
             * injection would only hit the visited dedup. */
            int covered = prog->nstart >= 0;
            for (i = 0; covered && i < prog->nstart; i++)
                if (clist->visited[prog->start_pcs[i]] != clist->gen)
                    covered = 0;
            if (!covered) {
                gwre_addthread(vm, clist, 0, sp, caps0, &steps);
                if (vm->err_code) break;
                if (steps > prog->limits.max_steps) {
                    vm->err_code = GWRE_ERR_LIMIT;
                    gwre_set_err(vm->err, vm->err_cap,
                        "regex: step limit exceeded (pattern/text too costly)");
                    break;
                }
            }
        }
        gwre_tlist_clear(vm, nlist);
        for (i = 0; i < clist->n; i++) {
            GwreThread *th = &clist->t[i];
            const GwreInst *in = &inst[th->pc];
            if (in->op == GWRE_OP_CLASS) {
                /* Most live threads sit on a class; test it inline
                 * instead of through the generic matcher. */
                int hit = 0;
                if (sp < len) {
                    if (cp >= 0 && cp < 128 && !in->fold)
                        hit = in->ascii[cp];
                    else
                        hit = gwre_class_match(&prog->classes[in->x], cp,
                                               in->fold);
                }
                if (hit) {
                    gwre_addthread(vm, nlist, th->pc + 1, sp + cplen,
                                   th->caps, &steps);
                    if (vm->err_code) break;
                }
                continue;
            }
            if (in->op == GWRE_OP_MATCH) {
                if (vm->ncaps == 2) {
                    match_caps[0] = th->caps[0];
                    match_caps[1] = th->caps[1];
                } else memcpy(match_caps, th->caps,
                              (size_t)vm->ncaps * sizeof(long));
                matched = 1;
                break; /* cut lower-priority threads */
            }
            if (sp < len && gwre_inst_matches(vm, in, cp)) {
                gwre_addthread(vm, nlist, th->pc + 1, sp + cplen,
                               th->caps, &steps);
                if (vm->err_code) break;
            }
        }
        if (vm->err_code) break;
        if (steps > prog->limits.max_steps) {
            vm->err_code = GWRE_ERR_LIMIT;
            gwre_set_err(vm->err, vm->err_cap,
                "regex: step limit exceeded (pattern/text too costly)");
            break;
        }
        {
            GwreTList *tmp = clist;
            clist = nlist;
            nlist = tmp;
        }
        if (sp >= len) break;
        sp += cplen;
        if (matched && clist->n == 0) break;
    }
    vm->steps = steps;
    if (caps0 != caps0_stack) free(caps0);
    if (vm->err_code) {
        if (match_caps != match_stack) free(match_caps);
        return vm->err_code;
    }
    if (matched && spans) {
        for (i = 0; i <= prog->ngroups; i++) {
            spans[i].start = match_caps[2 * i];
            spans[i].end = match_caps[2 * i + 1];
        }
    }
    if (match_caps != match_stack) free(match_caps);
    return matched;
}

static int gwre_check_text(const gwre_prog *prog, const char *text,
                           long text_len, char *err, long err_cap) {
    if (!prog || text_len < 0 || (text_len > 0 && !text)) {
        gwre_set_err(err, err_cap, "regex: bad argument");
        return GWRE_ERR_PATTERN;
    }
    if (text_len > prog->limits.max_text) {
        gwre_set_err(err, err_cap, "regex: text too long (limit exceeded)");
        return GWRE_ERR_LIMIT;
    }
    return GWRE_OK;
}

int gwre_search(const gwre_prog *prog, const char *text, long text_len,
                long start_pos, gwre_span *spans, char *err, long err_cap) {
    GwreVM vm;
    int rc = gwre_check_text(prog, text, text_len, err, err_cap);
    if (rc != GWRE_OK) return rc;
    if (start_pos < 0 || start_pos > text_len) {
        gwre_set_err(err, err_cap, "regex: start position out of range");
        return GWRE_ERR_PATTERN;
    }
    if (!gwre_vm_init(&vm, prog, text ? text : "", text_len, err, err_cap))
        return GWRE_ERR_NOMEM;
    rc = gwre_vm_search(&vm, start_pos, spans);
    gwre_vm_free(&vm);
    return rc;
}

static int gwre_cp_len_at(const char *text, long len, long pos) {
    long cp;
    return gwre_decode((const unsigned char *)text + pos, len - pos, &cp,
                       NULL);
}

GW_HOT static int gwre_find_all_into(const gwre_prog *prog, const char *text,
                              long text_len, gwre_span **buf, long *buf_cap,
                              long *count_out, char *err, long err_cap) {
    GwreVM vm;
    gwre_span *spans = *buf, *tmp;
    long count = 0, cap = *buf_cap, pos = 0;
    int stride, rc = gwre_check_text(prog, text, text_len, err, err_cap);
    *count_out = 0;
    if (rc != GWRE_OK) return rc;
    stride = prog->ngroups + 1;
    tmp = malloc((size_t)stride * sizeof *tmp);
    if (!tmp) {
        gwre_set_err(err, err_cap, "regex: out of memory");
        return GWRE_ERR_NOMEM;
    }
    if (!gwre_vm_init(&vm, prog, text ? text : "", text_len, err, err_cap)) {
        free(tmp);
        return GWRE_ERR_NOMEM;
    }
    while (pos <= text_len) {
        rc = prog->seq ? gwre_seq_search(&vm, pos, tmp)
                       : gwre_vm_search(&vm, pos, tmp);
        if (rc <= 0) break;
        if (count >= prog->limits.max_matches) {
            rc = GWRE_ERR_LIMIT;
            gwre_set_err(err, err_cap, "regex: too many matches (limit exceeded)");
            break;
        }
        if (count == cap) {
            /* Presize from the text length so dense find_all does not
             * pay repeated realloc copies; bounded, and the buffer is
             * freed with the result either way. */
            long ncap = cap ? cap * 2
                            : (text_len / 32 < 16 ? 16
                               : text_len / 32 > 4096 ? 4096
                                                      : text_len / 32);
            gwre_span *v = realloc(spans,
                                   (size_t)(ncap * stride) * sizeof *v);
            if (!v) {
                rc = GWRE_ERR_NOMEM;
                gwre_set_err(err, err_cap, "regex: out of memory");
                break;
            }
            spans = v;
            cap = ncap;
        }
        if (stride == 1) spans[count] = tmp[0];
        else memcpy(spans + count * stride, tmp,
                    (size_t)stride * sizeof *tmp);
        count++;
        if (tmp[0].end > tmp[0].start) {
            pos = tmp[0].end;
        } else {
            if (tmp[0].end >= text_len) { rc = 1; break; }
            pos = tmp[0].end + gwre_cp_len_at(text, text_len, tmp[0].end);
        }
    }
    gwre_vm_free(&vm);
    free(tmp);
    *buf = spans;
    *buf_cap = cap;
    if (rc < 0) return rc;
    *count_out = count;
    return GWRE_OK;
}

int gwre_find_all(const gwre_prog *prog, const char *text, long text_len,
                  gwre_matches *out, char *err, long err_cap) {
    gwre_span *buf = NULL;
    long cap = 0, count = 0;
    int rc;
    if (out) { out->spans = NULL; out->count = 0; out->ngroups = 0; }
    if (!out) return GWRE_ERR_PATTERN;
    rc = gwre_find_all_into(prog, text, text_len, &buf, &cap, &count,
                            err, err_cap);
    if (rc != GWRE_OK) { free(buf); return rc; }
    out->spans = buf;
    out->count = count;
    out->ngroups = prog->ngroups;
    return GWRE_OK;
}

void gwre_matches_free(gwre_matches *matches) {
    if (!matches) return;
    free(matches->spans);
    matches->spans = NULL;
    matches->count = 0;
}

void gwre_spans_free(gwre_spans *spans) {
    if (!spans) return;
    free(spans->spans);
    spans->spans = NULL;
    spans->count = 0;
}

/* Growable byte buffer for replace, with a hard output cap. */
typedef struct {
    char *buf;
    long len, cap, max;
    int err_code;
} GwreBuf;

static void gwre_buf_append(GwreBuf *b, const char *data, long len,
                            char *err, long err_cap) {
    if (b->err_code || len == 0) return;
    if (len < 0 || b->len > b->max - len) {
        b->err_code = GWRE_ERR_LIMIT;
        gwre_set_err(err, err_cap, "regex: replace output too large (limit exceeded)");
        return;
    }
    if (b->len + len + 1 > b->cap) {
        long cap = b->cap ? b->cap : 256;
        char *v;
        while (cap < b->len + len + 1) cap *= 2;
        v = realloc(b->buf, (size_t)cap);
        if (!v) {
            b->err_code = GWRE_ERR_NOMEM;
            gwre_set_err(err, err_cap, "regex: out of memory");
            return;
        }
        b->buf = v;
        b->cap = cap;
    }
    memcpy(b->buf + b->len, data, (size_t)len);
    b->len += len;
    b->buf[b->len] = '\0';
}

/* Expand $0..$9, ${n}, $$ into b for one match. */
static void gwre_expand_template(GwreBuf *b, const gwre_prog *prog,
                                 const char *text, const gwre_span *spans,
                                 const char *repl, long repl_len,
                                 char *err, long err_cap) {
    long i = 0;
    while (i < repl_len && !b->err_code) {
        if (repl[i] != '$' || i + 1 >= repl_len) {
            long j = i;
            while (j < repl_len && repl[j] != '$') j++;
            if (j == i) j++; /* lone trailing '$' */
            gwre_buf_append(b, repl + i, j - i, err, err_cap);
            i = j;
            continue;
        }
        if (repl[i + 1] == '$') {
            gwre_buf_append(b, "$", 1, err, err_cap);
            i += 2;
            continue;
        }
        {
            long group = -1, next = i + 2;
            if (repl[i + 1] >= '0' && repl[i + 1] <= '9') {
                group = repl[i + 1] - '0';
            } else if (repl[i + 1] == '{') {
                long j = i + 2, v = 0;
                int digits = 0;
                while (j < repl_len && repl[j] >= '0' && repl[j] <= '9') {
                    v = v * 10 + (repl[j] - '0');
                    if (v > 1000000) break;
                    j++;
                    digits++;
                }
                if (!digits || j >= repl_len || repl[j] != '}') {
                    b->err_code = GWRE_ERR_PATTERN;
                    gwre_set_err(err, err_cap,
                                 "regex error: bad ${n} in replacement");
                    return;
                }
                group = v;
                next = j + 1;
            } else {
                gwre_buf_append(b, "$", 1, err, err_cap);
                i++;
                continue;
            }
            if (group > prog->ngroups) {
                b->err_code = GWRE_ERR_PATTERN;
                gwre_set_err(err, err_cap,
                             "regex error: replacement group out of range");
                return;
            }
            if (spans[group].start >= 0)
                gwre_buf_append(b, text + spans[group].start,
                                spans[group].end - spans[group].start,
                                err, err_cap);
            i = next;
        }
    }
}

int gwre_replace(const gwre_prog *prog, const char *text, long text_len,
                 const char *replacement, long replacement_len,
                 char **out, long *out_len, char *err, long err_cap) {
    GwreVM vm;
    GwreBuf b;
    gwre_span *tmp;
    long pos = 0, search_pos = 0, matches = 0;
    int rc = gwre_check_text(prog, text, text_len, err, err_cap);
    if (out) *out = NULL;
    if (out_len) *out_len = 0;
    if (rc != GWRE_OK) return rc;
    if (!out || !out_len || replacement_len < 0 ||
        (replacement_len > 0 && !replacement)) {
        gwre_set_err(err, err_cap, "regex: bad argument");
        return GWRE_ERR_PATTERN;
    }
    if (replacement_len > GWRE_MAX_REPLACEMENT) {
        gwre_set_err(err, err_cap, "regex: replacement too long (limit exceeded)");
        return GWRE_ERR_LIMIT;
    }
    tmp = malloc((size_t)(prog->ngroups + 1) * sizeof *tmp);
    if (!tmp) {
        gwre_set_err(err, err_cap, "regex: out of memory");
        return GWRE_ERR_NOMEM;
    }
    if (!gwre_vm_init(&vm, prog, text ? text : "", text_len, err, err_cap)) {
        free(tmp);
        return GWRE_ERR_NOMEM;
    }
    memset(&b, 0, sizeof b);
    b.max = prog->limits.max_output;
    rc = GWRE_OK;
    while (search_pos <= text_len && !b.err_code) {
        int r = gwre_vm_search(&vm, search_pos, tmp);
        if (r < 0) { rc = r; break; }
        if (r == 0) break;
        if (++matches > prog->limits.max_matches) {
            rc = GWRE_ERR_LIMIT;
            gwre_set_err(err, err_cap, "regex: too many matches (limit exceeded)");
            break;
        }
        gwre_buf_append(&b, text + pos, tmp[0].start - pos, err, err_cap);
        gwre_expand_template(&b, prog, text, tmp, replacement,
                             replacement_len, err, err_cap);
        if (tmp[0].end > tmp[0].start) {
            pos = search_pos = tmp[0].end;
        } else if (tmp[0].end < text_len) {
            /* empty match: copy one codepoint verbatim, move past it */
            int n = gwre_cp_len_at(text, text_len, tmp[0].end);
            gwre_buf_append(&b, text + tmp[0].end, n, err, err_cap);
            pos = search_pos = tmp[0].end + n;
        } else {
            pos = tmp[0].end;
            break;
        }
    }
    if (rc == GWRE_OK && !b.err_code)
        gwre_buf_append(&b, text + pos, text_len - pos, err, err_cap);
    gwre_vm_free(&vm);
    free(tmp);
    if (rc != GWRE_OK || b.err_code) {
        int code = rc != GWRE_OK ? rc : b.err_code;
        free(b.buf);
        return code;
    }
    if (!b.buf) { /* empty output still returns a valid buffer */
        b.buf = malloc(1);
        if (!b.buf) {
            gwre_set_err(err, err_cap, "regex: out of memory");
            return GWRE_ERR_NOMEM;
        }
        b.buf[0] = '\0';
    }
    *out = b.buf;
    *out_len = b.len;
    return GWRE_OK;
}

int gwre_split(const gwre_prog *prog, const char *text, long text_len,
               gwre_spans *out, char *err, long err_cap) {
    GwreVM vm;
    gwre_span *parts = NULL, *tmp;
    long count = 0, cap = 0, part_start = 0, search_pos = 0, matches = 0;
    int rc = gwre_check_text(prog, text, text_len, err, err_cap);
    if (out) { out->spans = NULL; out->count = 0; }
    if (rc != GWRE_OK || !out) return rc != GWRE_OK ? rc : GWRE_ERR_PATTERN;
    tmp = malloc((size_t)(prog->ngroups + 1) * sizeof *tmp);
    if (!tmp) {
        gwre_set_err(err, err_cap, "regex: out of memory");
        return GWRE_ERR_NOMEM;
    }
    if (!gwre_vm_init(&vm, prog, text ? text : "", text_len, err, err_cap)) {
        free(tmp);
        return GWRE_ERR_NOMEM;
    }
    rc = GWRE_OK;
    for (;;) {
        gwre_span part;
        int r = 0, g;
        if (search_pos <= text_len) {
            r = gwre_vm_search(&vm, search_pos, tmp);
            if (r < 0) { rc = r; break; }
        }
        if (r == 0) {
            part.start = part_start;
            part.end = text_len;
            g = -1; /* no separator groups after the final part */
        } else {
            if (++matches > prog->limits.max_matches) {
                rc = GWRE_ERR_LIMIT;
                gwre_set_err(err, err_cap,
                             "regex: too many matches (limit exceeded)");
                break;
            }
            part.start = part_start;
            part.end = tmp[0].start;
            g = 1;
        }
        /* append part, then separator groups 1..ngroups when r == 1 */
        for (;;) {
            if (count >= 1000000L) { /* parts incl. separator groups */
                rc = GWRE_ERR_LIMIT;
                gwre_set_err(err, err_cap,
                             "regex: too many split parts (limit exceeded)");
                break;
            }
            if (count == cap) {
                long ncap = cap ? cap * 2 : 16;
                gwre_span *v = realloc(parts, (size_t)ncap * sizeof *v);
                if (!v) {
                    rc = GWRE_ERR_NOMEM;
                    gwre_set_err(err, err_cap, "regex: out of memory");
                    break;
                }
                parts = v;
                cap = ncap;
            }
            parts[count++] = part;
            if (g < 0 || g > prog->ngroups) break;
            part = tmp[g++];
        }
        if (rc != GWRE_OK || r == 0) break;
        if (tmp[0].end > tmp[0].start) {
            part_start = search_pos = tmp[0].end;
        } else if (tmp[0].end < text_len) {
            /* empty separator: next part starts here (the codepoint is
             * kept), but the scan resumes after it */
            part_start = tmp[0].end;
            search_pos = tmp[0].end + gwre_cp_len_at(text, text_len,
                                                     tmp[0].end);
        } else {
            part_start = tmp[0].end;
            search_pos = text_len + 1; /* final empty part next round */
        }
    }
    gwre_vm_free(&vm);
    free(tmp);
    if (rc != GWRE_OK) {
        free(parts);
        return rc;
    }
    out->spans = parts;
    out->count = count;
    return GWRE_OK;
}

/* ---------------- Gwejh runtime glue ----------------
 * Never aborts on a bad pattern: false / [] / unchanged text instead,
 * with gc_regex_valid to distinguish invalid from no-match. */
#ifdef GW_REGEX_WITH_GC

static gwre_prog *gc_regex_compile(gc_str pattern, gc_str flags,
                                   char *err, long err_cap) {
    gwre_prog *prog = NULL;
    if (gwre_compile(pattern.data, pattern.len, flags.data, flags.len,
                     &prog, err, err_cap) != GWRE_OK)
        return NULL;
    return prog;
}

/* One-entry cache for the last compiled pattern: command dispatch
 * and log scanning call regex_* with the same pattern in a loop, and
 * recompiling the NFA each time can cost more than the search.
 * gwre_search takes a const prog, so a cached prog is shareable;
 * a per-entry refcount keeps it alive while another thread replaces
 * the cache entry. Invalid patterns are never cached. */
typedef struct {
    gwre_prog *prog;
    int refs;
    int cached;
} GcRegexEntry;
static gw_plat_mutex gc_regex_cache_mutex = GW_PLAT_MUTEX_INIT;
static GcRegexEntry *gc_regex_cached;
static char *gc_regex_cached_pattern;
static long gc_regex_cached_pattern_len;
static char *gc_regex_cached_flags;
static long gc_regex_cached_flags_len;

static GcRegexEntry *gc_regex_acquire(gc_str pattern, gc_str flags) {
    gw_plat_mutex_lock(&gc_regex_cache_mutex);
    if (gc_regex_cached &&
        gc_regex_cached_pattern_len == pattern.len &&
        gc_regex_cached_flags_len == flags.len &&
        memcmp(gc_regex_cached_pattern, pattern.data, (size_t)pattern.len) == 0 &&
        memcmp(gc_regex_cached_flags, flags.data, (size_t)flags.len) == 0) {
        gc_regex_cached->refs++;
        GcRegexEntry *entry = gc_regex_cached;
        gw_plat_mutex_unlock(&gc_regex_cache_mutex);
        return entry;
    }
    gw_plat_mutex_unlock(&gc_regex_cache_mutex);
    gwre_prog *prog = gc_regex_compile(pattern, flags, NULL, 0);
    if (!prog) return NULL;
    GcRegexEntry *entry = malloc(sizeof(GcRegexEntry));
    char *pattern_copy = malloc((size_t)pattern.len + 1);
    char *flags_copy = malloc((size_t)flags.len + 1);
    if (!entry || !pattern_copy || !flags_copy) {
        /* Out of memory for the cache itself: run uncached. */
        free(pattern_copy); free(flags_copy);
        if (!entry) { gwre_free(prog); return NULL; }
        *entry = (GcRegexEntry){prog, 1, 0};
        return entry;
    }
    memcpy(pattern_copy, pattern.data, (size_t)pattern.len);
    memcpy(flags_copy, flags.data, (size_t)flags.len);
    *entry = (GcRegexEntry){prog, 1, 1};
    gw_plat_mutex_lock(&gc_regex_cache_mutex);
    if (gc_regex_cached) {
        gc_regex_cached->cached = 0;
        if (gc_regex_cached->refs == 0) {
            gwre_free(gc_regex_cached->prog);
            free(gc_regex_cached);
        }
    }
    free(gc_regex_cached_pattern);
    free(gc_regex_cached_flags);
    gc_regex_cached = entry;
    gc_regex_cached_pattern = pattern_copy;
    gc_regex_cached_pattern_len = pattern.len;
    gc_regex_cached_flags = flags_copy;
    gc_regex_cached_flags_len = flags.len;
    gw_plat_mutex_unlock(&gc_regex_cache_mutex);
    return entry;
}

static void gc_regex_release(GcRegexEntry *entry) {
    if (!entry) return;
    gw_plat_mutex_lock(&gc_regex_cache_mutex);
    entry->refs--;
    int dead = entry->refs == 0 && !entry->cached;
    gw_plat_mutex_unlock(&gc_regex_cache_mutex);
    if (dead) { gwre_free(entry->prog); free(entry); }
}

/* gc_string does NOT copy: it wraps the pointer (literals/arena).
 * Spans wrap the caller's text buffer, which is safe: Gwejh strings
 * are immutable and growable-buffer extension never rewrites bytes
 * below an existing length. Anything from malloc/stack must go
 * through gc_sb_finish, which copies into the arena. */
static __attribute__((always_inline)) inline gc_str gc_regex_span_str(
        gc_str text, gwre_span span) {
    if (span.start < 0) return gc_string("", 0);
    gc_int len = span.end - span.start;
    const char *data = text.data + span.start;
    /* ASCII spans (the common case) have cp == len; one word load
     * inside the text buffer proves it without a scan. */
    if (len <= 8 && span.start + 8 <= text.len) {
        unsigned long long w;
        memcpy(&w, data, 8);
        if (len < 8) w &= (1ULL << (len * 8)) - 1;
        if (!(w & 0x8080808080808080ULL))
            return make_str(data, len, 0, len);
    }
    return gc_string(data, len);
}

static gc_str gc_regex_copy_str(const char *data, long len) {
    gc_sb sb;
    gc_sb_init(&sb);
    gc_sb_append(&sb, data, len);
    return gc_sb_finish(&sb);
}

static gc_arr gc_regex_match_arr(gc_str text, const gwre_span *spans,
                                 int ngroups) {
    gc_arr out = gc_array(ngroups + 1, GC_STR);
    int i;
    for (i = 0; i <= ngroups; i++)
        ((gc_str *)out.data)[i] = gc_regex_span_str(text, spans[i]);
    return out;
}

gc_bool gc_regex_match(gc_str pattern, gc_str text, gc_str flags) {
    GcRegexEntry *entry = gc_regex_acquire(pattern, flags);
    gwre_prog *prog = entry ? entry->prog : NULL;
    gwre_span *spans;
    int rc;
    if (!prog) return 0;
    spans = malloc((size_t)(gwre_ngroups(prog) + 1) * sizeof *spans);
    if (!spans) {
        gc_regex_release(entry);
        return 0;
    }
    rc = gwre_search(prog, text.data, text.len, 0, spans, NULL, 0);
    free(spans);
    gc_regex_release(entry);
    return rc == 1;
}

gc_arr gc_regex_find(gc_str pattern, gc_str text, gc_str flags) {
    GcRegexEntry *entry = gc_regex_acquire(pattern, flags);
    gwre_prog *prog = entry ? entry->prog : NULL;
    gwre_span *spans;
    gc_arr out;
    int rc;
    if (!prog) return gc_array(0, GC_STR);
    spans = malloc((size_t)(gwre_ngroups(prog) + 1) * sizeof *spans);
    if (!spans) {
        gc_regex_release(entry);
        return gc_array(0, GC_STR);
    }
    rc = gwre_search(prog, text.data, text.len, 0, spans, NULL, 0);
    out = rc == 1 ? gc_regex_match_arr(text, spans, gwre_ngroups(prog))
                  : gc_array(0, GC_STR);
    free(spans);
    gc_regex_release(entry);
    return out;
}

GW_HOT gc_arr gc_regex_find_all(gc_str pattern, gc_str text, gc_str flags) {
    GcRegexEntry *entry = gc_regex_acquire(pattern, flags);
    gwre_prog *prog = entry ? entry->prog : NULL;
    /* Reusable per-thread span scratch: a fresh malloc per call
     * mmaps under the payload musl and refaults on every growth
     * step. No user code runs while the spans are live, so one
     * buffer per thread is safe; oversized buffers are dropped.
     * It lives in GcThreadState, not _Thread_local: TLS
     * relocations in the runtime object cannot be linked by the
     * embedded TinyCC. */
    GcThreadState *state = gc_state();
    gwre_span *span_buf = state->regex_span_buf;
    long span_cap = state->regex_span_cap;
    long count = 0, i;
    int stride;
    gc_arr out;
    if (!prog) return gc_array(0, GC_ARR);
    if (gwre_find_all_into(prog, text.data, text.len, &span_buf,
                           &span_cap, &count, NULL, 0) != GWRE_OK) {
        state->regex_span_buf = span_buf;
        state->regex_span_cap = span_cap;
        gc_regex_release(entry);
        return gc_array(0, GC_ARR);
    }
    state->regex_span_buf = span_buf;
    state->regex_span_cap = span_cap;
    stride = prog->ngroups + 1;
    /* Outer rows and every inner [str] in one arena block instead
     * of an allocation per match (or two); inner arrays keep
     * cap 0, so append still copies. Interior row pointers keep
     * the block alive under the conservative collector. */
    {
        size_t row_bytes = (size_t)count * sizeof(gc_arr);
        size_t str_bytes = (size_t)count * (size_t)stride * sizeof(gc_str);
        char *block = allocate(row_bytes + str_bytes);
        gc_arr *rows = (gc_arr *)block;
        gc_str *storage = (gc_str *)(block + row_bytes);
        if (stride == 1 && prog->seq) {
            /* Seq atoms match ASCII bytes only, so cp == len and
             * the span needs no UTF-8 scan or word check. */
            for (i = 0; i < count; i++) {
                long start = span_buf[i].start;
                long mlen = span_buf[i].end - start;
                storage[i] = make_str(text.data + start, mlen, 0, mlen);
                rows[i] = (gc_arr){storage + i, 1, 0, 0, GC_STR, 0};
            }
        } else {
            for (i = 0; i < count; i++) {
                gc_str *row = storage + i * stride;
                for (int g = 0; g < stride; g++)
                    row[g] = gc_regex_span_str(text, span_buf[i * stride + g]);
                rows[i] = (gc_arr){row, stride, 0, 0, GC_STR, 0};
            }
        }
        out = (gc_arr){rows, count, 0, 0, GC_ARR, 0};
    }
    if (span_cap > 262144) {
        free(span_buf);
        state->regex_span_buf = NULL;
        state->regex_span_cap = 0;
    }
    gc_regex_release(entry);
    return out;
}

gc_str gc_regex_replace(gc_str pattern, gc_str text, gc_str replacement,
                        gc_str flags) {
    GcRegexEntry *entry = gc_regex_acquire(pattern, flags);
    gwre_prog *prog = entry ? entry->prog : NULL;
    char *buf = NULL;
    long len = 0;
    gc_str out;
    if (!prog) return text;
    if (gwre_replace(prog, text.data, text.len, replacement.data,
                     replacement.len, &buf, &len, NULL, 0) != GWRE_OK) {
        gc_regex_release(entry);
        return text;
    }
    out = gc_regex_copy_str(buf, len);
    free(buf);
    gc_regex_release(entry);
    return out;
}

gc_arr gc_regex_split(gc_str pattern, gc_str text, gc_str flags) {
    GcRegexEntry *entry = gc_regex_acquire(pattern, flags);
    gwre_prog *prog = entry ? entry->prog : NULL;
    gwre_spans parts;
    gc_arr out;
    long i;
    if (!prog) {
        out = gc_array(1, GC_STR);
        ((gc_str *)out.data)[0] = text;
        return out;
    }
    if (gwre_split(prog, text.data, text.len, &parts, NULL, 0) != GWRE_OK) {
        gc_regex_release(entry);
        out = gc_array(1, GC_STR);
        ((gc_str *)out.data)[0] = text;
        return out;
    }
    out = gc_array(parts.count, GC_STR);
    for (i = 0; i < parts.count; i++)
        ((gc_str *)out.data)[i] = gc_regex_span_str(text, parts.spans[i]);
    gwre_spans_free(&parts);
    gc_regex_release(entry);
    return out;
}

gc_arr gc_regex_valid(gc_str pattern, gc_str flags) {
    char err[192];
    gc_arr out;
    if (gwre_valid(pattern.data, pattern.len, flags.data, flags.len, err,
                   sizeof err) == GWRE_OK)
        return gc_array(0, GC_STR);
    out = gc_array(1, GC_STR);
    ((gc_str *)out.data)[0] = gc_regex_copy_str(err, (long)strlen(err));
    return out;
}

#endif /* GW_REGEX_WITH_GC */


/* ---- v0.8 glue: optional/result/enum + stdlib wrappers ---- */


gc_arr gc_opt_none(int tag, void *aux) {
    gc_arr a = gc_array(0, tag);
    a.aux = aux;
    return a;
}
gc_arr gc_opt_some(const void *value, int tag, void *aux) {
    gc_arr a = gc_array(1, tag);
    a.aux = aux;
    memcpy(a.data, value, width(tag));
    return a;
}
gc_arr gc_result_ok(const void *value, int tag, void *aux) {
    return gc_opt_some(value, tag, aux);
}
gc_arr gc_result_err(const void *value, int tag, void *aux) {
    gc_arr a = gc_array(2, tag);
    a.aux = aux;
    memcpy(a.data, value, width(tag));
    memcpy((char *)a.data + width(tag), value, width(tag));
    return a;
}
gc_str gc_enum_str(gc_int value, gc_str *names, gc_int count) {
    if (value < 0 || value >= count) return gc_string("?", 1);
    return names[value];
}
gc_slot gc_slot_at(gc_arr a, gc_int i) {
    gc_slot slot;
    memset(&slot, 0, sizeof slot);
    if (a.tag == GC_RANGE) slot.i = a.first + i;
    else memcpy(&slot, (char *)a.data + (size_t)i * width(a.tag), width(a.tag));
    return slot;
}
gc_str gc_opt_str(gc_arr a, int tag, void *aux) {
    if (a.len == 0) return gc_string("none", 4);
    gc_sb sb; gc_sb_init(&sb);
    gc_sb_append(&sb, "some(", 5);
    gc_slot_str_append(gc_slot_at(a, 0), tag, aux, &sb);
    gc_sb_append(&sb, ")", 1);
    return gc_sb_finish(&sb);
}
gc_str gc_opt_enum_str(gc_arr a, gc_str *names, gc_int count) {
    if (a.len == 0) return gc_string("none", 4);
    gc_sb sb; gc_sb_init(&sb);
    gc_sb_append(&sb, "some(", 5);
    gc_str name = gc_enum_str(gc_slot_at(a, 0).i, names, count);
    gc_sb_append(&sb, name.data, name.len);
    gc_sb_append(&sb, ")", 1);
    return gc_sb_finish(&sb);
}
gc_str gc_result_str(gc_arr a, int ok_tag, void *ok_aux, int err_tag, void *err_aux) {
    gc_sb sb; gc_sb_init(&sb);
    if (a.len == 2) {
        gc_sb_append(&sb, "err(", 4);
        gc_slot_str_append(gc_slot_at(a, 0), err_tag, err_aux, &sb);
    } else {
        gc_sb_append(&sb, "ok(", 3);
        gc_slot_str_append(gc_slot_at(a, 0), ok_tag, ok_aux, &sb);
    }
    gc_sb_append(&sb, ")", 1);
    return gc_sb_finish(&sb);
}
gc_arr gc_opt_field(gc_arr a, gc_int index, int tag, void *aux) {
    if (a.len == 0) return gc_opt_none(tag, aux);
    gc_rec rec = ((gc_rec *)a.data)[0];
    gc_slot slot = rec[index];
    return gc_opt_some(&slot, tag, aux);
}
gc_str gc_char_at(gc_str s, gc_int index, gc_int loc) {
    if (index < 0 || index >= s.cp) fail(loc, "R002 index out of range");
    gc_int cp = 0;
    for (gc_int i = 0; i < s.len; i++) {
        if ((s.data[i] & 0xc0) != 0x80) {
            if (cp == index) {
                gc_int j = i + 1;
                while (j < s.len && (s.data[j] & 0xc0) == 0x80) j++;
                return gc_string(s.data + i, j - i);
            }
            cp++;
        }
    }
    fail(loc, "R002 index out of range");
    return gc_string("", 0);
}
gc_str gc_slice_str(gc_str s, gc_int start, gc_int end) {
    if (start < 0) start = 0;
    if (end > s.cp) end = s.cp;
    if (end < start) end = start;
    gc_int cp = 0, from = s.len, to = s.len;
    for (gc_int i = 0; i <= s.len; i++) {
        if (i == s.len || (s.data[i] & 0xc0) != 0x80) {
            if (cp == start) from = i;
            if (cp == end) { to = i; break; }
            cp++;
        }
    }
    if (start >= s.cp) return gc_string("", 0);
    return gc_string(s.data + from, to - from);
}
gc_arr gc_concat_arr(gc_arr a, gc_arr b) {
    if (a.len == 0) return b;
    if (b.len == 0) return a;
    gc_arr out = gc_array(a.len + b.len, a.tag == GC_RANGE ? GC_INT : a.tag);
    out.aux = a.aux ? a.aux : b.aux;
    size_t w = width(out.tag);
    for (gc_int i = 0; i < a.len; i++) {
        gc_slot slot = gc_slot_at(a, i);
        memcpy((char *)out.data + (size_t)i * w, &slot, w);
    }
    for (gc_int i = 0; i < b.len; i++) {
        gc_slot slot = gc_slot_at(b, i);
        memcpy((char *)out.data + (size_t)(a.len + i) * w, &slot, w);
    }
    return out;
}
gc_arr gc_first(gc_arr a, int tag, void *aux) {
    if (a.len == 0) return gc_opt_none(tag, aux);
    gc_slot slot = gc_slot_at(a, 0);
    return gc_opt_some(&slot, tag, aux);
}
gc_arr gc_last(gc_arr a, int tag, void *aux) {
    if (a.len == 0) return gc_opt_none(tag, aux);
    gc_slot slot = gc_slot_at(a, a.len - 1);
    return gc_opt_some(&slot, tag, aux);
}
gc_slot gc_get_or(gc_arr a, gc_int index, gc_slot fallback, int tag) {
    (void)tag;
    if (index < 0 || index >= a.len) return fallback;
    return gc_slot_at(a, index);
}
gc_slot gc_choice(gc_arr a, gc_int loc) {
    if (a.len == 0) fail(loc, "R010 choice from empty array");
    gc_arr r = gc_rand_int_try(0, a.len - 1);
    gc_int index = r.len ? ((gc_int *)r.data)[0] : 0;
    return gc_slot_at(a, index);
}
gc_str gc_join(gc_arr parts, gc_str sep, gc_int loc) {
    gc_arr r = gc_join_try(parts, sep);
    if (r.len == 0) fail(loc, "R010 join result too large");
    return ((gc_str *)r.data)[0];
}
gc_str gc_replace(gc_str s, gc_str from, gc_str to, gc_int loc) {
    gc_arr r = gc_replace_try(s, from, to, -1);
    if (r.len == 0) fail(loc, "R010 replace result too large or empty search text");
    return ((gc_str *)r.data)[0];
}
gc_str gc_repeat(gc_str s, gc_int n, gc_int loc) {
    gc_arr r = gc_str_repeat_try(s, n);
    if (r.len == 0) fail(loc, "R010 repeat count or result too large");
    return ((gc_str *)r.data)[0];
}
gc_str gc_pad_start(gc_str s, gc_int width_cp, gc_str pad) {
    if (pad.len == 0 || s.cp >= width_cp) return s;
    gc_sb sb; gc_sb_init(&sb);
    for (gc_int i = s.cp; i < width_cp; i++) gc_sb_append_str(&sb, pad);
    gc_sb_append_str(&sb, s);
    return gc_sb_finish(&sb);
}
gc_str gc_pad_end(gc_str s, gc_int width_cp, gc_str pad) {
    if (pad.len == 0 || s.cp >= width_cp) return s;
    gc_sb sb; gc_sb_init(&sb);
    gc_sb_append_str(&sb, s);
    for (gc_int i = s.cp; i < width_cp; i++) gc_sb_append_str(&sb, pad);
    return gc_sb_finish(&sb);
}
gc_arr gc_sort(gc_arr a, gc_int loc) {
    gc_arr r = gc_sort_try(a);
    if (r.len == 0 && a.len > 0) fail(loc, "R010 sort failed (too large or unorderable)");
    return r.len ? ((gc_arr *)r.data)[0] : a;
}
gc_arr gc_reverse(gc_arr a, gc_int loc) {
    gc_arr r = gc_reverse_try(a);
    if (r.len == 0 && a.len > 0) fail(loc, "R010 reverse failed (too large)");
    return r.len ? ((gc_arr *)r.data)[0] : a;
}
gc_arr gc_unique(gc_arr a, gc_int loc) {
    gc_arr r = gc_unique_try(a);
    if (r.len == 0 && a.len > 0) fail(loc, "R010 unique failed (too large)");
    return r.len ? ((gc_arr *)r.data)[0] : a;
}
gc_arr gc_shuffle(gc_arr a, gc_int loc) {
    gc_arr r = gc_shuffle_try(a);
    if (r.len == 0 && a.len > 0) fail(loc, "R010 shuffle failed");
    return r.len ? ((gc_arr *)r.data)[0] : a;
}
gc_int gc_rand_int(gc_int lo, gc_int hi, gc_int loc) {
    gc_arr r = gc_rand_int_try(lo, hi);
    if (r.len == 0) fail(loc, "R010 rand_int needs lo <= hi");
    return ((gc_int *)r.data)[0];
}
gc_float gc_rand_float(void) {
    gc_arr r = gc_rand_float_try();
    return r.len ? ((gc_float *)r.data)[0] : 0.0;
}
gc_bool gc_parse_bool(gc_str s, gc_int loc) {
    if (s.len == 4 && memcmp(s.data, "true", 4) == 0) return 1;
    if (s.len == 5 && memcmp(s.data, "false", 5) == 0) return 0;
    if (s.len == 1 && s.data[0] == '1') return 1;
    if (s.len == 1 && s.data[0] == '0') return 0;
    fail(loc, "R003 cannot parse bool (use true/false)");
    return 0;
}
gc_str gc_input_prompt(gc_str prompt) {
    fwrite(prompt.data, 1, (size_t)prompt.len, stdout);
    fflush(stdout);
    return gc_input();
}
gc_bool gc_map_clear(gc_map *map) {
    gc_arr keys = gc_map_keys(map);
    for (gc_int i = 0; i < keys.len; i++) gc_map_del(map, ((gc_str *)keys.data)[i]);
    return 1;
}
gc_map *gc_map_merge(gc_map *a, gc_map *b) {
    gc_map *out = gc_map_new(a->tag, a->aux);
    gc_arr keys = gc_map_keys(a);
    for (gc_int i = 0; i < keys.len; i++) {
        gc_str key = ((gc_str *)keys.data)[i];
        gc_map_set(out, key, gc_map_get_or(a, key, gc_map_get_or(b, key, (gc_slot){0})));
    }
    keys = gc_map_keys(b);
    for (gc_int i = 0; i < keys.len; i++) {
        gc_str key = ((gc_str *)keys.data)[i];
        gc_map_set(out, key, gc_map_get_or(b, key, (gc_slot){0}));
    }
    return out;
}

/* ---- date/time (WIB = UTC+7, no DST) ---- */
gc_int gc_wall_ms(void) { return (gc_int)gw_plat_wall_ms(); }
static void civil_from_days(gc_int z, gc_int *y, gc_int *m, gc_int *d) {
    z += 719468;
    gc_int era = (z >= 0 ? z : z - 146096) / 146097;
    gc_int doe = z - era * 146097;
    gc_int yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    gc_int yy = yoe + era * 400;
    gc_int doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    gc_int mp = (5 * doy + 2) / 153;
    *d = doy - (153 * mp + 2) / 5 + 1;
    *m = mp + (mp < 10 ? 3 : -9);
    *y = yy + (*m <= 2);
}
gc_int days_from_civil(gc_int y, gc_int m, gc_int d) {
    y -= m <= 2;
    gc_int era = (y >= 0 ? y : y - 399) / 400;
    gc_int yoe = y - era * 400;
    gc_int doy = (153 * (m + (m > 2 ? -3 : 9)) + 2) / 5 + d - 1;
    gc_int doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    return era * 146097 + doe - 719468;
}
static void wib_parts(gc_int ms, gc_int out[7]) {
    gc_int local = ms + 7LL * 3600 * 1000;
    gc_int days = local / 86400000LL;
    gc_int rem = local % 86400000LL;
    if (rem < 0) { rem += 86400000LL; days--; }
    civil_from_days(days, &out[0], &out[1], &out[2]);
    out[3] = rem / 3600000; out[4] = (rem / 60000) % 60; out[5] = (rem / 1000) % 60;
    gc_int wd = (days + 4) % 7; /* 1970-01-01 Thursday; 0=Sunday */
    if (wd < 0) wd += 7;
    out[6] = wd == 0 ? 7 : wd; /* Monday=1 .. Sunday=7 */
}
gc_str gc_format_wib(gc_int ms) {
    gc_int p[7]; wib_parts(ms, p);
    char buf[64];
    int n = snprintf(buf, sizeof buf, "%04lld-%02lld-%02lld %02lld:%02lld:%02lld WIB",
                     p[0], p[1], p[2], p[3], p[4], p[5]);
    gc_sb sb; gc_sb_init(&sb); gc_sb_append(&sb, buf, n);
    return gc_sb_finish(&sb);
}
gc_arr gc_date_parts_wib(gc_int ms) {
    gc_int p[7]; wib_parts(ms, p);
    gc_arr a = gc_array(7, GC_INT);
    memcpy(a.data, p, sizeof p);
    return a;
}
gc_arr gc_parse_date(gc_str s) {
    gc_int v[6] = {0, 0, 0, 0, 0, 0};
    const char *p = s.data;
    const char *end = s.data + s.len;
    int fields = 0;
    while (p < end && fields < 6) {
        if (*p < '0' || *p > '9') break;
        gc_int n = 0;
        while (p < end && *p >= '0' && *p <= '9') n = n * 10 + (*p++ - '0');
        v[fields++] = n;
        if (p < end && (*p == '-' || *p == ' ' || *p == ':' || *p == 'T')) p++;
        else break;
    }
    if (fields < 3 || p != end) return gc_opt_none(GC_INT, 0);
    if (v[1] < 1 || v[1] > 12 || v[2] < 1 || v[2] > 31 || v[3] > 23 || v[4] > 59 || v[5] > 60)
        return gc_opt_none(GC_INT, 0);
    gc_int days = days_from_civil(v[0], v[1], v[2]);
    gc_int y, m, d; civil_from_days(days, &y, &m, &d);
    if (y != v[0] || m != v[1] || d != v[2]) return gc_opt_none(GC_INT, 0);
    gc_int ms = days * 86400000LL + ((v[3] - 7) * 3600 + v[4] * 60 + v[5]) * 1000LL;
    return gc_opt_some(&ms, GC_INT, 0);
}

/* ---- JSON text helpers ---- */
gc_bool gc_json_valid(gc_str s) { return gc_json_parse(s).len > 0; }
gc_rec json_root(gc_str s) {
    gc_arr r = gc_json_parse(s);
    return r.len ? ((gc_rec *)r.data)[0] : NULL;
}
gc_str gc_json_get_str(gc_str doc, gc_str key, gc_str fallback) {
    gc_rec root = json_root(doc);
    if (!root) return fallback;
    gc_arr got = gc_json_get(root, key);
    if (!got.len) return fallback;
    return gc_json_as_str_or(((gc_rec *)got.data)[0], fallback);
}
gc_int gc_json_get_int(gc_str doc, gc_str key, gc_int fallback) {
    gc_rec root = json_root(doc);
    if (!root) return fallback;
    gc_arr got = gc_json_get(root, key);
    if (!got.len) return fallback;
    return gc_json_as_int_or(((gc_rec *)got.data)[0], fallback);
}
gc_float gc_json_get_float(gc_str doc, gc_str key, gc_float fallback) {
    gc_rec root = json_root(doc);
    if (!root) return fallback;
    gc_arr got = gc_json_get(root, key);
    if (!got.len) return fallback;
    return gc_json_as_float_or(((gc_rec *)got.data)[0], fallback);
}
gc_bool gc_json_get_bool(gc_str doc, gc_str key, gc_bool fallback) {
    gc_rec root = json_root(doc);
    if (!root) return fallback;
    gc_arr got = gc_json_get(root, key);
    if (!got.len) return fallback;
    return gc_json_as_bool_or(((gc_rec *)got.data)[0], fallback);
}
gc_arr gc_json_keys_text(gc_str doc) {
    gc_rec root = json_root(doc);
    if (!root) return gc_array(0, GC_STR);
    return gc_json_keys(root);
}
gc_int gc_json_len_text(gc_str doc) {
    gc_rec root = json_root(doc);
    if (!root) return -1;
    return gc_json_len(root);
}
gc_str gc_json_escape(gc_str s) {
    gc_arr r = gc_json_quote_try(s);
    if (r.len) return ((gc_str *)r.data)[0];
    gc_sb sb; gc_sb_init(&sb);
    gc_sb_append(&sb, "\"", 1); gc_sb_append_str(&sb, s); gc_sb_append(&sb, "\"", 1);
    return gc_sb_finish(&sb);
}
gc_str gc_json_stringify(gc_rec j) {
    gc_arr r = gc_json_stringify_try(j);
    return r.len ? ((gc_str *)r.data)[0] : gc_string("null", 4);
}
static void json_slot_append(gc_sb *sb, gc_slot slot, int tag, void *aux, int depth);
static void json_arr_append(gc_sb *sb, gc_arr a, int depth) {
    gc_sb_append(sb, "[", 1);
    for (gc_int i = 0; i < a.len; i++) {
        if (i) gc_sb_append(sb, ",", 1);
        json_slot_append(sb, gc_slot_at(a, i), a.tag == GC_RANGE ? GC_INT : a.tag, a.aux, depth + 1);
    }
    gc_sb_append(sb, "]", 1);
}
static void json_slot_append(gc_sb *sb, gc_slot slot, int tag, void *aux, int depth) {
    if (depth > 64) { gc_sb_append(sb, "null", 4); return; }
    char buf[64]; int n;
    switch (tag) {
    case GC_INT: n = snprintf(buf, sizeof buf, "%lld", slot.i); gc_sb_append(sb, buf, n); break;
    case GC_FLOAT:
        if (slot.f != slot.f || slot.f > 1.7976931348623157e308 || slot.f < -1.7976931348623157e308)
            gc_sb_append(sb, "null", 4);
        else { n = snprintf(buf, sizeof buf, "%.17g", slot.f); gc_sb_append(sb, buf, n); }
        break;
    case GC_BOOL: gc_sb_append(sb, slot.b ? "true" : "false", slot.b ? 4 : 5); break;
    case GC_STR: case GC_BYTES: {
        gc_str q = gc_json_escape(slot.s);
        gc_sb_append_str(sb, q);
        break;
    }
    case GC_ARR: json_arr_append(sb, slot.a, depth); break;
    case GC_MAP: {
        gc_sb_append(sb, "{", 1);
        gc_arr keys = gc_map_keys(slot.m);
        for (gc_int i = 0; i < keys.len; i++) {
            if (i) gc_sb_append(sb, ",", 1);
            gc_str key = ((gc_str *)keys.data)[i];
            gc_sb_append_str(sb, gc_json_escape(key));
            gc_sb_append(sb, ":", 1);
            json_slot_append(sb, gc_map_get_or(slot.m, key, (gc_slot){0}), slot.m->tag, slot.m->aux, depth + 1);
        }
        gc_sb_append(sb, "}", 1);
        break;
    }
    case GC_REC: {
        gc_str text = aux ? ((gc_rec_desc *)aux)->str_fn(slot.r) : gc_string("null", 4);
        gc_sb_append_str(sb, gc_json_escape(text));
        break;
    }
    default: gc_sb_append(sb, "null", 4); break;
    }
}
gc_str gc_json_stringify_slot(gc_slot slot, int tag, void *aux) {
    gc_sb sb; gc_sb_init(&sb);
    json_slot_append(&sb, slot, tag, aux, 0);
    return gc_sb_finish(&sb);
}

/* ---- encoding ---- */
static const char b64chars[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
gc_str gc_base64_encode(gc_str s) {
    gc_sb sb; gc_sb_init(&sb);
    for (gc_int i = 0; i < s.len; i += 3) {
        unsigned a = (unsigned char)s.data[i];
        unsigned b = i + 1 < s.len ? (unsigned char)s.data[i + 1] : 0;
        unsigned c = i + 2 < s.len ? (unsigned char)s.data[i + 2] : 0;
        char out[4];
        out[0] = b64chars[a >> 2];
        out[1] = b64chars[((a & 3) << 4) | (b >> 4)];
        out[2] = i + 1 < s.len ? b64chars[((b & 15) << 2) | (c >> 6)] : '=';
        out[3] = i + 2 < s.len ? b64chars[c & 63] : '=';
        gc_sb_append(&sb, out, 4);
    }
    return gc_sb_finish(&sb);
}
static int b64val(char c) {
    if (c >= 'A' && c <= 'Z') return c - 'A';
    if (c >= 'a' && c <= 'z') return c - 'a' + 26;
    if (c >= '0' && c <= '9') return c - '0' + 52;
    if (c == '+') return 62;
    if (c == '/') return 63;
    return -1;
}
gc_arr gc_base64_decode(gc_str s) {
    gc_sb sb; gc_sb_init(&sb);
    int acc = 0, bits = 0;
    for (gc_int i = 0; i < s.len; i++) {
        char c = s.data[i];
        if (c == '=' || c == '\n' || c == '\r' || c == ' ' || c == '\t') continue;
        int v = b64val(c);
        if (v < 0) { gc_str empty = gc_sb_finish(&sb); (void)empty; return gc_array(0, GC_BYTES); }
        acc = (acc << 6) | v; bits += 6;
        if (bits >= 8) {
            bits -= 8;
            char byte = (char)((acc >> bits) & 0xff);
            gc_sb_append(&sb, &byte, 1);
        }
    }
    gc_str out = gc_sb_finish(&sb);
    gc_arr a = gc_array(1, GC_BYTES);
    ((gc_str *)a.data)[0] = out;
    return a;
}
gc_str gc_url_encode(gc_str s) {
    gc_sb sb; gc_sb_init(&sb);
    for (gc_int i = 0; i < s.len; i++) {
        unsigned char c = (unsigned char)s.data[i];
        if ((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9')
            || c == '-' || c == '_' || c == '.' || c == '~') {
            gc_sb_append(&sb, s.data + i, 1);
        } else {
            char buf[4]; int n = snprintf(buf, sizeof buf, "%%%02X", c);
            gc_sb_append(&sb, buf, n);
        }
    }
    return gc_sb_finish(&sb);
}
static int hexval(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}
gc_str gc_url_decode(gc_str s) {
    gc_sb sb; gc_sb_init(&sb);
    for (gc_int i = 0; i < s.len; i++) {
        if (s.data[i] == '%' && i + 2 < s.len && hexval(s.data[i + 1]) >= 0 && hexval(s.data[i + 2]) >= 0) {
            char byte = (char)(hexval(s.data[i + 1]) * 16 + hexval(s.data[i + 2]));
            gc_sb_append(&sb, &byte, 1);
            i += 2;
        } else if (s.data[i] == '+') {
            gc_sb_append(&sb, " ", 1);
        } else {
            gc_sb_append(&sb, s.data + i, 1);
        }
    }
    return gc_sb_finish(&sb);
}
gc_int gc_crc32(gc_str s) {
    unsigned crc = 0xffffffffu;
    for (gc_int i = 0; i < s.len; i++) {
        crc ^= (unsigned char)s.data[i];
        for (int k = 0; k < 8; k++) crc = (crc >> 1) ^ (0xedb88320u & (unsigned)-(int)(crc & 1));
    }
    return (gc_int)(crc ^ 0xffffffffu);
}

/* SHA-1 and MD5 (compact, for checksums/legacy APIs; not for passwords). */
#define ROL(x, n) (((x) << (n)) | ((x) >> (32 - (n))))
gc_str digest_hex(const unsigned char *digest, int len) {
    static const char hexd[] = "0123456789abcdef";
    gc_sb sb; gc_sb_init(&sb);
    for (int i = 0; i < len; i++) {
        char out[2] = {hexd[digest[i] >> 4], hexd[digest[i] & 15]};
        gc_sb_append(&sb, out, 2);
    }
    return gc_sb_finish(&sb);
}
gc_str gc_sha1(gc_str s) {
    unsigned h[5] = {0x67452301u, 0xefcdab89u, 0x98badcfeu, 0x10325476u, 0xc3d2e1f0u};
    gc_int total = ((s.len + 9 + 63) / 64) * 64;
    unsigned char *msg = scratch_alloc(total > 0 ? (size_t)total : 64);
    memset(msg, 0, (size_t)total);
    memcpy(msg, s.data, (size_t)s.len);
    msg[s.len] = 0x80;
    unsigned long long bits = (unsigned long long)s.len * 8;
    for (int i = 0; i < 8; i++) msg[total - 1 - i] = (unsigned char)(bits >> (8 * i));
    for (gc_int off = 0; off < total; off += 64) {
        unsigned w[80];
        for (int i = 0; i < 16; i++)
            w[i] = (msg[off + 4*i] << 24) | (msg[off + 4*i + 1] << 16) | (msg[off + 4*i + 2] << 8) | msg[off + 4*i + 3];
        for (int i = 16; i < 80; i++) w[i] = ROL(w[i-3] ^ w[i-8] ^ w[i-14] ^ w[i-16], 1);
        unsigned a = h[0], b = h[1], c = h[2], d = h[3], e = h[4];
        for (int i = 0; i < 80; i++) {
            unsigned f, k;
            if (i < 20) { f = (b & c) | (~b & d); k = 0x5a827999u; }
            else if (i < 40) { f = b ^ c ^ d; k = 0x6ed9eba1u; }
            else if (i < 60) { f = (b & c) | (b & d) | (c & d); k = 0x8f1bbcdcu; }
            else { f = b ^ c ^ d; k = 0xca62c1d6u; }
            unsigned tmp = ROL(a, 5) + f + e + k + w[i];
            e = d; d = c; c = ROL(b, 30); b = a; a = tmp;
        }
        h[0] += a; h[1] += b; h[2] += c; h[3] += d; h[4] += e;
    }
    free(msg);
    unsigned char digest[20];
    for (int i = 0; i < 5; i++) for (int j = 0; j < 4; j++) digest[4*i+j] = (unsigned char)(h[i] >> (24 - 8*j));
    return digest_hex(digest, 20);
}
gc_str gc_md5(gc_str s) {
    static const unsigned K[64] = {
        0xd76aa478u,0xe8c7b756u,0x242070dbu,0xc1bdceeeu,0xf57c0fafu,0x4787c62au,0xa8304613u,0xfd469501u,
        0x698098d8u,0x8b44f7afu,0xffff5bb1u,0x895cd7beu,0x6b901122u,0xfd987193u,0xa679438eu,0x49b40821u,
        0xf61e2562u,0xc040b340u,0x265e5a51u,0xe9b6c7aau,0xd62f105du,0x02441453u,0xd8a1e681u,0xe7d3fbc8u,
        0x21e1cde6u,0xc33707d6u,0xf4d50d87u,0x455a14edu,0xa9e3e905u,0xfcefa3f8u,0x676f02d9u,0x8d2a4c8au,
        0xfffa3942u,0x8771f681u,0x6d9d6122u,0xfde5380cu,0xa4beea44u,0x4bdecfa9u,0xf6bb4b60u,0xbebfbc70u,
        0x289b7ec6u,0xeaa127fau,0xd4ef3085u,0x04881d05u,0xd9d4d039u,0xe6db99e5u,0x1fa27cf8u,0xc4ac5665u,
        0xf4292244u,0x432aff97u,0xab9423a7u,0xfc93a039u,0x655b59c3u,0x8f0ccc92u,0xffeff47du,0x85845dd1u,
        0x6fa87e4fu,0xfe2ce6e0u,0xa3014314u,0x4e0811a1u,0xf7537e82u,0xbd3af235u,0x2ad7d2bbu,0xeb86d391u};
    static const int S[64] = {7,12,17,22,7,12,17,22,7,12,17,22,7,12,17,22,
        5,9,14,20,5,9,14,20,5,9,14,20,5,9,14,20,
        4,11,16,23,4,11,16,23,4,11,16,23,4,11,16,23,
        6,10,15,21,6,10,15,21,6,10,15,21,6,10,15,21};
    unsigned a0 = 0x67452301u, b0 = 0xefcdab89u, c0 = 0x98badcfeu, d0 = 0x10325476u;
    gc_int total = ((s.len + 9 + 63) / 64) * 64;
    unsigned char *msg = scratch_alloc(total > 0 ? (size_t)total : 64);
    memset(msg, 0, (size_t)total);
    memcpy(msg, s.data, (size_t)s.len);
    msg[s.len] = 0x80;
    unsigned long long bits = (unsigned long long)s.len * 8;
    for (int i = 0; i < 8; i++) msg[total - 8 + i] = (unsigned char)(bits >> (8 * i));
    for (gc_int off = 0; off < total; off += 64) {
        unsigned M[16];
        for (int i = 0; i < 16; i++)
            M[i] = msg[off+4*i] | (msg[off+4*i+1] << 8) | (msg[off+4*i+2] << 16) | ((unsigned)msg[off+4*i+3] << 24);
        unsigned A = a0, B = b0, C = c0, D = d0;
        for (int i = 0; i < 64; i++) {
            unsigned F; int g;
            if (i < 16) { F = (B & C) | (~B & D); g = i; }
            else if (i < 32) { F = (D & B) | (~D & C); g = (5*i + 1) % 16; }
            else if (i < 48) { F = B ^ C ^ D; g = (3*i + 5) % 16; }
            else { F = C ^ (B | ~D); g = (7*i) % 16; }
            unsigned tmp = D; D = C; C = B;
            B = B + ROL(A + F + K[i] + M[g], S[i]);
            A = tmp;
        }
        a0 += A; b0 += B; c0 += C; d0 += D;
    }
    free(msg);
    unsigned char digest[16];
    unsigned hs[4] = {a0, b0, c0, d0};
    for (int i = 0; i < 4; i++) for (int j = 0; j < 4; j++) digest[4*i+j] = (unsigned char)(hs[i] >> (8*j));
    return digest_hex(digest, 16);
}
#undef ROL

/* ---- env / path / file ---- */
static char *cstr_copy(gc_str s) {
    char *out = scratch_alloc((size_t)s.len + 1);
    memcpy(out, s.data, (size_t)s.len);
    out[s.len] = 0;
    return out;
}
gc_str gc_env_get(gc_str name, gc_str fallback) {
    gc_sandbox_require_env();
    char *key = cstr_copy(name);
    const char *value = getenv(key);
    free(key);
    if (!value) return fallback;
    gc_sb sb; gc_sb_init(&sb); gc_sb_append(&sb, value, (gc_int)strlen(value));
    return gc_sb_finish(&sb);
}
gc_bool gc_env_has(gc_str name) {
    gc_sandbox_require_env();
    char *key = cstr_copy(name);
    gc_bool ok = getenv(key) != NULL;
    free(key);
    return ok;
}
gc_bool gc_env_set(gc_str name, gc_str value) {
    gc_sandbox_require_env();
    if (memchr(name.data, 0, (size_t)name.len) || memchr(name.data, '=', (size_t)name.len)) return 0;
    char *key = cstr_copy(name);
    if (!gc_sandbox_env_set_allowed(key)) {
        free(key);
        return 0;
    }
    char *val = cstr_copy(value);
    gc_bool ok = gw_plat_env_set(key, val) == 0;
    free(key); free(val);
    return ok;
}
gc_str gc_cwd(void) {
    gc_sandbox_require_env();
    char buf[4096];
    if (gw_plat_cwd(buf, sizeof buf) != 0) return gc_string("", 0);
    gc_sb sb; gc_sb_init(&sb); gc_sb_append(&sb, buf, (gc_int)strlen(buf));
    return gc_sb_finish(&sb);
}
gc_str gc_home_dir(void) {
    gc_sandbox_require_env();
    gc_str home = gc_env_get(gc_string("HOME", 4), gc_string("", 0));
#if defined(_WIN32)
    if (!home.len)
        home = gc_env_get(gc_string("USERPROFILE", 11),
                          gc_string("", 0));
#endif
    return home;
}
gc_str gc_temp_dir(void) {
    gc_sandbox_require_env();
    gc_str tmp = gc_env_get(gc_string("TMPDIR", 6), gc_string("", 0));
    if (tmp.len) return tmp;
#if defined(_WIN32)
    tmp = gc_env_get(gc_string("TEMP", 4), gc_string("", 0));
    if (tmp.len) return tmp;
    return gc_string("C:\\Windows\\Temp", 15);
#else
    return gc_string("/tmp", 4);
#endif
}
typedef struct {
    gc_arr out;
    int stop;
} GcListDirCtx;
static int gc_list_dir_cb(const char *name, void *ctx_) {
    GcListDirCtx *ctx = ctx_;
    gc_sb sb; gc_sb_init(&sb);
    gc_sb_append(&sb, name, (gc_int)strlen(name));
    gc_str item = gc_sb_finish(&sb);
    ctx->out = gc_append(ctx->out, &item, GC_STR);
    return ctx->out.len > 100000;
}
static gc_arr gc_list_dir_impl(gc_str);
struct GcListDirJob { gc_str path; gc_arr result; };
static void gc_list_dir_job(void *p) {
    struct GcListDirJob *job = p;
    job->result = gc_list_dir_impl(job->path);
}
gc_arr gc_list_dir(gc_str path) {
    struct GcListDirJob job = {path, {0}};
    if (gc_blocking_run(gc_list_dir_job, &job))
        return job.result;
    return gc_list_dir_impl(path);
}
static gc_arr gc_list_dir_impl(gc_str path) {
    char *dir_path = cstr_copy(path);
    gc_sandbox_require_fs_path(dir_path);
    GcListDirCtx ctx;
    ctx.out = gc_array(0, GC_STR);
    ctx.stop = 0;
    if (gw_plat_list_dir(dir_path, gc_list_dir_cb, &ctx) < 0)
        ctx.out = gc_array(0, GC_STR);
    free(dir_path);
    return ctx.out;
}
gc_bool gc_is_dir(gc_str path) {
    char *p = cstr_copy(path);
    gc_sandbox_require_fs_path(p);
    gw_plat_file_info info;
    gc_bool ok = gw_plat_file_stat(p, &info) == 0 && info.is_dir;
    free(p); return ok;
}
gc_bool gc_is_file(gc_str path) {
    char *p = cstr_copy(path);
    gc_sandbox_require_fs_path(p);
    gw_plat_file_info info;
    gc_bool ok = gw_plat_file_stat(p, &info) == 0 && info.is_file;
    free(p); return ok;
}
gc_arr gc_file_size(gc_str path) {
    char *p = cstr_copy(path);
    gc_sandbox_require_fs_path(p);
    gw_plat_file_info info;
    if (gw_plat_file_stat(p, &info) != 0) {
        free(p);
        return gc_opt_none(GC_INT, 0);
    }
    free(p);
    gc_int size = (gc_int)info.size;
    return gc_opt_some(&size, GC_INT, 0);
}
static gc_bool gc_copy_file_impl(gc_str, gc_str);
struct GcCopyFileJob { gc_str from, to; gc_bool result; };
static void gc_copy_file_job(void *p) {
    struct GcCopyFileJob *job = p;
    job->result = gc_copy_file_impl(job->from, job->to);
}
gc_bool gc_copy_file(gc_str from, gc_str to) {
    struct GcCopyFileJob job = {from, to, 0};
    if (gc_blocking_run(gc_copy_file_job, &job))
        return job.result;
    return gc_copy_file_impl(from, to);
}
static gc_bool gc_copy_file_impl(gc_str from, gc_str to) {
    gc_sandbox_require_fs();
    char *src = cstr_copy(from);
    char *dst = cstr_copy(to);
    gc_sandbox_require_fs_path(src);
    gc_sandbox_require_fs_path(dst);
    FILE *in = fopen(src, "rb");
    free(src);
    if (!in) { free(dst); return 0; }
    FILE *out = fopen(dst, "wb");
    free(dst);
    if (!out) { fclose(in); return 0; }
    char buf[65536]; size_t n; gc_bool ok = 1;
    gc_int total = 0;
    while ((n = fread(buf, 1, sizeof buf, in)) > 0) {
        total += (gc_int)n;
        if (total > 1073741824LL || fwrite(buf, 1, n, out) != n) { ok = 0; break; }
    }
    if (ferror(in)) ok = 0;
    fclose(in);
    if (fclose(out) != 0) ok = 0;
    return ok;
}

/* ---- subprocess: argv only, never a shell ---- */
/* Feed stdin while draining stdout and stderr under a single
 * deadline, so a child that echoes more than a pipe buffer, or
 * exits before reading its input, cannot deadlock the parent or
 * kill it with SIGPIPE. Output past max_output is drained and
 * discarded so the child never blocks on a full pipe. The
 * result is (exit code, stdout, stderr): -1 on timeout (the
 * process group / job object is killed), 127 when exec fails,
 * and 128 + signal when the child dies by a signal.
 *
 * POSIX drains with one poll loop over the pipe fds. Windows
 * pipe ends are HANDLEs and cannot be polled, so there two
 * reader threads drain stdout/stderr and one writer thread
 * feeds stdin, while the main thread owns the deadline and
 * the kill; a grandchild holding a pipe open past the child's
 * exit is ended by the job-object kill at the deadline, and
 * CancelIoEx unblocks any reader still stuck after that. */
#if defined(_WIN32)
typedef struct {
    gw_plat_socket fd;
    gc_sb sb;
    gc_int max_output;
    volatile int done;
    volatile int stop;
} GcDrain;
static void *gc_drain_main(void *arg) {
    GcDrain *drain = arg;
    char buf[16384];
    for (;;) {
        if (drain->stop) break;
        gw_plat_ssize n =
            gw_plat_pipe_read(drain->fd, buf, sizeof buf);
        if (n > 0) {
            if (drain->sb.len < drain->max_output) {
                gc_int take = drain->max_output - drain->sb.len;
                if (take > n) take = n;
                gc_sb_append(&drain->sb, buf, take);
            }
            continue;
        }
        break; /* EOF (0) or error: the stream is done */
    }
    drain->done = 1;
    return NULL;
}
typedef struct {
    gw_plat_socket fd;
    const char *data;
    gc_int len;
    volatile int done;
    volatile int stop;
} GcFeed;
static void *gc_feed_main(void *arg) {
    GcFeed *feed = arg;
    gc_int sent = 0;
    while (sent < feed->len && !feed->stop) {
        gc_int chunk = feed->len - sent;
        gw_plat_ssize n;
        if (chunk > 16384) chunk = 16384;
        n = gw_plat_pipe_write(feed->fd, feed->data + sent,
                               (size_t)chunk);
        if (n <= 0) break; /* broken pipe: child stopped reading */
        sent += n;
    }
    gw_plat_pipe_close(feed->fd);
    feed->done = 1;
    return NULL;
}
#endif
static gc_rec gc_run_cmd_impl(gc_arr, gc_str, gc_int, gc_int);
struct GcRunCmdJob { gc_arr argv; gc_str stdin_data;
                     gc_int timeout_ms, max_output;
                     gc_rec result; };
static void gc_run_cmd_job(void *p) {
    struct GcRunCmdJob *job = p;
    job->result = gc_run_cmd_impl(job->argv, job->stdin_data,
                                  job->timeout_ms,
                                  job->max_output);
}
gc_rec gc_run_cmd(gc_arr argv, gc_str stdin_data,
                  gc_int timeout_ms, gc_int max_output) {
    struct GcRunCmdJob job = {argv, stdin_data, timeout_ms,
                              max_output, NULL};
    if (gc_blocking_run(gc_run_cmd_job, &job))
        return job.result;
    return gc_run_cmd_impl(argv, stdin_data, timeout_ms,
                           max_output);
}
static gc_rec gc_run_cmd_impl(gc_arr argv, gc_str stdin_data, gc_int timeout_ms, gc_int max_output) {
    gc_sandbox_require_process();
    gc_rec result = gc_record(3);
    result[0].i = -2;
    result[1].s = gc_string("", 0);
    result[2].s = gc_string("", 0);
    if (argv.len == 0 || argv.len > 256) { result[2].s = gc_string("argv must have 1..256 items", 27); return result; }
    if (timeout_ms < 1) timeout_ms = 1;
    if (timeout_ms > 600000) timeout_ms = 600000;
    if (max_output < 0) max_output = 0;
    if (max_output > 16777216) max_output = 16777216;
    char **cargv = scratch_alloc_array(argv.len + 1, sizeof(char *));
    for (gc_int i = 0; i < argv.len; i++) {
        gc_str item = ((gc_str *)argv.data)[i];
        if (memchr(item.data, 0, (size_t)item.len)) {
            result[2].s = gc_string("argv item contains NUL", 22);
            for (gc_int j = 0; j < i; j++) free(cargv[j]);
            free(cargv);
            return result;
        }
        cargv[i] = cstr_copy(item);
    }
    cargv[argv.len] = NULL;
    /* Ignore SIGPIPE while feeding the child, and restore the
     * caller's disposition when done: a child that stops
     * reading must surface as EPIPE here, not kill the whole
     * program. The platform spawn resets the disposition to
     * SIG_DFL in the child before exec, so the executed
     * program keeps its usual SIGPIPE behaviour. */
    gw_plat_sigpipe_guard pipe_guard;
    gw_plat_sigpipe_ignore(&pipe_guard);
    gw_plat_process proc;
    gw_plat_pipes pipes;
    {
        int spawn_rc = gw_plat_spawn(cargv, 1, &proc, &pipes);
        if (spawn_rc != 0) {
            gw_plat_sigpipe_restore(&pipe_guard);
            if (spawn_rc == 1) {
                /* Cannot execute (Windows CreateProcess
                 * reports what the POSIX child _exit(127)
                 * reports): 127 with empty output. */
                result[0].i = 127;
            } else {
                result[2].s = gc_string("fork failed", 11);
            }
            goto cleanup_argv;
        }
    }
    gc_sb out_sb, err_sb;
    gc_sb_init(&out_sb); gc_sb_init(&err_sb);
    gc_int deadline = gc_now_ms() + timeout_ms;
    int timed_out = 0;
#if defined(_WIN32)
    {
        GcDrain out_drain, err_drain;
        GcFeed feed;
        gw_plat_thread out_thread, err_thread, feed_thread;
        int have_out, have_err, have_feed = 0;
        memset(&out_drain, 0, sizeof out_drain);
        memset(&err_drain, 0, sizeof err_drain);
        out_drain.fd = pipes.out_fd;
        out_drain.max_output = max_output;
        gc_sb_init(&out_drain.sb);
        err_drain.fd = pipes.err_fd;
        err_drain.max_output = max_output;
        gc_sb_init(&err_drain.sb);
        have_out = gw_plat_thread_create(&out_thread,
                                         gc_drain_main,
                                         &out_drain) == 0;
        have_err = gw_plat_thread_create(&err_thread,
                                         gc_drain_main,
                                         &err_drain) == 0;
        if (stdin_data.len > 0) {
            feed.fd = pipes.in_fd;
            feed.data = stdin_data.data;
            feed.len = stdin_data.len;
            feed.done = 0;
            feed.stop = 0;
            have_feed = gw_plat_thread_create(&feed_thread,
                                              gc_feed_main,
                                              &feed) == 0;
            if (!have_feed) { gw_plat_pipe_close(pipes.in_fd); feed.done = 1; }
        } else {
            gw_plat_pipe_close(pipes.in_fd);
            feed.done = 1;
        }
        if (!have_out) out_drain.done = 1;
        if (!have_err) err_drain.done = 1;
        for (;;) {
            int waited = gw_plat_process_wait(&proc, 5);
            if (waited == 1 && out_drain.done && err_drain.done &&
                feed.done)
                break;
            if (gc_now_ms() >= deadline) {
                /* Deadline bounds feeding, draining, and
                 * reaping alike: a child (or grandchild)
                 * holding a pipe open past it is killed as
                 * a tree, like the POSIX poll loop. */
                if (!(proc.exited && out_drain.done &&
                      err_drain.done && feed.done))
                    timed_out = 1;
                break;
            }
            if (waited == 1) gw_plat_sleep_ms(5);
        }
        if (timed_out) {
            out_drain.stop = 1;
            err_drain.stop = 1;
            feed.stop = 1;
            gw_plat_process_kill(&proc);
            gw_plat_process_wait(&proc, -1);
            /* Unblock readers/writer if the kill could not
             * close their pipes (no job object): CancelIoEx
             * cancels the pending I/O, the stop flag ends
             * the loop after any read that still returns
             * data, and repeating the cancel covers a
             * thread that re-entered its I/O call. Without
             * the feed in the completion condition above,
             * joining a writer blocked on a grandchild's
             * stdin pipe would hang past the deadline. */
            while (have_out && !out_drain.done) {
                gw_plat_pipe_cancel(pipes.out_fd);
                gw_plat_sleep_ms(5);
            }
            while (have_err && !err_drain.done) {
                gw_plat_pipe_cancel(pipes.err_fd);
                gw_plat_sleep_ms(5);
            }
            while (have_feed && !feed.done) {
                gw_plat_pipe_cancel(pipes.in_fd);
                gw_plat_sleep_ms(5);
            }
        }
        if (have_out) gw_plat_thread_join(&out_thread);
        if (have_err) gw_plat_thread_join(&err_thread);
        if (have_feed) gw_plat_thread_join(&feed_thread);
        gw_plat_pipe_close(pipes.out_fd);
        gw_plat_pipe_close(pipes.err_fd);
        out_sb = out_drain.sb;
        err_sb = err_drain.sb;
    }
#else
    {
        gw_plat_socket in_fd = pipes.in_fd, out_fd = pipes.out_fd,
                       err_fd = pipes.err_fd;
        gw_plat_socket all_fds[3] = {in_fd, out_fd, err_fd};
        for (int i = 0; i < 3; i++)
            gw_plat_socket_set_nonblock(all_fds[i], 1);
        gc_int sent = 0;
        if (stdin_data.len <= 0) {
            gw_plat_pipe_close(in_fd);
            in_fd = GW_PLAT_INVALID_SOCKET;
        }
        while (in_fd != GW_PLAT_INVALID_SOCKET ||
               out_fd != GW_PLAT_INVALID_SOCKET ||
               err_fd != GW_PLAT_INVALID_SOCKET) {
            gc_int remain = deadline - gc_now_ms();
            if (remain <= 0) { timed_out = 1; break; }
            gw_plat_pollfd pfds[3] = {
                {in_fd, GW_PLAT_POLLOUT, 0},
                {out_fd, GW_PLAT_POLLIN, 0},
                {err_fd, GW_PLAT_POLLIN, 0},
            };
            int ready = gw_plat_socket_poll(pfds, 3, (int)remain);
            if (ready < 0) {
                if (gw_plat_socket_error_interrupt(
                        gw_plat_socket_error()))
                    continue;
                break;
            }
            if (ready == 0) continue;
            if (in_fd != GW_PLAT_INVALID_SOCKET &&
                (pfds[0].revents & (GW_PLAT_POLLOUT | GW_PLAT_POLLERR |
                                    GW_PLAT_POLLHUP | GW_PLAT_POLLNVAL))) {
                if (!(pfds[0].revents & GW_PLAT_POLLOUT)) {
                    gw_plat_pipe_close(in_fd);
                    in_fd = GW_PLAT_INVALID_SOCKET;
                } else {
                    gc_int chunk = stdin_data.len - sent;
                    if (chunk > 16384) chunk = 16384;
                    gw_plat_ssize n = gw_plat_pipe_write(
                        in_fd, stdin_data.data + sent,
                        (size_t)chunk);
                    if (n > 0) {
                        sent += n;
                        if (sent >= stdin_data.len) {
                            gw_plat_pipe_close(in_fd);
                            in_fd = GW_PLAT_INVALID_SOCKET;
                        }
                    } else if (n < 0 &&
                               !gw_plat_socket_would_block(
                                   gw_plat_socket_error()) &&
                               !gw_plat_socket_error_interrupt(
                                   gw_plat_socket_error())) {
                        /* EPIPE: child stopped reading. */
                        gw_plat_pipe_close(in_fd);
                        in_fd = GW_PLAT_INVALID_SOCKET;
                    }
                }
            }
            gw_plat_socket *out_fds[2] = {&out_fd, &err_fd};
            gc_sb *sbs[2] = {&out_sb, &err_sb};
            for (int i = 0; i < 2; i++) {
                if (*out_fds[i] == GW_PLAT_INVALID_SOCKET) continue;
                short rev = pfds[i + 1].revents;
                if (!(rev & (GW_PLAT_POLLIN | GW_PLAT_POLLHUP |
                             GW_PLAT_POLLERR | GW_PLAT_POLLNVAL)))
                    continue;
                char buf[16384];
                gw_plat_ssize n =
                    (rev & GW_PLAT_POLLNVAL)
                        ? -1
                        : gw_plat_pipe_read(*out_fds[i], buf,
                                            sizeof buf);
                if (n > 0) {
                    if (sbs[i]->len < max_output) {
                        gc_int take = max_output - sbs[i]->len;
                        if (take > n) take = n;
                        gc_sb_append(sbs[i], buf, take);
                    }
                } else if (n < 0 &&
                           (gw_plat_socket_would_block(
                                gw_plat_socket_error()) ||
                            gw_plat_socket_error_interrupt(
                                gw_plat_socket_error())) &&
                           !(rev & (GW_PLAT_POLLHUP |
                                    GW_PLAT_POLLERR |
                                    GW_PLAT_POLLNVAL))) {
                    /* Spurious readiness; keep the fd open. */
                } else {
                    gw_plat_pipe_close(*out_fds[i]);
                    *out_fds[i] = GW_PLAT_INVALID_SOCKET;
                }
            }
        }
        if (in_fd != GW_PLAT_INVALID_SOCKET) gw_plat_pipe_close(in_fd);
        if (out_fd != GW_PLAT_INVALID_SOCKET) gw_plat_pipe_close(out_fd);
        if (err_fd != GW_PLAT_INVALID_SOCKET) gw_plat_pipe_close(err_fd);
        /* The deadline also bounds reaping: a child that closed
         * its pipes but keeps running is killed at the
         * deadline, not waited on. */
        if (!timed_out) {
            for (;;) {
                gc_int remain = deadline - gc_now_ms();
                int waited;
                if (remain <= 0) { timed_out = 1; break; }
                waited = gw_plat_process_wait(
                    &proc, remain > 10 ? 10 : (int)remain);
                if (waited != 0) break;
            }
        }
        if (timed_out) {
            gw_plat_process_kill(&proc);
            gw_plat_process_wait(&proc, -1);
        }
    }
#endif
    if (timed_out) {
        result[0].i = -1;
    } else if (proc.exited && proc.exit_code >= 0) {
        result[0].i = proc.exit_code;
    }
    gw_plat_process_close(&proc);
    gw_plat_sigpipe_restore(&pipe_guard);
    result[1].s = gc_sb_finish(&out_sb);
    result[2].s = gc_sb_finish(&err_sb);
    if (timed_out && result[2].s.len == 0) result[2].s = gc_string("timeout", 7);
cleanup_argv:
    for (gc_int i = 0; i < argv.len; i++) free(cargv[i]);
    free(cargv);
    return result;
}


#if defined(__linux__) && defined(__ELF__)
__asm__(".section .note.GNU-stack,\"\",@progbits");
#endif
