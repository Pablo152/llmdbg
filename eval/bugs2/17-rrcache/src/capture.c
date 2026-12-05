#include "capture.h"
#include "util.h"
#include "wire.h"

#include <stdlib.h>
#include <string.h>

#define MAX_REPORTED 10
#define MAX_RECORD 65536 * 2 + 16

int capture_open(struct capture *cp, const char *path)
{
	uint8_t hdr[12];

	memset(cp, 0, sizeof *cp);
	cp->path = path;
	cp->fp = fopen(path, "rb");
	if (cp->fp == NULL)
		return -1;
	if (fread(hdr, 1, sizeof hdr, cp->fp) != sizeof hdr || memcmp(hdr, "RQLG", 4) != 0 ||
	    wire_u16(hdr + 4) != 1) {
		fclose(cp->fp);
		cp->fp = NULL;
		return -2;
	}
	cp->start = wire_u32(hdr + 8);
	cp->cap = 4096;
	cp->buf = xmalloc(cp->cap);
	return 0;
}

void capture_close(struct capture *cp)
{
	if (cp->fp != NULL)
		fclose(cp->fp);
	free(cp->buf);
	cp->fp = NULL;
	cp->buf = NULL;
}

void capture_bad(struct capture *cp, const struct crecord *rec, const char *why)
{
	cp->malformed++;
	if (cp->reported < MAX_REPORTED) {
		cp->reported++;
		warnx("%s: record %lu: %s", cp->path, rec->index, why);
	}
}

/* Split "u16 n, n bytes" at *pos. */
static int chunk(const uint8_t *b, size_t len, size_t *pos, const uint8_t **out, size_t *olen)
{
	if (*pos + 2 > len)
		return -1;
	size_t n = wire_u16(b + *pos);
	if (*pos + 2 + n > len)
		return -1;
	*out = b + *pos + 2;
	*olen = n;
	*pos += 2 + n;
	return 0;
}

int capture_next(struct capture *cp, struct crecord *rec)
{
	uint8_t lenb[4];

	for (;;) {
		size_t got = fread(lenb, 1, 4, cp->fp);
		if (got == 0)
			return 0;
		if (got != 4)
			return -1;
		size_t n = wire_u32(lenb);
		if (n < 6 || n > MAX_RECORD)
			return -1;
		if (n > cp->cap) {
			cp->cap = n;
			cp->buf = xrealloc(cp->buf, cp->cap);
		}
		if (fread(cp->buf, 1, n, cp->fp) != n)
			return -1;
		cp->records++;
		memset(rec, 0, sizeof *rec);
		rec->index = cp->records;
		rec->ms = wire_u32(cp->buf);
		rec->kind = cp->buf[4];
		size_t pos = 6;
		if (rec->ms < cp->last_ms) {
			capture_bad(cp, rec, "time goes backwards");
			continue;
		}
		int bad = chunk(cp->buf, n, &pos, &rec->msg1, &rec->len1) < 0;
		if (!bad && rec->kind == CREC_CLIENT)
			bad = chunk(cp->buf, n, &pos, &rec->msg2, &rec->len2) < 0;
		if (bad || pos != n || rec->kind < CREC_CLIENT || rec->kind > CREC_COMMAND) {
			capture_bad(cp, rec, "bad record framing");
			continue;
		}
		cp->last_ms = rec->ms;
		return 1;
	}
}
