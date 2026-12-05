#include "mdf.h"

#include <string.h>

unsigned mdf_u8(struct mdf_cursor *c)
{
    if (c->p >= c->end) {
        c->bad = 1;
        return 0;
    }
    return *c->p++;
}

uint32_t mdf_u32(struct mdf_cursor *c)
{
    uint32_t v = 0;
    int i;

    for (i = 0; i < 4; i++)
        v |= (uint32_t)mdf_u8(c) << (8 * i);
    return v;
}

uint64_t mdf_varint(struct mdf_cursor *c)
{
    uint64_t v = 0;
    int shift;

    for (shift = 0; shift < 64; shift += 7) {
        unsigned b = mdf_u8(c);

        v |= (uint64_t)(b & 0x7f) << shift;
        if ((b & 0x80) == 0)
            return v;
    }
    c->bad = 1;
    return 0;
}

int64_t mdf_svarint(struct mdf_cursor *c)
{
    uint64_t v = mdf_varint(c);

    return (int64_t)(v >> 1) ^ -(int64_t)(v & 1);
}

/*
 * A record: copies its first size bytes (or all of it, if it is shorter)
 * into rec and returns its length, or -1 if it runs past the end of the
 * data.  The part of rec the record does not reach is left as it was.
 */
long mdf_record(struct mdf_cursor *c, void *rec, size_t size)
{
    uint64_t len = mdf_varint(c);

    if (c->bad || len > (uint64_t)(c->end - c->p)) {
        c->bad = 1;
        return -1;
    }
    memcpy(rec, c->p, len < size ? (size_t)len : size);
    c->p += len;
    return (long)len;
}

/*
 * A meter header: copies the fields it carries into *h and returns the
 * header's length, or -1 if it is too short or runs past the end of the
 * data.  Fields after the end of the header are left as they were.
 */
int mdf_meter_header(struct mdf_cursor *c, struct mdf_meter *h)
{
    size_t len, n;

    if (c->p >= c->end) {
        c->bad = 1;
        return -1;
    }
    len = c->p[0];
    if (len <= MDF_METER_MIN || len > (size_t)(c->end - c->p)) {
        c->bad = 1;
        return -1;
    }
    n = len - 1;
    memcpy(h, c->p + 1, n < sizeof *h ? n : sizeof *h);
    c->p += len;
    return (int)len;
}
