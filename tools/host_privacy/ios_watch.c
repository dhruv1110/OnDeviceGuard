/* Producer-only simulator observer; never distributed with the SDK. */
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <netdb.h>
#include <stdio.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static _Atomic unsigned event_count;
static void event(const char *kind) {
    if (atomic_fetch_add(&event_count, 1) >= 64) return;
    char line[128];
    int n = snprintf(line, sizeof(line), "ODG_HOST_WATCH pid=%d event=%s\n", getpid(), kind);
    if (n > 0 && n < (int)sizeof(line)) {
        (void)write(STDERR_FILENO, line, (size_t)n);
        const char *folder = getenv("TMPDIR");
        char path[PATH_MAX];
        if (folder && snprintf(path, sizeof(path), "%s/odg-host-watch.events", folder) < (int)sizeof(path)) {
            int fd = open(path, O_WRONLY | O_CREAT | O_APPEND, 0600);
            if (fd >= 0) { (void)write(fd, line, (size_t)n); (void)close(fd); }
        }
    }
}
__attribute__((constructor)) static void initialize(void) { event("loaded"); }
static int external_address(const struct sockaddr *address, socklen_t length) {
    if (!address) return 0;
    if (address->sa_family == AF_INET && length >= sizeof(struct sockaddr_in)) {
        uint32_t ip = ntohl(((const struct sockaddr_in *)address)->sin_addr.s_addr);
        return (ip >> 24) != 127;
    }
    if (address->sa_family == AF_INET6 && length >= sizeof(struct sockaddr_in6)) {
        const struct in6_addr *ip = &((const struct sockaddr_in6 *)address)->sin6_addr;
        if (IN6_IS_ADDR_LOOPBACK(ip)) return 0;
        if (IN6_IS_ADDR_V4MAPPED(ip)) return ip->s6_addr[12] != 127;
        return 1;
    }
    return 0;
}
static int watch_connect(int fd, const struct sockaddr *address, socklen_t length) {
    if (external_address(address, length)) event("external_connect");
    return connect(fd, address, length);
}
static ssize_t watch_sendto(int fd, const void *buffer, size_t size, int flags,
                            const struct sockaddr *address, socklen_t length) {
    if (external_address(address, length)) event("external_sendto");
    return sendto(fd, buffer, size, flags, address, length);
}
static int watch_lookup(const char *host, const char *service,
                        const struct addrinfo *hints, struct addrinfo **result) {
    if (host && strcmp(host, "localhost") && strcmp(host, "127.0.0.1") && strcmp(host, "::1")) event("external_lookup");
    return getaddrinfo(host, service, hints, result);
}
#define INTERPOSE(replacement, original) \
    __attribute__((used)) static const struct { const void *replacement; const void *original; } \
    interpose_##original __attribute__((section("__DATA,__interpose"))) = { (const void *)&replacement, (const void *)&original }
INTERPOSE(watch_connect, connect);
INTERPOSE(watch_sendto, sendto);
INTERPOSE(watch_lookup, getaddrinfo);
