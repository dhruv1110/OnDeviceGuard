/* Producer test helper, never linked into or shipped as part of the SDK runtime. */
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <errno.h>
#include <netdb.h>
#include <sys/socket.h>
#include <unistd.h>

static _Atomic unsigned attempts;
static void report(void) {
    char output[80];
    int size = snprintf(output, sizeof(output), "ODG_NETWORK_ATTEMPTS=%u\n", atomic_load(&attempts));
    if (size > 0 && size < (int)sizeof(output)) (void)write(STDERR_FILENO, output, (size_t)size);
}
__attribute__((constructor)) static void initialize(void) { atexit(report); }
static int deny_socket(int domain, int type, int protocol) { (void)domain; (void)type; (void)protocol; atomic_fetch_add(&attempts, 1); errno=EPERM; return -1; }
static int deny_connect(int fd, const struct sockaddr *address, socklen_t size) { (void)fd; (void)address; (void)size; atomic_fetch_add(&attempts, 1); errno=EPERM; return -1; }
static ssize_t deny_sendto(int fd, const void *buffer, size_t size, int flags, const struct sockaddr *address, socklen_t length) { (void)fd; (void)buffer; (void)size; (void)flags; (void)address; (void)length; atomic_fetch_add(&attempts, 1); errno=EPERM; return -1; }
static int deny_lookup(const char *host, const char *service, const struct addrinfo *hints, struct addrinfo **result) { (void)host; (void)service; (void)hints; (void)result; atomic_fetch_add(&attempts, 1); return EAI_FAIL; }
#define INTERPOSE(replacement, original) \
    __attribute__((used)) static const struct { const void *new_function; const void *old_function; } \
    interpose_##original __attribute__((section("__DATA,__interpose"))) = { (const void *)&replacement, (const void *)&original }
INTERPOSE(deny_socket, socket);
INTERPOSE(deny_connect, connect);
INTERPOSE(deny_sendto, sendto);
INTERPOSE(deny_lookup, getaddrinfo);
