/* Exercise runtime/gw_platform.h on the host platform:
 * dlopen, thread + mutex + cond, a loopback TCP echo through
 * the socket wrappers, and subprocess spawn with pipes, wait
 * timeout, and kill. tools/check-platform.sh builds and runs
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
    test_socket();
    test_process(argv[0]);
    if (failures) {
        fprintf(stderr, "gw_platform_test: %d failure(s)\n",
                failures);
        return 1;
    }
    printf("gw_platform_test ok\n");
    return 0;
}
