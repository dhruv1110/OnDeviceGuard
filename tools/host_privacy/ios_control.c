#include <arpa/inet.h>
#include <netdb.h>
#include <sys/socket.h>
#include <unistd.h>
int main(void) {
    struct sockaddr_in address = {.sin_len=sizeof(address), .sin_family=AF_INET, .sin_port=htons(9)};
    inet_pton(AF_INET, "192.0.2.1", &address.sin_addr);
    /* Invalid descriptors prove API observation without sending any packets. */
    (void)connect(-1, (struct sockaddr *)&address, sizeof(address));
    (void)sendto(-1, "synthetic", 9, 0, (struct sockaddr *)&address, sizeof(address));
    struct addrinfo hints={.ai_flags=AI_NUMERICHOST}, *result=0;
    if (getaddrinfo("192.0.2.1", "9", &hints, &result) == 0) freeaddrinfo(result);
    return 0;
}
