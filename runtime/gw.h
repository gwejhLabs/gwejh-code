/* ABI shared by the prelinked runtime and generated, header-free C. */
typedef long long gc_int;
typedef int gc_bool;
/* Runtime traps (overflow, depth, index, div-zero) never return:
 * they print the R-code and exit. Saying so lets the release
 * compiler keep trap branches cold and prove checked arithmetic
 * that survives did not overflow, instead of merging a phantom
 * return path after every operator. TinyCC takes the plain
 * declaration. */
#if defined(__GNUC__) && !defined(__TINYC__)
#define GW_NORETURN __attribute__((noreturn, cold))
#else
#define GW_NORETURN
#endif
/* cap > len only for growable buffers made by concat/append: spare
 * capacity past len, with a tip header before data (see gw.c). Other
 * strings have cap 0. Copies share the buffer; the tip check makes
 * in-place growth safe under aliasing. cp caches the codepoint count
 * (bytes that are not UTF-8 continuation bytes, the len(str) value)
 * so len(str) is O(1); every constructor fills it, paying one scan
 * at creation instead of one per len() call. For bytes, len is the
 * byte count and cp is maintained anyway so bytes<->str views of
 * the same value stay correct. */
typedef struct { const char *data; gc_int len; gc_int cap; gc_int cp; } gc_str;
enum { GC_INT, GC_BOOL, GC_STR, GC_RANGE };
/* aux describes record elements/values (a gc_rec_desc *), else NULL. */
/* len/cap stay adjacent: append loops keep both in registers
 * instead of shuffling len through an xmm pair with first. */
typedef struct { void *data; gc_int len; gc_int cap; gc_int first; int tag; void *aux; } gc_arr;
/* A record is an arena array of field slots; a map is a shared,
 * insertion-ordered string-keyed table. Both are reference values:
 * assignment and argument passing share them, mutation is visible
 * through every alias. */
typedef union gc_slot {
    gc_int i;
    double f;
    gc_bool b;
    gc_str s;
    gc_arr a;
    union gc_slot *r;
    struct gc_map *m;
    void *p;
} gc_slot;
typedef gc_slot *gc_rec;
/* Map layout is shared so generated code can inline hash/probe for
 * set/get; growth, delete, and iteration stay in the runtime.
 * keys/vals keep insertion order; table is an open-addressing
 * index of 32-bit packed entries (hash tag in the high bits,
 * entry position +1 in the low tbits bits, tcap = 2^tbits;
 * 0 = empty), grown at 7/8 load instead of 3/4 so 100k entries
 * index through a 512 KiB table instead of 2 MiB. No stored hash
 * array: reindex recomputes hashes from the keys (growth is
 * rare, the array cost 8 bytes per entry forever). Keys are
 * packed to data+len (16 bytes, not a 32-byte gc_str): the sign
 * bit of len records cap >= 8 (a growable buffer safe for the
 * masked-word hash/eq loads), and cp is recomputed when keys
 * are materialized by gc_map_keys. vals is packed at the value
 * tag width (8 bytes for int/float/rec/map, 4 for bool, 32
 * for str, 48 for arr) instead of a full 48-byte gc_slot per
 * entry; the key/val helpers below are the
 * only accessors. */
typedef struct { const char *data; gc_int len; } gc_map_key;
struct gc_map {
    gc_map_key *keys;
    void *vals;
    gc_int len;
    gc_int cap;
    int tag;
    int tbits;
    void *aux;
    unsigned int *table;
    gc_int tcap;
    /* Owned copies of keys inserted through the fused
     * concat-int path (gc_map_set_concat_int): the caller built
     * that key in a stack buffer, so the map copies it here,
     * 8-byte aligned and padded so the cap>=8 masked-word
     * hash/eq loads stay inside the blob. Keys inserted the
     * general way keep pointing at the caller's arena buffer;
     * both kinds coexist, and gc_map_keys copies blob keys back
     * to the arena so a materialized key outlives the map. */
    char *key_blob;
    gc_int blob_len;
    gc_int blob_cap;
};
typedef struct gc_map gc_map;
/* Growable scratch buffer (malloc, freed by gc_sb_finish) used to build
 * str/print output in one pass instead of quadratic arena concats. */
typedef struct { char *buf; gc_int len; gc_int cap; } gc_sb;
void gc_sb_init(gc_sb *);
void gc_sb_append(gc_sb *, const char *, gc_int);
void gc_sb_append_str(gc_sb *, gc_str);
gc_str gc_sb_finish(gc_sb *);
typedef struct {
    gc_str (*str_fn)(gc_rec);
    gc_bool (*eq_fn)(gc_rec, gc_rec);
    void (*str_append_fn)(gc_rec, gc_sb *);
} gc_rec_desc;
extern const char gc_file[];

void gc_cleanup(void);
void gc_init(int, char **);
/* Capability sandbox (gw run --allow=fs,net,env,process,
 * --allow-fs=DIR, --allow-net=HOST:PORT, --sandbox-os),
 * mirroring gwc: the driver hands the granted set to the
 * program it runs in GW_SANDBOX_ALLOW, the optional fs
 * path allowlist in GW_SANDBOX_FS and the net host/port
 * allowlist in GW_SANDBOX_NET (unit-separator joined),
 * and GW_SANDBOX_OS=1 for the Landlock layer; unset
 * GW_SANDBOX_ALLOW means unrestricted (a plain
 * build/run), set -- even empty -- means only the listed
 * capabilities may be used, everything else is refused
 * fail-closed with R012 before the operation starts. The
 * grant is parsed once, in gc_init before user code (and
 * lazily on first use), so env_set or a later environment
 * change cannot widen it; env_set of the marker and
 * loader variables is refused while sandboxed without
 * process. fs covers the file builtins (with an
 * allowlist, the canonical path -- symlinks resolved,
 * including a dangling final symlink -- must lie under a
 * granted root), net the tcp and https_request builtins
 * (with an allowlist, the endpoint host/port must match
 * before DNS, listening needs a local/wildcard entry,
 * and socket operations need an fd this program created
 * through an allowed tcp operation, never a guessed
 * inherited fd), env the environment builtins
 * (env/env_get/env_has/env_set/cwd/home_dir/temp_dir;
 * args and exit stay available), and process
 * run_cmd/run_cmd_input, extern (FFI) calls, and the
 * raw ptr_* memory builtins, because native code can do
 * anything. The https loader ignores GW_LIBSSL and
 * scrubs OPENSSL and SSL_CERT variables while sandboxed without
 * process, so a net grant cannot dlopen native code.
 * This is a runtime capability gate on the language
 * builtins, not OS isolation: a granted process
 * capability is full trust, io/clock/random are not
 * governed by these four names, the path check and the
 * open are not atomic against a symlink swap by another
 * process, a hardlink inside a root reaches its inode,
 * and a granted hostname that resolves to an internal
 * address is not rechecked after DNS. --sandbox-os adds
 * the one OS layer: Linux Landlock confines file access
 * to the granted roots (plus read-only runtime system
 * exceptions) and TCP bind/connect to the granted ports
 * at kernel level, inherited by threads/subprocesses,
 * and refuses to run where Landlock cannot enforce it;
 * UDP/DNS itself and resource use stay ungoverned.
 * A compiler-entry binary (gwc itself, built with
 * GW_COMPILER_ENTRY) scrubs an inherited marker in
 * gc_sandbox_init before user code, so the compiler
 * is never sandboxed by its parent program's grant;
 * plain builds never define it. */
void gc_sandbox_init(void);
void gc_sandbox_require_fs(void);
void gc_sandbox_require_net(void);
void gc_sandbox_require_env(void);
void gc_sandbox_require_process(void);
void gc_sandbox_require_fs_path(const char *path);
void gc_sandbox_require_fs_mkdir(const char *path);
void gc_sandbox_require_net_endpoint(const char *host, gc_int port);
void gc_sandbox_require_net_listen(gc_int port);
void gc_sandbox_require_net_fd(gc_int fd);
gc_int gc_sandbox_register_fd(gc_int fd);
int gc_sandbox_close_fd(gc_int fd);
int gc_sandbox_fd_is_registered(gc_int fd);
int gc_sandbox_env_set_allowed(const char *name);
const char *gc_sandbox_lib_env(const char *name);
void gc_sandbox_https_env_scrub(void);
/* FFI thread guard: callback trampolines call
 * gc_note_foreign_thread first, so a foreign thread disables
 * collection (its stack is never scanned) before it allocates.
 * Allocation stays on the lock-free path until the first extern
 * call (gc_note_extern_call, emitted in every extern wrapper and
 * at variadic call sites): before that call no foreign thread
 * can exist, because only an extern can create one, and the
 * transition happens while no worker or foreign thread runs.
 * From the first extern call on, allocation is locked, so a
 * foreign thread spawned by that call cannot race the inline
 * bump allocator before its first callback. */
void gc_note_foreign_thread(void);
void gc_note_extern_call(void);
/* Callback closure pools: one pool per extern callback
 * parameter, with GW_CB_SLOTS distinct trampolines, so nested
 * or concurrent calls to the same extern each claim their own
 * slot instead of overwriting one shared closure. The wrapper
 * claims a slot before the extern call and releases it after:
 * a callback that entered and finished during the call is
 * treated as synchronous and its slot is freed; a callback
 * that never entered (atexit, a thread start routine that has
 * not run yet) or is still in flight when the call returns is
 * pinned, so a later foreign-thread entry still finds its
 * closure. Pinned slots are reused round-robin only when no
 * free slot remains, so at most GW_CB_SLOTS retained callbacks
 * per parameter stay distinct. Claimed and pinned closures are
 * GC roots (the pool registers itself on first claim), so
 * collection before the first callback cannot free a closure
 * that has escaped to foreign code; arena_reset refuses while
 * any slot is claimed or pinned. A callback that entered and
 * finished during the registering call and is also retained
 * for later calls is the residual case: it looks synchronous,
 * so its slot may be reused. */
#define GW_CB_SLOTS 32
typedef struct {
    gc_rec closures[GW_CB_SLOTS];
    int state[GW_CB_SLOTS]; /* 0 free, 1 in call, 2 pinned */
    int entered[GW_CB_SLOTS];
    int in_flight[GW_CB_SLOTS];
    int next;
    int registered;
} gc_cb_pool;
int gc_cb_claim(gc_cb_pool *, gc_rec);
void gc_cb_release(gc_cb_pool *, int);
gc_rec gc_cb_enter(gc_cb_pool *, int);
void gc_cb_leave(gc_cb_pool *, int);
/* Pin a str copy handed to an extern that also takes a
 * callback: the foreign side may retain the pointer and read
 * it on another thread after the wrapper returns, so freeing
 * it at return is a use-after-free. Pinned copies live in a
 * bounded ring; the oldest is freed when the ring wraps. */
