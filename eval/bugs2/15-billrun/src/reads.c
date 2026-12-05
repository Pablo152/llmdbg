#include "reads.h"
#include "crc32.h"
#include "diag.h"
#include "mdf.h"
#include "strutil.h"

#include <errno.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char *const reg_names[NREG] = { "E1", "PK", "SH", "OP", "CL", "EX" };

const char *reg_name(int reg)
{
    return reg >= 0 && reg < NREG ? reg_names[reg] : "??";
}

int reg_parse(const char *s)
{
    int i;

    for (i = 0; i < NREG; i++)
        if (strcmp(s, reg_names[i]) == 0)
            return i;
    return -1;
}

/*
 * kWh between two register values.  A register that went backwards is a
 * roll-over only if it went from near the top to near zero; anything else
 * (meter exchange, misread) is reported as negative.
 */
double reg_advance(double from, double to, double wrap)
{
    if (to >= from)
        return to - from;
    if (from >= wrap * 0.9 && to < wrap * 0.1)
        return to + wrap - from;
    return -1.0;
}

int read_is_actual(const struct read *r)
{
    return r->type == 'A' || r->type == 'C';
}

static unsigned char *slurp(const char *path, size_t *size)
{
    FILE *fp = fopen(path, "rb");
    unsigned char *buf = NULL;
    size_t cap = 0, n = 0;

    if (fp == NULL) {
        diag_error(path, 0, "cannot open: %s", strerror(errno));
        return NULL;
    }
    for (;;) {
        size_t got;

        if (n == cap) {
            size_t ncap = cap ? cap * 2 : 65536;
            unsigned char *b = realloc(buf, ncap);

            if (b == NULL)
                diag_fatal("out of memory loading %s", path);
            buf = b;
            cap = ncap;
        }
        got = fread(buf + n, 1, cap - n, fp);
        n += got;
        if (got == 0)
            break;
    }
    if (ferror(fp)) {
        diag_error(path, 0, "read error");
        fclose(fp);
        free(buf);
        return NULL;
    }
    fclose(fp);
    *size = n;
    return buf;
}

/* Where the decoder is in the file, and the arrays it is filling. */
struct load {
    const char *path;
    const unsigned char *buf;
    int base;
    long rcap, hcap;
    long *first;        /* index in rb->all of each register's first read */
};

/* One register of meter m: its header and its reads, which go into rb->all. */
static int load_register(struct mdf_cursor *c, struct readbook *rb, const struct meter *m,
                         struct hist *h, long *first, struct load *ld)
{
    struct mdf_register rh;
    int64_t units = 0;
    int day = ld->base;
    double scale;
    unsigned digits;
    long n;
    int k;

    n = mdf_record(c, &rh, sizeof rh);
    if (n < 0 || !MDF_HAS(n, struct mdf_register, nreads)) {
        diag_error(ld->path, 0, "meter %s: bad register header", m->id);
        return -1;
    }
    if (rh.code >= NREG || rh.decimals > 3 || rh.nreads == 0) {
        diag_error(ld->path, 0, "meter %s: bad register %u", m->id, (unsigned)rh.code);
        return -1;
    }
    digits = MDF_HAS(n, struct mdf_register, digits) ? rh.digits : (unsigned)meter_digits(m);
    if (digits < 4 || digits > 9) {
        diag_error(ld->path, 0, "meter %s %s: bad register size", m->id, reg_name(rh.code));
        return -1;
    }
    h->meter = NULL;
    h->reg = rh.code;
    h->wrap = pow(10.0, digits);
    h->r = NULL;
    h->n = rh.nreads;
    *first = rb->nreads;

