#pragma once
#include "buf.h"
int proto_encode(struct buf *out, int type, const void *msg);