void gc_cstr_pin(char *);
void gc_enter(gc_int);
GW_NORETURN void gc_too_deep(gc_int);
void gc_leave(void);
/* Safe-point preemption (M:N stage 2): set while a task is
 * queued runnable; generated loop back-edges and gc_enter
 * test it and call gc_safepoint, which yields the current
 * task once its time slice (GW_TASK_SLICE_MS, default 5,
 * 0 disables) expires. Cooperative only: a task in a long
 * native/extern call or a blocking syscall that is not
 * offloaded still holds its worker until it returns. */
extern volatile int gc_preempt_pending;
void gc_safepoint(void);
/* Programs the compiler proved single-threaded (no async/spawn/
 * extern) carry the remaining call-depth budget in a hidden
 * register argument instead of a global counter: a call checks
 * budget > 0 and passes budget - 1, so recursion pays a test
 * instead of two read-modify-writes of one cache line (the old
 * counter cost ~40% of recursive fib). The R006 threshold is
 * unchanged: main starts at gc_depth_limit and a call made with
 * an empty budget fails at its call site. Threaded programs keep
 * the gc_enter/gc_leave counter in the runtime. */
extern gc_int gc_main_depth;
extern gc_int gc_depth_limit;
GW_NORETURN void gc_overflow(gc_int);
/* Exceptions: throw/catch over setjmp. A frame lives on the C stack
 * of the try block; throw stores the value and longjmps to the
 * innermost frame, restoring the call depth recorded at push. */
/* Sized for the widest callee-saved set: Windows x64 needs
 * rbx/rbp/rdi/rsi/r12-r15, rsp, rip and xmm6-xmm15 (240
 * bytes, and long is 32-bit there); aarch64 needs x19-x30,
 * sp and d8-d15 (168 bytes). */
#if defined(_WIN32)
typedef struct { long long regs[32]; } gc_jmp_buf;
#else
typedef struct { long regs[24]; } gc_jmp_buf;
#endif
int gc_setjmp(gc_jmp_buf *);
void gc_longjmp(gc_jmp_buf *, int);
typedef struct gc_exc_frame {
    gc_jmp_buf buf;
    struct gc_exc_frame *prev;
    gc_slot value;
    int tag;
    void *aux;
    gc_int depth;
} gc_exc_frame;
void gc_exc_push(gc_exc_frame *);
void gc_exc_pop(void);
void gc_throw(gc_slot, int, void *, gc_int);
/* M:N scheduler: spawn/async queue a coroutine task on a pool
 * of N worker threads (online CPUs clamped to 2..8, or
 * GW_WORKERS=1..64); there is no thread per future. Inside a
 * task, await, channel recv/recv_timeout/select_recv, future
 * wait, sleep_ms, and yield_now suspend the task and free its
 * worker, so waiting on many futures/channels needs no manual
 * select_recv polling. The main thread and foreign FFI threads
 * are not tasks: their await/recv block on the condvar while
 * the pool runs producers. Channels pass values with a
 * mutex/cond queue plus a coroutine waiter list. Call depth
 * and the exception stack are per task; the arena is shared
 * and mutex-guarded while tasks run. Awaiting a future is
 * idempotent and safe from several tasks/threads at once: the
 * cached result is read by every awaiter, and a failed future
 * rethrows on every await. Values crossing a channel/future
 * are shared by reference, so mutating a shared record from
 * two tasks needs a channel or other synchronization by the
 * program. Stage 2 adds safe-point preemption (loop
 * back-edges and function entry yield a task whose slice
 * expired while another task is queued; not async-signal
 * preemption, so a long native/extern call still holds its
 * worker), blocking-call offload (tcp accept/recv/send/
 * connect/poll/recv_timeout/connect_timeout/reactor_wait,
 * fd_poll, read/write/copy/list file, input, read_key,
 * run_cmd, and https_request run on a helper thread while
 * the task suspends), and deadlock detection (R013 when
 * the main thread is blocked in an indefinite await/recv/
 * select and no runnable/running task, timer, or blocking
 * call can wake anything; disabled once an extern/foreign
 * thread exists, since C code could still send). Sleep
 * already suspended in stage 1. Platforms without a
 * context switch (Windows, other arches) keep
 * thread-per-future with blocking await/recv and none of
 * the stage-2 scheduler behavior. */
gc_rec gc_spawn(gc_rec closure, gc_slot (*thunk)(gc_rec), int tag, void *aux);
gc_slot gc_await(gc_rec future, gc_int loc);
/* 1 once the future finished (result or failure cached), else 0. */
gc_bool gc_future_ready(gc_rec future);
/* Block until ready or timeout_ms passes (0 = poll, <0 = forever);
 * returns ready. Never throws the future failure; await does. */
gc_bool gc_future_wait(gc_rec future, gc_int timeout_ms);
gc_rec gc_channel_new(void);
void gc_channel_send(gc_rec channel, gc_slot value);
gc_slot gc_channel_recv(gc_rec channel, gc_int loc);
void gc_channel_close(gc_rec channel);
/* Queued value count right now. */
gc_int gc_channel_len(gc_rec channel);
/* 1 + *out when a value was queued, else 0 (empty or closed). */
gc_bool gc_channel_try_recv(gc_rec channel, gc_slot *out);
/* 1 + *out, 0 on timeout (0 = poll, <0 = forever), -1 when the
 * channel is closed and drained. */
gc_int gc_channel_recv_timeout(gc_rec channel, gc_int timeout_ms, gc_slot *out);
/* Yield: a task requeues behind other runnable tasks; the
 * main/foreign thread sched_yields. */
void gc_yield_now(void);
/* Wait on several channels at once: index of the channel a
 * value came from (+ *out), -1 on timeout (0 = poll, <0 =
 * forever), -2 when every channel is closed and drained.
 * Wakes on any send/close, never polls. */
gc_int gc_channel_select(gc_rec *channels, gc_int count,
                         gc_int timeout_ms, gc_slot *out);
gc_int gc_add(gc_int, gc_int, gc_int);
gc_int gc_sub(gc_int, gc_int, gc_int);
/* Checked add/sub/neg expanded inline: integer arithmetic is the
 * hottest path in small programs, a runtime call per operator costs
 * more than the check itself, and TinyCC does not inline functions.
 * Macros, so operands must be side-effect-free: generated code only
 * ever passes temporaries and literals. Overflow traps R001. */
#if defined(__GNUC__) && !defined(__TINYC__)
/* System cc/clang: one overflow-flag test per operator instead of
 * the portable range comparisons below. Statement expressions are
 * a GNU extension the release compiler accepts; TinyCC takes the
 * portable path. Operands are temporaries, evaluated once here. */
#define gc_add_fast(a, b, loc) \
    ({ gc_int _r; __builtin_add_overflow((a), (b), &_r) \
         ? (gc_overflow(loc), (gc_int)0) : _r; })
#define gc_sub_fast(a, b, loc) \
    ({ gc_int _r; __builtin_sub_overflow((a), (b), &_r) \
         ? (gc_overflow(loc), (gc_int)0) : _r; })
#else
#define gc_add_fast(a, b, loc) \
    (((b) > 0 && (a) > 9223372036854775807LL - (b)) || \
     ((b) < 0 && (a) < (-9223372036854775807LL - 1) - (b)) \
         ? (gc_overflow(loc), (gc_int)0) : (a) + (b))
#define gc_sub_fast(a, b, loc) \
    (((b) < 0 && (a) > 9223372036854775807LL + (b)) || \
     ((b) > 0 && (a) < (-9223372036854775807LL - 1) + (b)) \
         ? (gc_overflow(loc), (gc_int)0) : (a) - (b))
#endif
#define gc_neg_fast(a, loc) \
    ((a) == -9223372036854775807LL - 1 ? (gc_overflow(loc), (gc_int)0) : -(a))
/* Add/subtract a positive literal k (emit picks the form by sign):
 * one compare instead of the portable macro's two, which is what
 * TinyCC code pays per fib-style n - 1. Same R001 trap. Operands
 * are staged temporaries / a literal, evaluated more than once. */
#if defined(__GNUC__) && !defined(__TINYC__)
#define gc_add_lit_fast(a, k, loc) gc_add_fast(a, k, loc)
#define gc_sub_lit_fast(a, k, loc) gc_sub_fast(a, k, loc)
#else
#define gc_add_lit_fast(a, k, loc) \
    ((a) > 9223372036854775807LL - (k) \
         ? (gc_overflow(loc), (gc_int)0) : (a) + (k))
#define gc_sub_lit_fast(a, k, loc) \
    ((a) < (-9223372036854775807LL - 1) + (k) \
         ? (gc_overflow(loc), (gc_int)0) : (a) - (k))
#endif
gc_int gc_mul(gc_int, gc_int, gc_int);
gc_int gc_div(gc_int, gc_int, gc_int);
gc_int gc_mod(gc_int, gc_int, gc_int);
GW_NORETURN void gc_div_zero(gc_int);
/* Multiply/divide/modulo inline too: a runtime call per operator
 * dominated numeric loops. The checks are the same R001/R002
 * traps; only the call is gone. */
static inline gc_int gc_mul_fast(gc_int a, gc_int b, gc_int loc) {
#if defined(__GNUC__) && !defined(__TINYC__)
    gc_int r;
    if (__builtin_mul_overflow(a, b, &r)) gc_overflow(loc);
    return r;
#else
    return gc_mul(a, b, loc);
#endif
}
static inline gc_int gc_div_fast(gc_int a, gc_int b, gc_int loc) {
    if (!b) gc_div_zero(loc);
    if (a == -9223372036854775807LL - 1 && b == -1) gc_overflow(loc);
    return a / b;
}
static inline gc_int gc_mod_fast(gc_int a, gc_int b, gc_int loc) {
    if (!b) gc_div_zero(loc);
    if (a == -9223372036854775807LL - 1 && b == -1) gc_overflow(loc);
    return a % b;
}
gc_int gc_neg(gc_int, gc_int);
/* Arena fast path shared with generated code: bump allocation and
 * object registration inline, falling back to gc_alloc_slow for
 * large allocations, a full block/registry, the collect threshold,
 * while worker threads are active, after a foreign FFI thread has
 * entered, or in a program with externs (locked allocation only).
 * The globals are maintained by the runtime (gw.c); generated
 * code only decrements gc_arena_top
 * and appends registry entries on the fast path. */
