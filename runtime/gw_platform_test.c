/* Exercise runtime/gw_platform.h on the host platform:
 * dlopen, thread + mutex + cond, once/TLS, time and machine
 * queries, guard-page stacks, secure random, file/directory
 * operations, raw terminal, a loopback TCP echo through the
 * socket wrappers plus host connect and the readiness
 * reactor, and subprocess spawn with pipes, wait timeout,
 * and kill. tools/check-platform.sh builds and runs
 * this natively, cross-compiles it with MinGW when present,
 * and otherwise compile-checks the _WIN32 branch against
 * stub Win32 headers.
 *
 * The binary re-invokes itself as the child:
 *   --child <text>  print <text> to stdout, exit 7
 *   --sleep         sleep 30 s (the parent kills it) */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "gw_platform.h"

#if defined(_WIN32)
#include <winsock2.h>
#include <ws2tcpip.h>
#else
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/socket.h>
#endif

#if defined(_WIN32)
#define GW_TEST_SOCK(s) ((SOCKET)(s))
#else
#define GW_TEST_SOCK(s) ((int)(s))
#endif

static int failures;
#define CHECK(cond, msg)                                       \
    do {                                                       \
        if (!(cond)) {                                         \
            fprintf(stderr, "FAIL %s:%d %s\n", __FILE__,       \
                    __LINE__, msg);                            \
            failures++;                                        \
        }                                                      \
    } while (0)

static void test_dl(void) {
    void *lib = gw_plat_dl_open(NULL);
    void *sym;
    CHECK(lib != NULL, "dl_open(NULL) opens the main program");
    sym = gw_plat_dl_sym(lib, "malloc");
    (void)sym; /* checked below only off Windows */
    /* Windows executables export almost nothing, so the symbol
     * may legitimately be absent there. */
#if !defined(_WIN32)
    CHECK(sym != NULL, "dl_sym finds malloc in the main program");
#endif
    CHECK(gw_plat_dl_sym(lib, "gw_no_such_symbol_xyz") == NULL,
          "dl_sym misses cleanly");
    CHECK(gw_plat_dl_open("gw-no-such-library-xyz") == NULL,
          "dl_open misses cleanly");
#if !defined(_WIN32)
    CHECK(gw_plat_dl_error() != NULL, "dl_error explains the miss");
#endif
    gw_plat_dl_close(NULL);
}

static gw_plat_mutex counter_mutex = GW_PLAT_MUTEX_INIT;
static gw_plat_cond counter_cond = GW_PLAT_COND_INIT;
static int counter;

static void *counter_main(void *arg) {
    int i;
    (void)arg;
    for (i = 0; i < 1000; i++) {
        gw_plat_mutex_lock(&counter_mutex);
        counter++;
        if (counter >= 1000) gw_plat_cond_broadcast(&counter_cond);
        gw_plat_mutex_unlock(&counter_mutex);
    }
    return NULL;
}

static void test_thread(void) {
    gw_plat_thread a, b;
    CHECK(gw_plat_thread_create(&a, counter_main, NULL) == 0,
          "thread_create a");
    CHECK(gw_plat_thread_create(&b, counter_main, NULL) == 0,
          "thread_create b");
    CHECK(!gw_plat_thread_is_self(&a), "is_self false for worker");
    gw_plat_mutex_lock(&counter_mutex);
    while (counter < 2000)
        gw_plat_cond_wait(&counter_cond, &counter_mutex);
    gw_plat_mutex_unlock(&counter_mutex);
    CHECK(counter == 2000, "mutex+cond counter reached 2000");
    CHECK(gw_plat_thread_join(&a) == 0, "thread_join a");
    CHECK(gw_plat_thread_join(&b) == 0, "thread_join b");
    CHECK(gw_plat_mutex_trylock(&counter_mutex) == 0,
          "mutex_trylock on a free mutex");
    gw_plat_mutex_unlock(&counter_mutex);
}

