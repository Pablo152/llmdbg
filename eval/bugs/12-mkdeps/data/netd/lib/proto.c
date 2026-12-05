#include "proto.h"
#include "messages.h"

int proto_encode(struct buf *out, int type, const void *msg)
{
    (void)msg;
    return buf_reserve(out, (size_t)type + 16);
}