/* One registry entry per arena object, packed to 16 bytes: the
 * object pointer plus meta = size (24 bits, larger objects are
 * registered in chunks) | marked (1 bit) | offset of the object
 * inside its arena block (39 bits), from which the collector
 * recovers the block header. Halving the entry halves the
 * registry traffic and page faults of allocation-heavy loops. */
typedef struct { void *ptr; unsigned long long meta; } gc_arena_obj;
extern char *gc_arena_top;
extern char *gc_arena_limit;
extern gc_arena_obj *gc_objects;
extern unsigned long gc_objects_len;
extern unsigned long gc_objects_cap;
extern gc_int gc_bytes_since_collect;
extern gc_int gc_threshold;
extern int gc_workers_active_flag;
void *gc_alloc_slow(unsigned long);
static inline void *gc_arena_alloc_fast(unsigned long bytes) {
    unsigned long size = (bytes + 7) & ~7UL;
    if (!bytes || size > 8192 ||
#if defined(__TINYC__)
        /* TinyCC has no atomic builtins; the flag is one word and
         * only gates the locked slow path. */
        gc_workers_active_flag ||
#else
        __atomic_load_n(&gc_workers_active_flag, __ATOMIC_ACQUIRE) ||
#endif
        (gc_threshold > 0 && gc_bytes_since_collect > gc_threshold) ||
        gc_objects_len >= gc_objects_cap ||
        (unsigned long)(gc_arena_top - gc_arena_limit) < size)
        return gc_alloc_slow(bytes);
    gc_arena_top -= size;
    gc_objects[gc_objects_len].ptr = gc_arena_top;
    gc_objects[gc_objects_len].meta =
        (unsigned long long)size |
        ((unsigned long long)(gc_arena_top - gc_arena_limit) << 25);
    gc_objects_len++;
    gc_bytes_since_collect += (gc_int)size;
    return gc_arena_top;
}
#ifdef GW_RUNTIME_IMPL
gc_str gc_string(const char *, gc_int);
#else
/* Literal strings dominate generated code: inlining lets the
 * compiler fold the codepoint count of a constant literal instead
 * of calling the runtime (and scanning) on every loop iteration. */
static inline gc_str gc_string(const char *data, gc_int len) {
    gc_str s;
    gc_int cp = 0;
    for (gc_int i = 0; i < len; i++)
        cp += ((unsigned char)data[i] & 0xc0) != 0x80;
    s.data = data; s.len = len; s.cap = 0; s.cp = cp;
    return s;
}
#endif
gc_str gc_concat(gc_str, gc_str);
/* Decimal digits of n in reverse order (sign last), two at a time:
 * str(int) and key building ("k" + str(i)) run per loop iteration,
 * and the dependent divide-by-10 chain was half their cost. */
static inline int gc_int_digits(gc_int n, char *tmp) {
    static const char pairs[] =
        "0001020304050607080910111213141516171819"
        "2021222324252627282930313233343536373839"
        "4041424344454647484950515253545556575859"
        "6061626364656667686970717273747576777879"
        "8081828384858687888990919293949596979899";
    int len = 0;
    unsigned long long v = n < 0 ? 0ULL - (unsigned long long)n
                                 : (unsigned long long)n;
    while (v >= 100) {
        unsigned long long q = v / 100;
        int r = (int)(v - q * 100);
        tmp[len++] = pairs[r * 2 + 1];
        tmp[len++] = pairs[r * 2];
        v = q;
    }
    if (v >= 10) {
        tmp[len++] = pairs[v * 2 + 1];
        tmp[len++] = pairs[v * 2];
    } else {
        tmp[len++] = (char)(48 + v);
    }
    if (n < 0) tmp[len++] = 45;
    return len;
}
/* Fast paths for the two loop idioms that dominate small programs:
 * s += piece and xs = append(xs, n). When the growable buffer has
 * spare capacity and this value is still its tip, extend in place
 * without a call into the runtime. Anything else falls back to the
 * general function, which owns allocation and aliasing rules. */
static inline gc_str gc_concat_fast(gc_str a, gc_str b) {
    gc_int n = a.len + b.len;
    if (b.len > 0 && a.len >= 0 && n >= 0 && a.cap >= n &&
        ((const gc_int *)a.data)[-1] == a.len) {
        __builtin_memcpy((char *)a.data + a.len, b.data,
            (unsigned long)b.len);
        __builtin_memcpy((char *)a.data - 8, &n, sizeof(n));
        a.len = n; a.cp += b.cp;
        return a;
    }
    if (!a.len) return b;
    if (!b.len) return a;
    if (n < 0 || n > 8000) return gc_concat(a, b);
    /* Small fresh buffer (the key-building idiom "k" + str(i)):
     * allocate inline instead of a runtime call. Same growable
     * layout as gc_concat: 8-byte tip header, doubled capacity. */
    gc_int cap = a.len > 8 ? a.len : 8;
    while (cap < n) cap *= 2;
    char *base = (char *)gc_arena_alloc_fast((unsigned long)(8 + cap));
    char *buf = base + 8;
    ((gc_int *)base)[0] = n;
    __builtin_memcpy(buf, a.data, (unsigned long)a.len);
    __builtin_memcpy(buf + a.len, b.data, (unsigned long)b.len);
    gc_str out;
    out.data = buf; out.len = n; out.cap = cap; out.cp = a.cp + b.cp;
    return out;
}
#ifdef GW_RUNTIME_IMPL
gc_str gc_from_int(gc_int);
#else
static inline gc_str gc_from_int(gc_int);
#endif
/* Fused a + str(n) / str(n) + b: one allocation instead of two
 * (the str(i) temporary plus the concat buffer), with the same
 * growable layout, capacity rule, and tip check as gc_concat_fast,
 * so immutable aliasing semantics are unchanged. */
static inline gc_str gc_concat_int_fast(gc_str a, gc_int n) {
    char tmp[20];
    int digits = gc_int_digits(n, tmp);
    gc_int total = a.len + digits;
    /* digits > 0 always (gc_int_digits emits at least "0"), like
     * b.len > 0 in gc_concat_fast. Stating it lets GCC prove this
     * branch dead for a literal (cap 0 < total); without it, GCC
     * cannot bound digits and warns -Wstringop-overflow on the
     * header store below, before the literal. */
    if (digits > 0 && a.len >= 0 && total >= 0 && a.cap >= total &&
        ((const gc_int *)a.data)[-1] == a.len) {
        char *buf = (char *)a.data;
        for (int i = 0; i < digits; i++) buf[a.len + i] = tmp[digits - 1 - i];
        __builtin_memcpy(buf - 8, &total, sizeof(total));
        a.len = total; a.cp += digits;
        return a;
    }
    if (total > 8000) return gc_concat(a, gc_from_int(n));
    gc_int cap = a.len > 8 ? a.len : 8;
    while (cap < total) cap *= 2;
    char *base = (char *)gc_arena_alloc_fast((unsigned long)(8 + cap));
    char *buf = base + 8;
    ((gc_int *)base)[0] = total;
    __builtin_memcpy(buf, a.data, a.len);
    for (int i = 0; i < digits; i++) buf[a.len + i] = tmp[digits - 1 - i];
    gc_str out;
    out.data = buf; out.len = total; out.cap = cap; out.cp = a.cp + digits;
    return out;
}
static inline gc_str gc_int_concat_fast(gc_int n, gc_str b) {
    char tmp[20];
    int digits = gc_int_digits(n, tmp);
    gc_int total = digits + b.len;
    if (total > 8000) return gc_concat(gc_from_int(n), b);
    gc_int cap = digits > 8 ? digits : 8;
    while (cap < total) cap *= 2;
    char *base = (char *)gc_arena_alloc_fast((unsigned long)(8 + cap));
    char *buf = base + 8;
    ((gc_int *)base)[0] = total;
    for (int i = 0; i < digits; i++) buf[i] = tmp[digits - 1 - i];
    __builtin_memcpy(buf + digits, b.data, b.len);
    gc_str out;
    out.data = buf; out.len = total; out.cap = cap; out.cp = digits + b.cp;
    return out;
}
/* s = s + piece / s += piece in place: extend the tip buffer and
 * update the header where it lives, instead of copying the 32-byte
 * gc_str out to gc_concat_fast and back per iteration (TinyCC turns
 * that struct copy into word moves / a call). Same tip check, so
 * aliasing semantics are unchanged; anything else falls back. */
static inline void gc_concat_inplace(gc_str *a, gc_str b) {
    gc_int n = a->len + b.len;
    if (b.len > 0 && a->len >= 0 && n >= 0 && a->cap >= n &&
        ((const gc_int *)a->data)[-1] == a->len) {
        __builtin_memcpy((char *)a->data + a->len, b.data,
            (unsigned long)b.len);
        __builtin_memcpy((char *)a->data - 8, &n, sizeof(n));
        a->len = n;
        a->cp += b.cp;
        return;
    }
    *a = gc_concat_fast(*a, b);
}
static inline void gc_concat_int_inplace(gc_str *a, gc_int n) {
    char tmp[20];
    int digits = gc_int_digits(n, tmp);
    gc_int total = a->len + digits;
    if (total >= 0 && a->cap >= total &&
        ((const gc_int *)a->data)[-1] == a->len) {
        char *buf = (char *)a->data;
        for (int i = 0; i < digits; i++) buf[a->len + i] = tmp[digits - 1 - i];
        ((gc_int *)buf)[-1] = total;
        a->len = total;
        a->cp += digits;
        return;
    }
    *a = gc_concat_int_fast(*a, n);
}
/* Unique-owner variants of the in-place append/concat fast
 * paths: the emitter proves the variable is a fresh local
 * that is never aliased, captured, passed, or returned (only
 * self-append/self-concat and read-only uses), so no stale
 * alias can exist and the tip load/compare/store per
 * iteration -- a dependent store-to-load chain through the
 * header -- can be skipped. The tip is left stale on purpose:
 * any later general-path extension of the same buffer sees
 * tip != len and copies, which stays correct. */