static void test_socket(void) {
    gw_plat_socket listener, client, server;
    struct sockaddr_in addr;
    socklen_t addr_len = sizeof addr;
    gw_plat_pollfd pfd;
    char buf[16];
    gw_plat_ssize n;

    CHECK(gw_plat_socket_init() == 0, "socket_init");
    listener = gw_plat_socket_create(AF_INET, SOCK_STREAM, 0);
    CHECK(listener != GW_PLAT_INVALID_SOCKET, "socket_create");
    memset(&addr, 0, sizeof addr);
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(0x7f000001UL);
    addr.sin_port = 0;
    CHECK(bind(GW_TEST_SOCK(listener), (struct sockaddr *)&addr,
               sizeof addr) == 0,
          "bind loopback");
    CHECK(listen(GW_TEST_SOCK(listener), 1) == 0, "listen");
    CHECK(getsockname(GW_TEST_SOCK(listener), (struct sockaddr *)&addr,
                      &addr_len) == 0,
          "getsockname");
    client = gw_plat_socket_create(AF_INET, SOCK_STREAM, 0);
    CHECK(client != GW_PLAT_INVALID_SOCKET, "socket_create client");
    CHECK(connect(GW_TEST_SOCK(client), (struct sockaddr *)&addr,
                  sizeof addr) == 0,
          "connect loopback");
    server = (gw_plat_socket)accept(GW_TEST_SOCK(listener), NULL, NULL);
    CHECK(server != GW_PLAT_INVALID_SOCKET, "accept");
    CHECK(gw_plat_socket_set_nonblock(server, 1) == 0,
          "set_nonblock on");
    n = gw_plat_socket_recv(server, buf, sizeof buf);
    CHECK(n == -1 &&
              gw_plat_socket_would_block(gw_plat_socket_error()),
          "nonblocking recv would-block");
    CHECK(gw_plat_socket_set_nonblock(server, 0) == 0,
          "set_nonblock off");
    CHECK(gw_plat_socket_send(client, "ping", 4) == 4, "send");
    pfd.fd = server;
    pfd.events = GW_PLAT_POLLIN;
    pfd.revents = 0;
    CHECK(gw_plat_socket_poll(&pfd, 1, 5000) == 1 &&
              (pfd.revents & GW_PLAT_POLLIN),
          "poll readable");
    memset(buf, 0, sizeof buf);
    n = gw_plat_socket_recv(server, buf, sizeof buf - 1);
    CHECK(n == 4 && memcmp(buf, "ping", 4) == 0, "recv ping");
    gw_plat_socket_close(client);
    gw_plat_socket_close(server);
    gw_plat_socket_close(listener);
}

static gw_plat_once once_obj = GW_PLAT_ONCE_INIT;
static int once_runs;
static void once_bump(void) { once_runs++; }

