#include "net.h"
#include "buf.h"

int net_listen(const char *addr, int port)
{
    (void)addr;
    return port > 0 ? 3 : -1;
}