static inline void gc_concat_inplace_unique(gc_str *a, gc_str b) {
    gc_int n = a->len + b.len;
    if (b.len > 0 && a->len >= 0 && n >= 0 && a->cap >= n) {
        __builtin_memmove((char *)a->data + a->len, b.data,
            (unsigned long)b.len);
        a->len = n;
        a->cp += b.cp;
        return;
    }
    *a = gc_concat_fast(*a, b);
}
static inline void gc_concat_int_inplace_unique(gc_str *a, gc_int n) {
    char tmp[20];
    int digits = gc_int_digits(n, tmp);
    gc_int total = a->len + digits;
    if (total >= 0 && a->cap >= total) {
        char *buf = (char *)a->data;
        for (int i = 0; i < digits; i++) buf[a->len + i] = tmp[digits - 1 - i];
        a->len = total;
        a->cp += digits;
        return;
    }
    *a = gc_concat_int_fast(*a, n);
}
#ifdef GW_RUNTIME_IMPL
gc_bool gc_eq(gc_str, gc_str);
#else
static inline gc_bool gc_eq(gc_str a, gc_str b) {
    if (a.len != b.len) return 0;
    if (a.data == b.data) return 1;
    if (a.len <= 8) {
        /* Growable buffers carry cap >= 8, so one masked word load
         * compares a short key; other strings take the byte loop. */
        if (a.cap >= 8 && b.cap >= 8) {
            unsigned long long x, y;
            __builtin_memcpy(&x, a.data, 8);
            __builtin_memcpy(&y, b.data, 8);
            unsigned long long mask =
                a.len == 8 ? ~0ULL : ((1ULL << (a.len * 8)) - 1);
            return (x & mask) == (y & mask);
        }
        for (gc_int i = 0; i < a.len; i++)
            if (a.data[i] != b.data[i]) return 0;
        return 1;
    }
    /* Word loads stay inside [0, len): whole words plus one
     * overlapping tail word, so no capacity is needed. */
    gc_int i = 0;
    for (; i + 8 <= a.len; i += 8) {
        unsigned long long x, y;
        __builtin_memcpy(&x, a.data + i, 8);
        __builtin_memcpy(&y, b.data + i, 8);
        if (x != y) return 0;
    }
    if (i < a.len) {
        unsigned long long x, y;
        __builtin_memcpy(&x, a.data + a.len - 8, 8);
        __builtin_memcpy(&y, b.data + a.len - 8, 8);
        if (x != y) return 0;
    }
    return 1;
}
#endif
#ifdef GW_RUNTIME_IMPL
gc_str gc_from_int(gc_int);
gc_int gc_strlen(gc_str);
#else
static inline gc_str gc_from_int(gc_int n) {
    char tmp[20];
    int len = gc_int_digits(n, tmp);
    char *buf = (char *)gc_arena_alloc_fast((unsigned long)len);
    for (int i = 0; i < len; i++) buf[i] = tmp[len - 1 - i];
    gc_str out;
    out.data = buf; out.len = len; out.cap = 0; out.cp = len;
    return out;
}
static inline gc_int gc_strlen(gc_str s) { return s.cp; }
#endif
gc_str gc_from_bool(gc_bool);
gc_arr gc_array(gc_int, int);
gc_arr gc_range(gc_int, gc_int, gc_int);
gc_int gc_sum(gc_arr, gc_int);
gc_arr gc_cumsum(gc_arr, gc_int);
gc_int gc_min_arr(gc_arr, gc_int);
gc_int gc_max_arr(gc_arr, gc_int);
GW_NORETURN void gc_empty(gc_int);
static inline gc_int gc_min(gc_int x, gc_int y) { return x < y ? x : y; }
static inline gc_int gc_max(gc_int x, gc_int y) { return x > y ? x : y; }
GW_NORETURN void gc_index_fail(gc_int);
#ifdef GW_RUNTIME_IMPL
void *gc_index(gc_arr, gc_int, gc_int);
gc_int gc_index_int(gc_arr, gc_int, gc_int);
#endif
void gc_print_int(gc_int);
void gc_print_bool(gc_bool);
void gc_print_str(gc_str);
void gc_print_arr(gc_arr);

/* The caller has already proved 0 <= i < a.len. Ranges take constant space. */
static inline gc_int gc_get_int(gc_arr a, gc_int i) {
    return a.tag == GC_RANGE ? a.first + i : ((gc_int *)a.data)[i];
}

/* v0.2 foundation: bytes, files, args, TCP, crypto. */
enum { GC_BYTES = 4 };
gc_arr gc_args(void);
gc_str gc_input(void);
gc_bool gc_term_raw(gc_bool);
gc_str gc_read_key(gc_int);
void gc_write_str(gc_str);
gc_str gc_env(gc_str);
void gc_exit(gc_int);
gc_int gc_now(void);
void gc_sleep_ms(gc_int);
gc_int gc_shl(gc_int, gc_int);
gc_int gc_shr(gc_int, gc_int);
gc_int gc_byte_at(gc_str, gc_int, gc_int);
gc_str gc_append_byte(gc_str, gc_int);
gc_arr gc_append(gc_arr, const void *, int);
static inline gc_arr gc_append_int(gc_arr a, gc_int v) {
    if (a.cap > a.len && ((const gc_int *)a.data)[-1] == a.len) {
        ((gc_int *)a.data)[a.len] = v;
        a.len += 1;
        ((gc_int *)a.data)[-1] = a.len;
        return a;
    }
    return gc_append(a, &v, GC_INT);
}
gc_str gc_slice_bytes(gc_str, gc_int, gc_int, gc_int);
gc_arr gc_slice_arr(gc_arr, gc_int, gc_int, gc_int);
gc_int gc_parse_int(gc_str, gc_int);
gc_str gc_hex(gc_str);
gc_str gc_unhex(gc_str, gc_int);
gc_bool gc_contains(gc_str, gc_str);
gc_bool gc_starts_with(gc_str, gc_str);
gc_bool gc_ends_with(gc_str, gc_str);
gc_int gc_index_of(gc_str, gc_str);
gc_str gc_substr(gc_str, gc_int, gc_int, gc_int);
gc_str gc_read_file(gc_str, gc_int);
gc_bool gc_write_file(gc_str, gc_str, gc_int);
gc_bool gc_exists(gc_str);
gc_str gc_rand_bytes(gc_int, gc_int);
gc_int gc_tcp_connect(gc_str, gc_int);
gc_int gc_tcp_listen(gc_int);
gc_int gc_tcp_accept(gc_int);
gc_int gc_tcp_send(gc_int, gc_str);
gc_str gc_tcp_recv(gc_int, gc_int);
void gc_tcp_close(gc_int);
gc_str gc_sha256(gc_str);
gc_str gc_sha512(gc_str);
gc_str gc_hmac_sha256(gc_str, gc_str);
gc_str gc_hkdf_sha256(gc_str, gc_str, gc_str, gc_int, gc_int);
gc_str gc_aes_gcm_encrypt(gc_str, gc_str, gc_str, gc_str, gc_int);
gc_str gc_aes_gcm_decrypt(gc_str, gc_str, gc_str, gc_str, gc_int);
gc_str gc_aes_cbc_encrypt(gc_str, gc_str, gc_str, gc_int);
gc_str gc_aes_cbc_decrypt(gc_str, gc_str, gc_str, gc_int);
gc_str gc_x25519_secret(void);
gc_str gc_x25519_public(gc_str, gc_int);
gc_str gc_x25519_shared(gc_str, gc_str, gc_int);
void gc_print_bytes(gc_str);

/* v0.3: records and maps. Tags continue the array element tags. */
enum { GC_REC = 5, GC_MAP = 6, GC_ARR = 7 };
gc_rec gc_record(gc_int);
gc_map *gc_map_new(int, void *);
/* Packed map values: stride is the tag width, mirroring width()
 * in gw.c (GC_FLOAT=8/GC_FUNC=9/GC_PTR=10 fall in the default
 * 8-byte arm; their enums are declared further down). */
static inline unsigned long gc_map_val_width(int tag) {
    switch (tag) {
    case GC_BOOL: return sizeof(gc_bool);
    case GC_STR:
    case GC_BYTES: return sizeof(gc_str);
    case GC_ARR: return sizeof(gc_arr);
    default: return sizeof(gc_int);
    }
}
static inline gc_slot gc_map_val_get(gc_map *map, gc_int i) {
    gc_slot value = (gc_slot){0};
    __builtin_memcpy(&value,
        (char *)map->vals + i * (gc_int)gc_map_val_width(map->tag),
        gc_map_val_width(map->tag));
    return value;
}
static inline void gc_map_val_set(gc_map *map, gc_int i, gc_slot value) {
    __builtin_memcpy(
        (char *)map->vals + i * (gc_int)gc_map_val_width(map->tag),
        &value, gc_map_val_width(map->tag));
}
/* Packed key accessors (see the layout note above). The sign bit
 * of the stored len is the cap >= 8 flag; a key length can never
 * reach it. gc_map_key_str is for internal hash/eq/print use:
 * cp is left as len, so only gc_map_keys may hand the result to
 * a program, after recomputing cp. cap comes back as 8 when the
 * flag is set: the buffer really has at least that much room,
 * and the tip check still guards in-place extension. */
static inline gc_int gc_map_key_len(gc_map *map, gc_int i) {
    return map->keys[i].len & 0x7fffffffffffffffLL;
}
static inline gc_str gc_map_key_str(gc_map *map, gc_int i) {
    gc_str key;
    key.data = map->keys[i].data;
    key.len = gc_map_key_len(map, i);
    key.cap = map->keys[i].len < 0 ? 8 : 0;
    key.cp = key.len;
    return key;
}
static inline void gc_map_key_set(gc_map *map, gc_int i, gc_str key) {
    map->keys[i].data = key.data;
    map->keys[i].len = key.cap >= 8
        ? key.len | (gc_int)(1ULL << 63) : key.len;
}
/* 32-bit table entry: hash tag above the low tbits index bits. */
static inline unsigned int gc_map_entry(gc_map *map,
                                        unsigned long long hash,
                                        gc_int index) {
    unsigned int tag =
        (unsigned int)(hash >> (32 + map->tbits));
    return (tag << map->tbits) | (unsigned int)(index + 1);
}
static inline unsigned int gc_map_entry_tag(gc_map *map,
                                            unsigned long long hash) {
    return (unsigned int)(hash >> (32 + map->tbits));
}
/* Word-at-a-time hash with a murmur finalizer: short keys hash in
 * one multiply instead of a dependent per-byte chain, and the
 * finalizer gives the low bits (table mask) full avalanche. */