static void test_stage2(void) {
    gw_plat_tls tls;
    gw_plat_mutex mutex = GW_PLAT_MUTEX_INIT;
    gw_plat_cond cond = GW_PLAT_COND_INIT;
    unsigned char random_a[32], random_b[32];
    void *stack;
    long long now = gw_plat_now_ms();
    gw_plat_term term;
    gw_plat_sigpipe_guard guard;
    char cwd[4096];
    int i, same = 1;

    gw_plat_once_call(&once_obj, once_bump);
    gw_plat_once_call(&once_obj, once_bump);
    CHECK(once_runs == 1, "once runs exactly once");
    CHECK(gw_plat_tls_create(&tls, NULL) == 0, "tls_create");
    CHECK(gw_plat_tls_get(&tls) == NULL, "tls starts NULL");
    CHECK(gw_plat_tls_set(&tls, (void *)42) == 0, "tls_set");
    CHECK(gw_plat_tls_get(&tls) == (void *)42, "tls_get");
    CHECK(gw_plat_thread_id() != 0, "thread_id nonzero");
    gw_plat_yield();
    gw_plat_mutex_lock(&mutex);
    CHECK(gw_plat_cond_timedwait_ms(&cond, &mutex, 20) == 1,
          "cond timedwait times out");
    gw_plat_mutex_unlock(&mutex);
    CHECK(now > 0 && gw_plat_now_ms() >= now, "monotonic ms");
    CHECK(gw_plat_wall_ms() > 1700000000000LL, "wall ms epoch");
    CHECK(gw_plat_cpu_count() >= 1, "cpu_count");
    CHECK(gw_plat_page_size() >= 1024, "page_size");
    stack = gw_plat_stack_alloc(1024 * 1024);
    CHECK(stack != NULL, "guard stack alloc");
    if (stack) {
        char *usable = (char *)stack + gw_plat_page_size();
        usable[0] = 7;
        usable[1024 * 1024 - 1] = 9;
        CHECK(usable[0] == 7 && usable[1024 * 1024 - 1] == 9,
              "guard stack usable range");
        gw_plat_stack_free(stack, 1024 * 1024);
    }
    CHECK(gw_plat_stack_top(12345) != 0, "stack_top");
    CHECK(gw_plat_random_bytes(random_a, sizeof random_a) == 0,
          "random_bytes a");
    CHECK(gw_plat_random_bytes(random_b, sizeof random_b) == 0,
          "random_bytes b");
    for (i = 0; i < 32; i++)
        if (random_a[i] != random_b[i]) same = 0;
    CHECK(!same, "random_bytes differ");
    CHECK(gw_plat_strncasecmp("Chunked", "chunked", 7) == 0,
          "strncasecmp");
    CHECK(gw_plat_getpid() > 0, "getpid");
    CHECK(gw_plat_env_set("GW_PLAT_TEST_ENV", "stage2") == 0,
          "env_set");
    CHECK(getenv("GW_PLAT_TEST_ENV") &&
              strcmp(getenv("GW_PLAT_TEST_ENV"), "stage2") == 0,
          "env_set visible to getenv");
    CHECK(gw_plat_cwd(cwd, sizeof cwd) == 0 && cwd[0],
          "cwd");
    memset(&term, 0, sizeof term);
    if (gw_plat_term_raw(&term, 1)) {
        CHECK(gw_plat_term_raw(&term, 0) == 1, "term restore");
    }
    CHECK(gw_plat_term_read_key(cwd, 1, 0) >= 0,
          "term_read_key poll does not hang");
    gw_plat_sigpipe_ignore(&guard);
    gw_plat_sigpipe_restore(&guard);
}

typedef struct {
    const char *want;
    int found;
    int count;
} ListCtx;
static int list_cb(const char *name, void *ctx_) {
    ListCtx *ctx = ctx_;
    ctx->count++;
    if (strcmp(name, ctx->want) == 0) ctx->found = 1;
    return 0;
}