    scale = pow(10.0, rh.decimals);
    for (k = 0; k < h->n; k++) {
        uint64_t delta = mdf_varint(c);
        struct read *r;

        if (delta > 100000 || (k > 0 && delta == 0)) {
            diag_error(ld->path, 0, "meter %s %s: bad read date", m->id, reg_name(h->reg));
            return -1;
        }
        day += (int)delta;
        if (rb->nreads == ld->rcap) {
            long ncap = ld->rcap ? ld->rcap * 2 : 65536;
            struct read *v = realloc(rb->all, (size_t)ncap * sizeof *v);

            if (v == NULL)
                diag_fatal("out of memory loading %s", ld->path);
            rb->all = v;
            ld->rcap = ncap;
        }
        r = &rb->all[rb->nreads++];
        r->day = day;
        r->type = (char)mdf_u8(c);
        units += mdf_svarint(c);
        r->value = (double)units / scale;
        if (c->bad || strchr("ACE", r->type) == NULL || r->type == '\0' || units < 0 ||
            r->value >= h->wrap) {
            diag_error(ld->path, 0, "meter %s %s: bad read", m->id, reg_name(h->reg));
            return -1;
        }
        if (r->type == 'E')
            rb->network_est++;
    }
    return 0;
}

/*
 * One meter: its header, then its registers.  The meter and its registers
 * are added to the readbook once all of them have been read.
 */
static int decode_meter(struct mdf_cursor *c, struct readbook *rb, struct load *ld)
{
    long first[NREG];
    struct meter mt;
    struct hist regs[NREG];
    struct meter *m;
    long offset = (long)(c->p - ld->buf);
    int len, k;

    len = mdf_meter_header(c, &mt.hdr);
    if (len < 0) {
        diag_error(ld->path, 0, "bad meter header at offset %ld", offset);
        return -1;
    }
    if ((mt.hdr.kind != 'M' && mt.hdr.kind != 'S') || mt.hdr.serial < 1000000 ||
        mt.hdr.serial > 9999999) {
        diag_error(ld->path, 0, "bad meter number at offset %ld", offset);
        return -1;
    }
    snprintf(mt.id, sizeof mt.id, "%c%07u", mt.hdr.kind, (unsigned)mt.hdr.serial);
    if (mt.hdr.nregs == 0 || mt.hdr.nregs > NREG) {
        diag_error(ld->path, 0, "meter %s: bad register count", mt.id);
        return -1;
    }
    if (rb->nmeters > 0 && strcmp(rb->m[rb->nmeters - 1].id, mt.id) >= 0) {
        diag_error(ld->path, 0, "meter %s: out of order", mt.id);
        return -1;
    }
    mt.hdr_len = (unsigned)len;
    mt.offset = offset;
    mt.nregs = mt.hdr.nregs;
    for (k = 0; k < mt.nregs; k++) {
        if (load_register(c, rb, &mt, &regs[k], &first[k], ld) < 0)
            return -1;
        if (k > 0 && regs[k].reg <= regs[k - 1].reg) {
            diag_error(ld->path, 0, "meter %s: registers out of order", mt.id);
            return -1;
        }
    }

    if (rb->n + mt.nregs > ld->hcap) {
        long ncap = ld->hcap ? ld->hcap * 2 : 1024;
        struct hist *v = realloc(rb->h, (size_t)ncap * sizeof *v);
        long *f = realloc(ld->first, (size_t)ncap * sizeof *f);

        if (v == NULL || f == NULL)
            diag_fatal("out of memory loading %s", ld->path);
        rb->h = v;
        ld->first = f;
        ld->hcap = ncap;
    }
    mt.first = rb->n;
    m = &rb->m[rb->nmeters++];
    *m = mt;
    for (k = 0; k < m->nregs; k++) {
        regs[k].meter = m;
        rb->h[rb->n] = regs[k];
        ld->first[rb->n] = first[k];
        rb->n++;
    }
    return 0;
}