static inline unsigned long long gc_map_hash_data(const char *data,
                                                  gc_int len,
                                                  gc_int cap) {
    const unsigned char *p = (const unsigned char *)data;
    gc_int i = 0;
    unsigned long long hash = 1469598103934665603ULL ^
        ((unsigned long long)len * 0x9e3779b97f4a7c15ULL);
    while (i + 8 <= len) {
        unsigned long long w;
        __builtin_memcpy(&w, p + i, 8);
        hash = (hash ^ w) * 1099511628211ULL;
        i += 8;
    }
    if (len > 0 && len < 8 && cap >= 8) {
        /* Growable key buffer: one masked word instead of the
         * per-byte assembly below. Same hash value as the switch
         * path, so stored hashes stay consistent either way. */
        unsigned long long w;
        __builtin_memcpy(&w, p, 8);
        w &= (1ULL << (len * 8)) - 1;
        hash = (hash ^ w) * 1099511628211ULL;
        i = len;
    }
    if (i < len) {
        unsigned long long w = 0;
        switch (len - i) {
        case 7: w |= (unsigned long long)p[i + 6] << 48; /* fallthrough */
        case 6: w |= (unsigned long long)p[i + 5] << 40; /* fallthrough */
        case 5: w |= (unsigned long long)p[i + 4] << 32; /* fallthrough */
        case 4: w |= (unsigned long long)p[i + 3] << 24; /* fallthrough */
        case 3: w |= (unsigned long long)p[i + 2] << 16; /* fallthrough */
        case 2: w |= (unsigned long long)p[i + 1] << 8; /* fallthrough */
        case 1: w |= (unsigned long long)p[i];
        }
        hash = (hash ^ w) * 1099511628211ULL;
    }
    /* One multiply of avalanche is enough: probe lengths for
     * sequential keys match the two-multiply murmur finalizer in
     * simulation, and hashing runs twice per map operation. */
    hash ^= hash >> 33;
    hash *= 0xff51afd7ed558ccdULL;
    hash ^= hash >> 29;
    return hash;
}
static inline unsigned long long gc_map_hash(gc_str key) {
    return gc_map_hash_data(key.data, key.len, key.cap);
}
void gc_map_set_slow(gc_map *, gc_str, gc_slot, unsigned long long);
/* Insert a key known absent, copying it into the map's key
 * blob (the fused concat-int set path). empty_at is the probe's
 * empty slot, or -1 when the table must be (re)built. */
void gc_map_insert_blob(gc_map *, gc_str, gc_slot,
                        unsigned long long, gc_int);
gc_slot gc_map_get_fail(gc_map *, gc_str, gc_int);
gc_bool gc_map_del(gc_map *, gc_str);
#ifdef GW_RUNTIME_IMPL
void gc_map_set(gc_map *, gc_str, gc_slot);
gc_slot gc_map_get(gc_map *, gc_str, gc_int);
gc_slot gc_map_get_or(gc_map *, gc_str, gc_slot);
gc_bool gc_map_has(gc_map *, gc_str);
void gc_map_set_concat_int(gc_map *, gc_str, gc_int, int, gc_slot);
gc_slot gc_map_get_concat_int(gc_map *, gc_str, gc_int, int, gc_int);
gc_slot gc_map_get_or_concat_int(gc_map *, gc_str, gc_int, int,
                                 gc_slot);
gc_bool gc_map_has_concat_int(gc_map *, gc_str, gc_int, int);
gc_bool gc_map_del_concat_int(gc_map *, gc_str, gc_int, int);
#else
static inline gc_int gc_map_probe(gc_map *map, gc_str key,
                                  unsigned long long hash,
                                  gc_int *empty_at) {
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
    if (empty_at) *empty_at = at;
    return -1;
}
static inline void gc_map_set(gc_map *map, gc_str key, gc_slot value) {
    unsigned long long hash = gc_map_hash(key);
    if (map->tcap) {
        gc_int empty_at = -1;
        gc_int found = gc_map_probe(map, key, hash, &empty_at);
        if (found >= 0) { gc_map_val_set(map, found, value); return; }
        if (map->len < map->cap &&
            map->len + 1 <= map->tcap - map->tcap / 8) {
            gc_map_key_set(map, map->len, key);
            gc_map_val_set(map, map->len, value);
            map->table[empty_at] =
                gc_map_entry(map, hash, map->len);
            map->len++;
            return;
        }
    }
    gc_map_set_slow(map, key, value, hash);
}
static inline gc_slot gc_map_get_or(gc_map *map, gc_str key,
                                    gc_slot fallback) {
    if (!map->tcap) return fallback;
    gc_int found = gc_map_probe(map, key, gc_map_hash(key), 0);
    return found >= 0 ? gc_map_val_get(map, found) : fallback;
}
static inline gc_slot gc_map_get(gc_map *map, gc_str key, gc_int loc) {
    if (map->tcap) {
        gc_int found = gc_map_probe(map, key, gc_map_hash(key), 0);
        if (found >= 0) return gc_map_val_get(map, found);
    }
    return gc_map_get_fail(map, key, loc);
}
static inline gc_bool gc_map_has(gc_map *map, gc_str key) {
    return map->tcap &&
           gc_map_probe(map, key, gc_map_hash(key), 0) >= 0;
}
#endif
/* Fused "prefix" + str(n) map keys: building that key the
 * general way arena-allocates a fresh string (plus a GC
 * registry entry) on every insert and every lookup, and the
 * lookup copies are pure garbage the arena retains. When the
 * key is consumed directly by a map operation, build it in a
 * caller stack buffer instead: lookups allocate nothing, and
 * an insert copies the key into the map's own key blob. A
 * prefix too long for the stack buffer falls back to the
 * general heap concat, unchanged. cap is reported as 8 (the
 * buffer really has room) so hash/eq take the masked-word
 * path; the value never escapes the map operation, so the
 * missing tip header before the buffer is never consulted. */
static inline gc_str gc_map_stack_key(gc_str a, gc_int n,
                                      int int_first, char *buf) {
    char tmp[20];
    int digits = gc_int_digits(n, tmp);
    gc_int total = a.len + digits;
    if (total > 64)
        return int_first ? gc_int_concat_fast(n, a)
                         : gc_concat_int_fast(a, n);
    char *at = buf;
    if (int_first) {
        for (int i = 0; i < digits; i++) *at++ = tmp[digits - 1 - i];
        __builtin_memcpy(at, a.data, (unsigned long)a.len);
    } else {
        __builtin_memcpy(at, a.data, (unsigned long)a.len);
        at += a.len;
        for (int i = 0; i < digits; i++) *at++ = tmp[digits - 1 - i];
    }
    if (total < 8)
        __builtin_memset(buf + total, 0, (unsigned long)(8 - total));
    gc_str out;
    out.data = buf; out.len = total; out.cap = 8;
    out.cp = a.cp + digits;
    return out;
}
#ifndef GW_RUNTIME_IMPL
static inline void gc_map_set_concat_int(gc_map *map, gc_str a,
                                         gc_int n, int int_first,
                                         gc_slot value) {
    char buf[64];
    gc_str key = gc_map_stack_key(a, n, int_first, buf);
    unsigned long long hash = gc_map_hash(key);
    gc_int empty_at = -1;
    if (map->tcap) {
        gc_int found = gc_map_probe(map, key, hash, &empty_at);
        if (found >= 0) { gc_map_val_set(map, found, value); return; }
    }
    gc_map_insert_blob(map, key, value, hash, empty_at);
}
static inline gc_slot gc_map_get_or_concat_int(gc_map *map, gc_str a,
                                               gc_int n, int int_first,
                                               gc_slot fallback) {
    if (!map->tcap) return fallback;
    char buf[64];
    gc_str key = gc_map_stack_key(a, n, int_first, buf);
    gc_int found = gc_map_probe(map, key, gc_map_hash(key), 0);
    return found >= 0 ? gc_map_val_get(map, found) : fallback;
}
static inline gc_slot gc_map_get_concat_int(gc_map *map, gc_str a,
                                            gc_int n, int int_first,
                                            gc_int loc) {
    char buf[64];
    gc_str key = gc_map_stack_key(a, n, int_first, buf);
    if (map->tcap) {
        gc_int found = gc_map_probe(map, key, gc_map_hash(key), 0);
        if (found >= 0) return gc_map_val_get(map, found);
    }
    return gc_map_get_fail(map, key, loc);
}
static inline gc_bool gc_map_has_concat_int(gc_map *map, gc_str a,
                                            gc_int n, int int_first) {
    if (!map->tcap) return 0;
    char buf[64];
    gc_str key = gc_map_stack_key(a, n, int_first, buf);
    return gc_map_probe(map, key, gc_map_hash(key), 0) >= 0;
}
static inline gc_bool gc_map_del_concat_int(gc_map *map, gc_str a,
                                            gc_int n, int int_first) {
    char buf[64];
    gc_str key = gc_map_stack_key(a, n, int_first, buf);
    return gc_map_del(map, key);
}
#endif
gc_bool gc_map_del(gc_map *, gc_str);
gc_int gc_map_len(gc_map *);
gc_arr gc_map_keys(gc_map *);
gc_arr gc_map_values(gc_map *);
gc_bool gc_map_eq(gc_map *, gc_map *);
gc_str gc_map_str(gc_map *);
void gc_print_map(gc_map *);
gc_str gc_arr_str(gc_arr);
gc_bool gc_arr_eq(gc_arr, gc_arr);
gc_str gc_slot_str(gc_slot, int, void *);
void gc_slot_str_append(gc_slot, int, void *, gc_sb *);
gc_bool gc_slot_eq(gc_slot, gc_slot, int, void *);
/* Depth guards so cyclic records/maps print as ... instead of looping. */
gc_bool gc_str_enter(void);
void gc_str_leave(void);

/* v0.4: float, recoverable decrypt, atomic files, poll/timeout TCP.
 * fd_poll with a timeout, nonblocking send/recv, and now_ms
 * deadlines; the tcp_reactor_* epoll/poll scheduler below is
 * the many-connection form of the same event loop. */
typedef double gc_float;
enum { GC_FLOAT = 8 };
#ifndef GW_RUNTIME_IMPL
/* Indexing inline (defined here, where every element tag is known):
 * bounds check plus element width, no runtime call per access. */
static inline void *gc_index(gc_arr a, gc_int i, gc_int loc) {
    if (i < 0 || i >= a.len) gc_index_fail(loc);
    unsigned long w;
    switch (a.tag) {
    case GC_BOOL: w = sizeof(gc_bool); break;
    case GC_STR:
    case GC_BYTES: w = sizeof(gc_str); break;
    case GC_ARR: w = sizeof(gc_arr); break;
    default: w = sizeof(gc_int); break;
    }
    return (char *)a.data + i * (gc_int)w;
}
static inline gc_int gc_index_int(gc_arr a, gc_int i, gc_int loc) {
    if (i < 0 || i >= a.len) gc_index_fail(loc);
    return a.tag == GC_RANGE ? a.first + i : ((gc_int *)a.data)[i];
}
#endif
/* xs = append(xs, v) in place: passing the 48-byte gc_arr by value
 * and copying it back every iteration cost more than the append
 * itself. Same tip check, so aliasing semantics are unchanged. */