static void test_files(void) {
    char path[128], renamed[128], dir[128];
    gw_plat_file_info info;
    ListCtx ctx;
    snprintf(path, sizeof path, "gw-plat-test-%lld.tmp",
             gw_plat_getpid());
    snprintf(renamed, sizeof renamed, "gw-plat-test-%lld.renamed",
             gw_plat_getpid());
    snprintf(dir, sizeof dir, "gw-plat-test-%lld.dir",
             gw_plat_getpid());
    gw_plat_delete_file(path);
    gw_plat_delete_file(renamed);
    CHECK(gw_plat_write_atomic(path, "hello", 5, 0644, 1) == 0,
          "write_atomic");
    CHECK(gw_plat_file_stat(path, &info) == 0 && info.exists &&
              info.is_file && !info.is_dir && info.size == 5,
          "file_stat file");
    CHECK(gw_plat_file_exists(path), "file_exists");
    CHECK(gw_plat_write_atomic(path, "hello world", 11, 0644,
                               2) == 0,
          "write_atomic replaces");
    CHECK(gw_plat_file_stat(path, &info) == 0 && info.size == 11,
          "write_atomic replaced size");
    CHECK(gw_plat_chmod(path, 0600) == 0, "chmod");
    CHECK(gw_plat_rename_file(path, renamed) == 0, "rename");
    CHECK(!gw_plat_file_exists(path) &&
              gw_plat_file_exists(renamed),
          "rename moved the file");
    /* 1 when a previous Windows run left the empty dir
     * behind (the pid in the name repeats under Wine). */
    CHECK(gw_plat_mkdir_one(dir) >= 0, "mkdir_one");
    CHECK(gw_plat_mkdir_one(dir) == 1, "mkdir_one exists");
    CHECK(gw_plat_file_stat(dir, &info) == 0 && info.is_dir,
          "file_stat dir");
    ctx.want = renamed;
    ctx.found = 0;
    ctx.count = 0;
    CHECK(gw_plat_list_dir(".", list_cb, &ctx) > 0 && ctx.found,
          "list_dir finds the renamed file");
    CHECK(gw_plat_list_dir("gw-no-such-dir-xyz", list_cb, &ctx) ==
              -1,
          "list_dir missing dir");
    CHECK(gw_plat_delete_file(renamed) == 0, "delete_file");
#if !defined(_WIN32)
    /* No portable rmdir in the platform layer yet; the test
     * directory is removed by the harness shell on POSIX and
     * left as an empty dir on Windows. */
    CHECK(remove(dir) == 0, "remove test dir");
#endif
}

static void test_connect_reactor(void) {
    gw_plat_socket listener, client, server;
    struct sockaddr_in addr;
    socklen_t addr_len = sizeof addr;
    gw_plat_reactor reactor;
    gw_plat_socket ready_fds[4];
    int ready_flags[4];
    char buf[16];
    int port;

    listener = gw_plat_socket_create(AF_INET, SOCK_STREAM, 0);
    CHECK(listener != GW_PLAT_INVALID_SOCKET, "reactor listener");
    gw_plat_socket_set_reuseaddr(listener);
    CHECK(gw_plat_socket_bind_any(listener, 0) == 0, "bind_any");
    CHECK(gw_plat_socket_listen(listener, 4) == 0, "listen");
    port = gw_plat_socket_local_port(listener);
    CHECK(port > 0, "local_port");
    memset(&addr, 0, sizeof addr);
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(0x7f000001UL);
    addr.sin_port = htons((unsigned short)port);
    (void)addr_len;
    client = gw_plat_tcp_connect("127.0.0.1", port, 5000, -1);
    CHECK(client != GW_PLAT_INVALID_SOCKET, "tcp_connect host");
    server = gw_plat_socket_accept(listener);
    CHECK(server != GW_PLAT_INVALID_SOCKET, "socket_accept");
    gw_plat_socket_no_sigpipe(server);
    CHECK(gw_plat_socket_send_dontwait(client, "ping", 4) == 4,
          "send_dontwait");
    CHECK(gw_plat_reactor_init(&reactor) == 0, "reactor_init");
    CHECK(gw_plat_reactor_ctl(&reactor, server, 0, 0) == 0,
          "reactor add");
    CHECK(gw_plat_reactor_ctl(&reactor, server, 1, 1) == 0,
          "reactor mod want_write");
    CHECK(gw_plat_reactor_wait(&reactor, 5000, ready_fds,
                               ready_flags, 4) == 1 &&
              ready_fds[0] == server &&
              (ready_flags[0] & 1) && (ready_flags[0] & 2),
          "reactor reports readable+writable");
    memset(buf, 0, sizeof buf);
    CHECK(gw_plat_socket_recv_dontwait(server, buf,
                                       sizeof buf - 1) == 4 &&
              memcmp(buf, "ping", 4) == 0,
          "recv_dontwait ping");
    CHECK(gw_plat_socket_recv_dontwait(server, buf,
                                       sizeof buf) == -1 &&
              gw_plat_socket_would_block(gw_plat_socket_error()),
          "recv_dontwait would-block");
    CHECK(gw_plat_reactor_ctl(&reactor, server, 0, 2) == 0,
          "reactor del");
    CHECK(gw_plat_reactor_wait(&reactor, 10, ready_fds,
                               ready_flags, 4) == 0,
          "reactor empty wait times out");
    gw_plat_reactor_destroy(&reactor);
    gw_plat_socket_close(client);
    gw_plat_socket_close(server);
    gw_plat_socket_close(listener);
    CHECK(gw_plat_tcp_connect("127.0.0.1", port, 200, -1) ==
              GW_PLAT_INVALID_SOCKET,
          "tcp_connect refused is invalid");
}