int reads_load(const char *path, struct readbook *rb)
{
    struct mdf_cursor c;
    struct mdf_file fh;
    struct load ld;
    unsigned char *buf;
    size_t size;
    uint32_t i, crc;
    long n;

    memset(rb, 0, sizeof *rb);
    memset(&ld, 0, sizeof ld);
    buf = slurp(path, &size);
    if (buf == NULL)
        return -1;
    if (size < 10 || memcmp(buf, MDF_MAGIC, 4) != 0 || buf[4] != MDF_VERSION) {
        diag_error(path, 0, "not a version %d meter data file", MDF_VERSION);
        free(buf);
        return -1;
    }
    c.p = buf + size - 4;
    c.end = buf + size;
    c.bad = 0;
    crc = mdf_u32(&c);
    if (crc != crc32_of(buf, size - 4)) {
        diag_error(path, 0, "checksum mismatch");
        free(buf);
        return -1;
    }
    c.p = buf + 5;
    c.end = buf + size - 4;

    n = mdf_record(&c, &fh, sizeof fh);
    if (n < 0 || !MDF_HAS(n, struct mdf_file, nmeters) || fh.nmeters == 0 ||
        fh.nmeters > size / MDF_METER_MIN) {
        diag_error(path, 0, "bad file header");
        free(buf);
        return -1;
    }
    rb->created = MDF_HAS(n, struct mdf_file, created) ? (int)fh.created : 0;
    rb->agent = MDF_HAS(n, struct mdf_file, agent) ? fh.agent : 0;
    rb->m = calloc(fh.nmeters, sizeof *rb->m);
    if (rb->m == NULL)
        diag_fatal("out of memory loading %s", path);

    ld.path = path;
    ld.buf = buf;
    ld.base = (int)fh.base_day;
    for (i = 0; i < fh.nmeters && !c.bad; i++)
        if (decode_meter(&c, rb, &ld) < 0)
            goto fail;
    if (c.bad || c.p != c.end) {
        diag_error(path, 0, "truncated or trailing data");
        goto fail;
    }
    for (i = 0; i < (uint32_t)rb->n; i++)
        rb->h[i].r = &rb->all[ld.first[i]];
    free(ld.first);
    free(buf);
    return 0;

fail:
    free(ld.first);
    free(buf);
    reads_free(rb);
    return -1;
}

void reads_free(struct readbook *rb)
{
    free(rb->all);
    free(rb->h);
    free(rb->m);
    memset(rb, 0, sizeof *rb);
}

const struct meter *reads_meter(const struct readbook *rb, const char *id)
{
    int lo = 0, hi = rb->nmeters - 1;

    while (lo <= hi) {
        int mid = lo + (hi - lo) / 2;
        int c = strcmp(rb->m[mid].id, id);

        if (c == 0)
            return &rb->m[mid];
        if (c < 0)
            lo = mid + 1;
        else
            hi = mid - 1;
    }
    return NULL;
}

const struct hist *reads_hist(const struct readbook *rb, const char *meter, int reg)
{
    const struct meter *m = reads_meter(rb, meter);
    int i;

    if (m == NULL)
        return NULL;
    for (i = m->first; i < m->first + m->nregs; i++)
        if (rb->h[i].reg == reg)
            return &rb->h[i];
    return NULL;
}

/* Index of the first read on or after day. */
static int lower_bound(const struct hist *h, int day)
{
    int lo = 0, hi = h->n;

    while (lo < hi) {
        int mid = lo + (hi - lo) / 2;

        if (h->r[mid].day < day)
            lo = mid + 1;
        else
            hi = mid;
    }
    return lo;
}

/* Actual read taken on exactly this day, or -1. */
int hist_on(const struct hist *h, int day)
{
    int i = lower_bound(h, day);

    if (i < h->n && h->r[i].day == day && read_is_actual(&h->r[i]))
        return i;
    return -1;
}

/* Last actual read before day, or -1. */
int hist_prev_actual(const struct hist *h, int day)
{
    int i = lower_bound(h, day) - 1;

    while (i >= 0 && !read_is_actual(&h->r[i]))
        i--;
    return i;
}

/* First actual read after day, or -1. */
int hist_next_actual(const struct hist *h, int day)
{
    int i = lower_bound(h, day + 1);

    while (i < h->n && !read_is_actual(&h->r[i]))
        i++;
    return i < h->n ? i : -1;
}

/* Actual read closest to day within +-window days; earlier wins a tie. */
int hist_nearest_actual(const struct hist *h, int day, int window)
{
    int best = -1, best_dist = window + 1;
    int i = lower_bound(h, day - window);

    for (; i < h->n && h->r[i].day <= day + window; i++) {
        int dist = h->r[i].day > day ? h->r[i].day - day : day - h->r[i].day;

        if (read_is_actual(&h->r[i]) && dist < best_dist) {
            best = i;
            best_dist = dist;
        }
    }
    return best;
}

int hist_first_actual(const struct hist *h)
{
    int i;

    for (i = 0; i < h->n; i++)
        if (read_is_actual(&h->r[i]))
            return i;
    return -1;
}