static inline void gc_append_inplace(gc_arr *a, const void *elem, int tag) {
    if (a->cap > a->len && ((const gc_int *)a->data)[-1] == a->len) {
        unsigned long w;
        switch (tag) {
        case GC_BOOL: w = sizeof(gc_bool); break;
        case GC_STR:
        case GC_BYTES: w = sizeof(gc_str); break;
        case GC_ARR: w = sizeof(gc_arr); break;
        default: w = sizeof(gc_int); break;
        }
        __builtin_memcpy((char *)a->data + a->len * (gc_int)w, elem, w);
        a->len += 1;
        ((gc_int *)a->data)[-1] = a->len;
        return;
    }
    *a = gc_append(*a, elem, tag);
}
/* xs = append(xs, n) for int elements: no tag switch, no element
 * address/copy per iteration. Same tip check and fallback. */
static inline void gc_append_int_inplace(gc_arr *a, gc_int v) {
    if (a->cap > a->len && ((const gc_int *)a->data)[-1] == a->len) {
        ((gc_int *)a->data)[a->len] = v;
        a->len += 1;
        ((gc_int *)a->data)[-1] = a->len;
        return;
    }
    *a = gc_append_int(*a, v);
}
static inline void gc_append_inplace_unique(gc_arr *a,
                                            const void *elem,
                                            int tag) {
    if (a->cap > a->len) {
        unsigned long w;
        switch (tag) {
        case GC_BOOL: w = sizeof(gc_bool); break;
        case GC_STR:
        case GC_BYTES: w = sizeof(gc_str); break;
        case GC_ARR: w = sizeof(gc_arr); break;
        default: w = sizeof(gc_int); break;
        }
        __builtin_memcpy((char *)a->data + a->len * (gc_int)w, elem, w);
        a->len += 1;
        return;
    }
    *a = gc_append(*a, elem, tag);
}
static inline void gc_append_int_inplace_unique(gc_arr *a, gc_int v) {
    if (a->cap > a->len) {
        ((gc_int *)a->data)[a->len] = v;
        a->len += 1;
        return;
    }
    *a = gc_append_int(*a, v);
}
gc_str gc_from_float(gc_float);
void gc_print_float(gc_float);
gc_float gc_float_from_int(gc_int);
gc_float gc_parse_float(gc_str, gc_int);
gc_int gc_int_from_float(gc_float, gc_int);
gc_float gc_fmod(gc_float, gc_float);
static inline gc_float gc_min_float(gc_float x, gc_float y) { return x < y ? x : y; }
static inline gc_float gc_max_float(gc_float x, gc_float y) { return x > y ? x : y; }
gc_float gc_sum_float(gc_arr, gc_int);
gc_arr gc_cumsum_float(gc_arr, gc_int);
gc_float gc_min_arr_float(gc_arr, gc_int);
gc_float gc_max_arr_float(gc_arr, gc_int);
/* Decrypt variants that never abort: [bytes] with one element on
 * success (possibly empty plaintext), [] on any failure. */
gc_arr gc_aes_gcm_decrypt_try(gc_str, gc_str, gc_str, gc_str);
gc_arr gc_aes_cbc_decrypt_try(gc_str, gc_str, gc_str);
gc_bool gc_chmod_file(gc_str, gc_int);
gc_bool gc_rename_file(gc_str, gc_str);
gc_bool gc_delete_file(gc_str);
gc_int gc_file_mode(gc_str);
gc_bool gc_make_dir(gc_str);
/* Write via a temp file in the same directory, fsync, fchmod(mode),
 * rename over the target, fsync the directory (best effort). */
gc_bool gc_write_atomic(gc_str, gc_str, gc_int);
gc_int gc_now_ms(void);
gc_int gc_tcp_connect_timeout(gc_str, gc_int, gc_int);
/* 1 = readable/acceptable, 0 = timeout, -1 = error or hangup.
 * timeout_ms < 0 waits forever, 0 returns immediately. */
gc_int gc_tcp_poll(gc_int, gc_int);
/* Per-fd readiness flags (1/0/-1 as above); write=1 polls POLLOUT. */
gc_arr gc_fd_poll(gc_arr, gc_int, gc_int);
/* Empty bytes on timeout, EOF, or error; tcp_poll distinguishes. */
gc_str gc_tcp_recv_timeout(gc_int, gc_int, gc_int);
/* Bytes actually sent (>= 0, 0 = would block), -1 on error. */
gc_int gc_tcp_send_nb(gc_int, gc_str);
gc_bool gc_tcp_set_nonblocking(gc_int, gc_bool);
gc_int gc_tcp_port(gc_int);
/* Cooperative scheduler reactor: one thread, many connections.
 * tcp_reactor_new() -> opaque handle or -1. add/mod register an
 * fd for readability plus optional writability; del unregisters;
 * close releases the reactor (registered fds stay open). wait
 * returns flat [fd, flags, ...] pairs (1 readable, 2 writable,
 * 4 error/hangup), [] on timeout; timeout_ms < 0 waits forever.
 * Linux waits in epoll, other platforms in poll over the same
 * registry. One cooperative task owns a reactor at a time. */
gc_int gc_tcp_reactor_new(void);
gc_bool gc_tcp_reactor_add(gc_int, gc_int, gc_bool);
gc_bool gc_tcp_reactor_mod(gc_int, gc_int, gc_bool);
gc_bool gc_tcp_reactor_del(gc_int, gc_int);
gc_arr gc_tcp_reactor_wait(gc_int, gc_int);
void gc_tcp_reactor_close(gc_int);
/* [data] arrived, [empty] EOF/error, [] would block. */
gc_arr gc_tcp_recv_nb(gc_int, gc_int);

/* v0.5: zlib/gzip (RFC 1950/1951/1952, no external lib) and explicit
 * arena marks for long-lived event loops.
 * Compress/decompress return [bytes]: [result] on success (result may
 * be empty), [] on any failure -- corrupt input, bad checksum, bad
 * level, negative or exceeded output cap, or out of memory. They
 * never abort on bad data. Decompress takes a hard output cap
 * (anti zip-bomb); the caller chooses it, e.g. 16 MiB for a node. */
gc_arr gc_zlib_compress(gc_str, gc_int);
gc_arr gc_zlib_decompress(gc_str, gc_int);
gc_arr gc_gzip_compress(gc_str, gc_int);
gc_arr gc_gzip_decompress(gc_str, gc_int);
/* Arena marks: arena_mark() returns an opaque id; arena_reset(id)
 * frees every arena allocation made after that mark (and invalidates
 * newer marks), returning 1, or 0 for an unknown/spent id. This is
 * NOT a garbage collector: any value allocated after the mark --
 * str/bytes/array/record/map, including one stored into an older
 * record/map -- dangles after reset. Only reset when nothing
 * allocated after the mark is still reachable, e.g. at the end of an
 * event-loop iteration whose long-lived state predates the mark.
 * While a worker thread runs, arena_reset refuses and returns 0
 * (the mark stays valid); workers allocate from the same arena. */
gc_int gc_arena_mark(void);
gc_bool gc_arena_reset(gc_int);
gc_int gc_arena_used(void);
/* Hybrid GC: arena allocation stays the fast path; gc_collect()
 * traces reachable objects conservatively (stack, registers, maps,
 * queued channel values, and future closures/results)
 * and frees whole arena blocks that contain no live object. A block
 * with one live object is retained whole, so this bounds growth for
 * loop-style garbage without moving pointers. Collection runs only
 * when no worker thunk is running (a finished future awaiting
 * collection of its result does not block it); gc_collect returns
 * bytes freed, or -1 while workers run. Auto-collection triggers
 * in allocate past a threshold (default 4 MiB of garbage,
 * deferred while the object registry is huge;
 * gc_set_threshold(0) disables). */
gc_int gc_collect(void);
gc_arr gc_stats(void);
void gc_set_threshold(gc_int);

/* v0.7: FFI str conversion for generated extern wrappers. The copy
 * is scratch memory freed after the call; an embedded NUL ends the
 * string as far as C sees it. gc_from_cstr copies a returned
 * const char * into the arena (NULL becomes ""); the original is
 * never freed. */
char *gc_cstr_alloc(gc_str);
void gc_cstr_free(char *);
gc_str gc_from_cstr(const char *);

/* v0.8 stdlib (child-stdlib, integrated) */
/* gw_stdlib.h -- proposed stdlib 0.7.0 (isolated piece, not yet merged).
 *
 * Conventions follow the existing runtime:
 *  - Immutable values (str/array) are not changed in place; results are
 *    always new. Records/maps are shared references (Json, Rng, and
 *    TestCtx may be mutated).
 *  - Errors from EXTERNAL INPUT do not abort. The recoverable pattern is
 *    the same as gc_aes_gcm_decrypt_try / gc_zlib_*: results are wrapped
 *    in an array [T] with 1 element = success, 0 elements = failure
 *    (bad input / limit exceeded). In .gw that reads as [str], [int],
 *    [Json], [[int]], etc.
 *  - "Total" functions (trim/lower/path/find/math) have no wrapper
 *    because they are defined for all input and their output is not much
 *    larger than input already in memory; arena allocation failure stays
 *    R004 fatal like the whole runtime.
 *  - All limits below are anti-DoS policy for external data (chat
 *    messages, JSON APIs, config files), not language limits.
 *
 * Integration: copy these declarations into gw.h and the gw_stdlib.c
 * body into gw.c. In gw.c, the local helpers std_width()/std_view() can
 * be replaced with the existing width()/make_str()/arena_copy()
 * (duplicated here because they are static, not exported).
 */