static void test_process(const char *self) {
    gw_plat_process proc;
    gw_plat_pipes pipes;
    char *child_argv[4];
    char out[128];
    size_t used = 0;
    gw_plat_ssize n;

    child_argv[0] = (char *)self;
    child_argv[1] = "--child";
    child_argv[2] = "hello \"quoted\" world";
    child_argv[3] = NULL;
    CHECK(gw_plat_spawn(child_argv, 1, &proc, &pipes) == 0,
          "spawn child with pipes");
    gw_plat_pipe_close(pipes.in_fd);
    gw_plat_pipe_close(pipes.err_fd);
    while ((n = gw_plat_pipe_read(pipes.out_fd, out + used,
                                  sizeof out - 1 - used)) > 0)
        used += (size_t)n;
    out[used] = '\0';
    gw_plat_pipe_close(pipes.out_fd);
    CHECK(strstr(out, "hello \"quoted\" world") != NULL,
          "child argv survived quoting");
    CHECK(gw_plat_process_wait(&proc, 5000) == 1, "wait child");
    CHECK(proc.exit_code == 7, "child exit code 7");
    CHECK(gw_plat_process_wait(&proc, 0) == 1, "wait again");
    gw_plat_process_close(&proc);

    child_argv[1] = "--sleep";
    child_argv[2] = NULL;
    CHECK(gw_plat_spawn(child_argv, 0, &proc, &pipes) == 0,
          "spawn sleeper");
    CHECK(gw_plat_process_wait(&proc, 50) == 0, "wait timeout");
    CHECK(gw_plat_process_kill(&proc) == 0, "kill sleeper");
    CHECK(gw_plat_process_wait(&proc, 5000) == 1, "reap sleeper");
#if !defined(_WIN32)
    CHECK(proc.exit_code == 128 + 9, "sleeper died by SIGKILL");
#endif
    gw_plat_process_close(&proc);

    child_argv[0] = "/no/such/prog-xyz";
    child_argv[1] = NULL;
#if defined(_WIN32)
    CHECK(gw_plat_spawn(child_argv, 1, &proc, &pipes) == 1,
          "spawn missing is cannot-execute");
#else
    CHECK(gw_plat_spawn(child_argv, 1, &proc, &pipes) == 0,
          "spawn missing forks");
    gw_plat_pipe_close(pipes.in_fd);
    gw_plat_pipe_close(pipes.out_fd);
    gw_plat_pipe_close(pipes.err_fd);
    CHECK(gw_plat_process_wait(&proc, 5000) == 1,
          "wait missing");
    CHECK(proc.exit_code == 127, "missing exits 127");
    gw_plat_process_close(&proc);
#endif
}

int main(int argc, char **argv) {
    if (argc >= 2 && strcmp(argv[1], "--child") == 0) {
        printf("%s\n", argc >= 3 ? argv[2] : "");
        fflush(stdout);
        return 7;
    }
    if (argc >= 2 && strcmp(argv[1], "--sleep") == 0) {
        gw_plat_sleep_ms(30000);
        return 0;
    }
    test_dl();
    test_thread();
    test_stage2();
    test_files();
    test_socket();
    test_connect_reactor();
    test_process(argv[0]);
    if (failures) {
        fprintf(stderr, "gw_platform_test: %d failure(s)\n",
                failures);
        return 1;
    }
    printf("gw_platform_test ok\n");
    return 0;
}