/* ---- limits (bytes unless stated otherwise) ---- */
#define GC_STD_MAX_TEXT      (16LL * 1024 * 1024) /* split/join/replace/format */
#define GC_STD_MAX_PARTS     100000LL             /* split result parts */
#define GC_STD_MAX_REPLACE   1000000LL            /* replacement count */
#define GC_STD_MAX_SORT      4000000LL            /* sort/shuffle/unique elements */
#define GC_STD_MAX_UNIQUE    100000LL             /* unique O(n^2) */
#define GC_STD_MAX_JSON_IN   (4LL * 1024 * 1024)  /* JSON document bytes */
#define GC_STD_MAX_JSON_OUT  (8LL * 1024 * 1024)  /* stringify result bytes */
#define GC_STD_MAX_JSON_DEPTH 64LL                /* nesting []/{} */
#define GC_STD_MAX_JSON_NODES 200000LL            /* total values in document */
#define GC_STD_MAX_JSON_STR  (1024LL * 1024)      /* one JSON string/key */
#define GC_STD_MAX_FMT_WIDTH 10000LL              /* format padding width */
#define GC_STD_MAX_REPEAT    (4LL * 1024 * 1024)  /* str_repeat result */

/* ================= text ================= */
/* ASCII only: bytes >= 0x80 (UTF-8) are unchanged. Trim = " \t\r\n\v\f". */
gc_str gc_trim(gc_str s);
gc_str gc_trim_left(gc_str s);
gc_str gc_trim_right(gc_str s);
gc_str gc_trim_chars(gc_str s, gc_str cutset); /* drop cutset bytes at both ends */
gc_str gc_lower(gc_str s);
gc_str gc_upper(gc_str s);

/* split: success always has >= 1 part, so [] means error (empty
 * separator, input > GC_STD_MAX_TEXT, or parts > GC_STD_MAX_PARTS).
 * split("a,,b", ",") = ["a","","b"]; split("", ",") = [""].
 * max_parts <= 0 = no explicit limit (GC_STD_MAX_PARTS still applies);
 * the remaining text goes in the last part. */
gc_arr gc_split(gc_str s, gc_str sep);
gc_arr gc_split_limit(gc_str s, gc_str sep, gc_int max_parts);
/* Split on runs of ASCII whitespace, empty parts dropped (command
 * parsing). [] can mean empty/whitespace-only input OR limit exceeded. */
gc_arr gc_split_ws(gc_str s);

/* [str]: 0 elements when the result > GC_STD_MAX_TEXT. parts must be [str]. */
gc_arr gc_join_try(gc_arr parts, gc_str sep);
/* [str]: empty from / oversized result / replacements > limit = [].
 * max_count < 0 = all. Non-overlapping, left to right. */
gc_arr gc_replace_try(gc_str s, gc_str from, gc_str to, gc_int max_count);
gc_int gc_count_substr(gc_str s, gc_str part); /* empty part -> 0 */
/* [str]: n < 0 or result > GC_STD_MAX_REPEAT gives []. */
gc_arr gc_str_repeat_try(gc_str s, gc_int n);

/* Recoverable parsing (gc_parse_int/gc_parse_float abort instead).
 * parse_int_try: [int], accepts a +/- sign, no spaces, whole text numeric.
 * parse_float_try: [float], rejects spaces, written inf/nan, overflow. */
gc_arr gc_parse_int_try(gc_str s);
gc_arr gc_parse_float_try(gc_str s);

/* Safe formatting, NOT printf: no wild %n/%s.
 *   {}        next argument (args: [str]; stringify first with str(x))
 *   {<10} {>10} {^10}   left/right/center aligned, width in codepoints
 *   {0>5}     zero padding on the left (fill is one ASCII byte, else digits)
 *   {{  }}    literal curly braces
 * The {} count must exactly equal len(args); width > limit, unpaired
 * braces, or result > GC_STD_MAX_TEXT gives [].
 * Map variant: {name} from {str:str}; unknown name gives []. */
gc_arr gc_format_try(gc_str fmt, gc_arr args);
gc_arr gc_format_map_try(gc_str fmt, gc_map *args);

/* ================= generic arrays ================= */
/* Works for tags INT/FLOAT/BOOL/STR/BYTES/RANGE; ranges are materialized
 * (so the element limit applies). REC/MAP/ARR have no total order:
 * sort_try returns [] for those tags. Sort is stable and ascending;
 * str/bytes order is byte-lexicographic; floats put NaN at the very end.
 * Result [[T]]: 1 element = result array, 0 = error. */
gc_arr gc_sort_try(gc_arr a);
gc_arr gc_reverse_try(gc_arr a);
gc_arr gc_unique_try(gc_arr a); /* drop duplicates, first order kept */
/* find/contains are total: -1/false when not found OR the element tag
 * does not match. The element is read per the array tag (the same slot
 * as array fill). Equality uses gc_slot_eq (recursive for arr/rec/map;
 * deeply cyclic values still hit the runtime R010 guard). */
gc_int gc_arr_find(gc_arr a, gc_slot elem, int elem_tag);
gc_bool gc_arr_contains(gc_arr a, gc_slot elem, int elem_tag);
gc_int gc_arr_count(gc_arr a, gc_slot elem, int elem_tag);

/* ================= JSON =================
 * Representation fitting Gwejh static types: one recursive record, the
 * same pattern as record Node { kids: [Node], attrs: {str:str} }:
 *
 *   record Json { kind: int, b: bool, i: int, f: float, s: str,
 *                 arr: [Json], obj: {str: Json} }
 *   // kind: 0 null, 1 bool, 2 int, 3 float, 4 str, 5 array, 6 object
 *
 * Only the field matching kind is meaningful. In C, Json is a gc_rec of
 * 7 slots in exactly the order above; arr is tagged GC_REC and obj is a
 * map tagged GC_REC. Because records/maps are shared references, Json
 * can be cyclic if a program inserts a Json into itself; stringify
 * guards depth. The alternative json_get_str(doc,"x") without dynamic
 * values was rejected: nested keys/mixed arrays still need dynamic
 * values, and Json above gives that without new language types. Safe
 * access is through *_or/get/at.
 */
enum { GC_JSON_NULL = 0, GC_JSON_BOOL = 1, GC_JSON_INT = 2,
       GC_JSON_FLOAT = 3, GC_JSON_STR = 4, GC_JSON_ARR = 5, GC_JSON_OBJ = 6 };
enum { GC_JSON_SLOTS = 7 };

gc_rec gc_json_null(void);
gc_rec gc_json_bool(gc_bool v);
gc_rec gc_json_int(gc_int v);
gc_rec gc_json_float(gc_float v);
gc_rec gc_json_str(gc_str v);
gc_rec gc_json_array(void);  /* empty; fill with gc_json_push */
gc_rec gc_json_object(void); /* empty; fill with gc_json_set */
/* false when not an array/object or the node limit is exceeded. */
gc_bool gc_json_push(gc_rec arr, gc_rec value);
gc_bool gc_json_set(gc_rec obj, gc_str key, gc_rec value);

gc_int gc_json_kind(gc_rec j); /* -1 when NULL */
gc_bool gc_json_is_null(gc_rec j);
gc_str gc_json_as_str_or(gc_rec j, gc_str fallback);
gc_int gc_json_as_int_or(gc_rec j, gc_int fallback);   /* float truncated toward zero when it fits */
gc_float gc_json_as_float_or(gc_rec j, gc_float fallback); /* int widens to float */
gc_bool gc_json_as_bool_or(gc_rec j, gc_bool fallback);
gc_arr gc_json_get(gc_rec obj, gc_str key); /* [Json], [] = not an object / unknown key */
gc_arr gc_json_at(gc_rec arr, gc_int index); /* [Json], [] = not an array / out of range */
gc_int gc_json_len(gc_rec j);  /* array/object elements, -1 for other types */
gc_arr gc_json_keys(gc_rec j); /* [str] in insertion order; [] when not an object */

/* Strict bounded RFC 8259 parsing: input/depth/node/string limits
 * above; rejects leading-zero numbers, NaN/Inf, unescaped controls in
 * strings, orphan \u surrogates, invalid UTF-8, and garbage after the
 * document. Integers fitting i64 become kind int, otherwise float
 * (float overflow is an error). Duplicate keys: the last wins.
 * Result [Json]: [] = invalid/oversized document. */
gc_arr gc_json_parse(gc_str text);
/* [str]: [] when NaN/Inf is inside, a string is invalid UTF-8, depth
 * exceeds the limit (including cycles), or nodes/output exceed limits. */
gc_arr gc_json_stringify_try(gc_rec j);
/* [str] JSON quoted+escaped string only, for manual assembly. */
gc_arr gc_json_quote_try(gc_str s);

/* ================= date/time =================
 * Proposed record:
 *   record DateTime { year: int, month: int, day: int, hour: int,
 *                     minute: int, second: int, weekday: int, yearday: int }
 * weekday 0=Sunday..6=Saturday, yearday 1..366. Proleptic Gregorian
 * calendar, no timezone database: the offset is always minutes from UTC
 * (-720..840, e.g. WIB = 420). Epoch seconds must not be negative.
 */
enum { GC_DATETIME_SLOTS = 8 };
gc_arr gc_date_parts_try(gc_int epoch_sec, gc_int offset_min); /* [DateTime] */
/* [int] epoch; validates a real date (including leap years) and time. */
gc_arr gc_epoch_from_parts(gc_int year, gc_int month, gc_int day,
                           gc_int hour, gc_int minute, gc_int second,
                           gc_int offset_min);
/* [str] "2026-12-29T23:34:59+07:00"; year outside 1..9999 gives []. */
gc_arr gc_iso8601_try(gc_int epoch_sec, gc_int offset_min);
/* [str] limited format: %Y %m %d %H %M %S %z %% only, others give []. */
gc_arr gc_date_format_try(gc_int epoch_sec, gc_int offset_min, gc_str fmt);
gc_str gc_duration_str(gc_int seconds); /* "2d 03:04:05", "-00:01:30" */

/* ================= math ================= */
/* Float domain errors are NaN (IEEE), not aborts. Needs -lm when
 * linking (the runtime already uses fmod from math.h). */
gc_float gc_sqrt(gc_float x);
gc_float gc_pow(gc_float x, gc_float y);
gc_float gc_exp(gc_float x);
gc_float gc_log(gc_float x);   /* natural */
gc_float gc_log10(gc_float x);
gc_float gc_sin(gc_float x);
gc_float gc_cos(gc_float x);
gc_float gc_tan(gc_float x);
gc_float gc_asin(gc_float x);
gc_float gc_acos(gc_float x);
gc_float gc_atan(gc_float x);
gc_float gc_atan2(gc_float y, gc_float x);
gc_float gc_floor(gc_float x);
gc_float gc_ceil(gc_float x);
gc_float gc_round(gc_float x); /* half away from zero */
gc_float gc_trunc(gc_float x);
gc_float gc_fabs(gc_float x);
gc_float gc_hypot(gc_float x, gc_float y);
gc_bool gc_is_nan(gc_float x);
gc_bool gc_is_inf(gc_float x);
gc_bool gc_is_finite(gc_float x);
gc_float gc_clamp_float(gc_float x, gc_float lo, gc_float hi);
gc_int gc_clamp_int(gc_int x, gc_int lo, gc_int hi);
gc_int gc_abs_int(gc_int x); /* LLONG_MIN stays LLONG_MIN (does not fit) */
gc_int gc_gcd(gc_int a, gc_int b);        /* >= 0; gcd(0,0)=0 */
gc_arr gc_lcm_try(gc_int a, gc_int b);    /* [int], [] on overflow */
gc_arr gc_pow_int_try(gc_int base, gc_int exp); /* [int], exp<0/overflow gives [] */

/* ================= random ================= */
/* Cryptographic (getrandom//dev/urandom), no modulo bias (rejection
 * sampling). rand_int is inclusive at both ends: rand_int(1,6) is a die.
 * [int]/[float]: [] when lo>hi or the entropy source fails. */
gc_arr gc_rand_int_try(gc_int lo, gc_int hi);
gc_arr gc_rand_float_try(void); /* [0,1), 53 bits */
/* [[T]] Fisher-Yates shuffled copy; GC_STD_MAX_SORT limit. */
gc_arr gc_shuffle_try(gc_arr a);
/* [T] one random element; [] when the array is empty. Result tag = element tag. */
gc_arr gc_choice_try(gc_arr a);

/* Deterministic PRNG for games/tests (splitmix64), NOT cryptographic.
 * Proposed record: record Rng { state: int } -- state changes each draw. */
gc_rec gc_rng_new(gc_int seed);
gc_arr gc_rng_int(gc_rec rng, gc_int lo, gc_int hi); /* [int] inclusive */
gc_float gc_rng_float(gc_rec rng);                   /* [0,1) */

/* ================= paths (lexical, no FS access) ================= */
gc_bool gc_path_valid(gc_str p); /* false when a NUL byte is present */
gc_str gc_path_join(gc_str a, gc_str b); /* b absolute replaces a */
gc_str gc_path_basename(gc_str p);       /* "a/b.txt"->"b.txt", "/"->"/" */
gc_str gc_path_dirname(gc_str p);        /* "a/b"->"a", "b"->".", "/b"->"/" */
gc_str gc_path_ext(gc_str p);            /* "a.tar.gz"->".gz", ".git"->"" */
gc_str gc_path_stem(gc_str p);           /* "a/b.txt"->"b" */
/* Normalize "." and ".." lexically; a leading relative ".." is kept,
 * at an absolute root it is dropped. NOT a sandbox: symlinks are not
 * checked. For serving files use gc_path_is_within afterwards. */
gc_str gc_path_clean(gc_str p);
gc_bool gc_path_is_absolute(gc_str p);
gc_bool gc_path_is_within(gc_str base, gc_str p); /* lexical, after clean */

/* ================= assert / tests ================= */
/* A failing assert prints the location (same format as runtime fail())
 * plus the message, then exit(1). For program invariants, not for
 * validating external input. */
void gc_assert(gc_bool cond, gc_str msg, gc_int loc);
void gc_assert_eq_slot(gc_slot a, gc_slot b, int tag, void *aux,
                       gc_str msg, gc_int loc);
/* Soft test harness in .gw:
 *   record TestCtx { passed: int, failed: int }
 * check prints "ok - name" / "FAIL - name"; done prints a summary and
 * returns the failure count (suitable as an exit code). */
gc_rec gc_test_new(void);
void gc_test_check(gc_rec ctx, gc_bool cond, gc_str name);
gc_int gc_test_done(gc_rec ctx);




/* ---- Proposed Gwejh builtins (glue; paste decls into runtime/gw.h) ----
 *
 *   regex_match(pattern, text, flags)            -> bool
 *   regex_find(pattern, text, flags)             -> [str]   [] if none,
 *        else [full, group1, ...]; non-participating group = ""
 *   regex_find_all(pattern, text, flags)         -> [[str]] one inner
 *        [full, group1, ...] per match
 *   regex_replace(pattern, text, repl, flags)    -> str
 *   regex_split(pattern, text, flags)            -> [str]
 *   regex_valid(pattern, flags)                  -> [str]   [] if valid,
 *        else [error message]
 *
 * None of these abort on a bad pattern (patterns often come from user
 * input, e.g. bot commands; same precedent as zlib/decrypt_try returning
 * []): invalid pattern or limit exceeded gives false / [] / unchanged
 * text / [text]. Call regex_valid first when the distinction matters.
 * flags is "" for none, or any combination of "i", "m", "s".
 * gw.h must be included before this header. */
gc_bool gc_regex_match(gc_str pattern, gc_str text, gc_str flags);
gc_arr gc_regex_find(gc_str pattern, gc_str text, gc_str flags);
gc_arr gc_regex_find_all(gc_str pattern, gc_str text, gc_str flags);
gc_str gc_regex_replace(gc_str pattern, gc_str text, gc_str replacement,
                        gc_str flags);
gc_arr gc_regex_split(gc_str pattern, gc_str text, gc_str flags);
gc_arr gc_regex_valid(gc_str pattern, gc_str flags);

/* v0.8 optional/result/enum + stdlib wrappers */
enum { GC_FUNC = 9, GC_PTR = 10 };
gc_str gc_from_ptr(void *);
gc_str gc_chr(gc_int);
gc_int gc_ord(gc_str);
void *gc_ptr_alloc(gc_int);
void *gc_ptr_from_int(gc_int);
void gc_ptr_free(void *);
gc_int gc_ptr_read_int(void *, gc_int);
void gc_ptr_write_int(void *, gc_int, gc_int);
gc_int gc_ptr_read_byte(void *, gc_int);
void gc_ptr_write_byte(void *, gc_int, gc_int);
void *gc_ptr_read_ptr(void *, gc_int);
void gc_ptr_write_ptr(void *, gc_int, void *);
double gc_ptr_read_float(void *, gc_int);
void gc_ptr_write_float(void *, gc_int, double);
void *gc_str_ptr(gc_str);
gc_str gc_ptr_str(void *);
gc_arr gc_opt_none(int, void *);
gc_arr gc_opt_some(const void *, int, void *);
gc_arr gc_result_ok(const void *, int, void *);
/* Native HTTPS client (OpenSSL, linked only into programs that use
 * it): gc_https_request(method, url, headers, body, timeout_ms,
 * max_bytes) -> str! with certificate and hostname verification
 * always on. libssl is dlopened at the first call (GW_LIBSSL
 * names a bundled one); without it the call returns err. */
gc_arr gc_https_request(gc_str, gc_str, gc_str, gc_str, gc_int, gc_int);
/* Runtime dynamic loading for generated shims (the std:sql
 * sqlite3 loader): dlopen/dlsym on POSIX, LoadLibraryA/
 * GetProcAddress on Windows, so generated C never spells a
 * platform loader itself. NULL on failure. */
void *gc_dl_open(const char *);
void *gc_dl_sym(void *, const char *);
gc_arr gc_result_err(const void *, int, void *);
gc_str gc_enum_str(gc_int, gc_str *, gc_int);
gc_str gc_opt_str(gc_arr, int, void *);
gc_str gc_opt_enum_str(gc_arr, gc_str *, gc_int);
gc_str gc_result_str(gc_arr, int, void *, int, void *);
gc_arr gc_opt_field(gc_arr, gc_int, int, void *);
gc_str gc_char_at(gc_str, gc_int, gc_int);
gc_str gc_slice_str(gc_str, gc_int, gc_int);
gc_arr gc_concat_arr(gc_arr, gc_arr);
gc_arr gc_first(gc_arr, int, void *);
gc_arr gc_last(gc_arr, int, void *);
gc_slot gc_get_or(gc_arr, gc_int, gc_slot, int);
gc_slot gc_choice(gc_arr, gc_int);
gc_str gc_join(gc_arr, gc_str, gc_int);
gc_str gc_replace(gc_str, gc_str, gc_str, gc_int);
gc_str gc_repeat(gc_str, gc_int, gc_int);
gc_str gc_pad_start(gc_str, gc_int, gc_str);
gc_str gc_pad_end(gc_str, gc_int, gc_str);
gc_arr gc_sort(gc_arr, gc_int);
gc_arr gc_reverse(gc_arr, gc_int);
gc_arr gc_unique(gc_arr, gc_int);
gc_arr gc_shuffle(gc_arr, gc_int);
gc_int gc_rand_int(gc_int, gc_int, gc_int);
gc_float gc_rand_float(void);
gc_bool gc_parse_bool(gc_str, gc_int);
gc_str gc_input_prompt(gc_str);
gc_bool gc_map_clear(gc_map *);
gc_map *gc_map_merge(gc_map *, gc_map *);
gc_int gc_wall_ms(void);
gc_str gc_format_wib(gc_int);
gc_arr gc_date_parts_wib(gc_int);
gc_arr gc_parse_date(gc_str);
gc_bool gc_json_valid(gc_str);
gc_str gc_json_get_str(gc_str, gc_str, gc_str);
gc_int gc_json_get_int(gc_str, gc_str, gc_int);
gc_float gc_json_get_float(gc_str, gc_str, gc_float);
gc_bool gc_json_get_bool(gc_str, gc_str, gc_bool);
gc_arr gc_json_keys_text(gc_str);
gc_int gc_json_len_text(gc_str);
gc_str gc_json_escape(gc_str);
gc_str gc_json_stringify(gc_rec);
gc_str gc_json_stringify_slot(gc_slot, int, void *);
gc_str gc_base64_encode(gc_str);
gc_arr gc_base64_decode(gc_str);
gc_str gc_url_encode(gc_str);
gc_str gc_url_decode(gc_str);
gc_int gc_crc32(gc_str);
gc_str gc_sha1(gc_str);
gc_str gc_md5(gc_str);
gc_str gc_env_get(gc_str, gc_str);
gc_bool gc_env_has(gc_str);
gc_bool gc_env_set(gc_str, gc_str);
gc_str gc_cwd(void);
gc_str gc_home_dir(void);
gc_str gc_temp_dir(void);
gc_arr gc_list_dir(gc_str);
gc_bool gc_is_dir(gc_str);
gc_bool gc_is_file(gc_str);
gc_arr gc_file_size(gc_str);
gc_bool gc_copy_file(gc_str, gc_str);
gc_rec gc_run_cmd(gc_arr, gc_str, gc_int, gc_int);
