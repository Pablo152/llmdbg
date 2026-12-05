#include "wire.h"
#include "util.h"

#include <string.h>

#define MAX_POINTERS 32

uint16_t wire_u16(const uint8_t *p)
{
	return (uint16_t)(p[0] << 8 | p[1]);
}

uint32_t wire_u32(const uint8_t *p)
{
	return (uint32_t)p[0] << 24 | (uint32_t)p[1] << 16 | (uint32_t)p[2] << 8 | p[3];
}

int wire_name(const uint8_t *buf, size_t len, size_t *off, struct dname *out)
{
	size_t pos = *off, end = 0;
	unsigned o = 0, nlabels = 0, jumps = 0;
	int jumped = 0;

	for (;;) {
		if (pos >= len)
			return -1;
		unsigned l = buf[pos];
		if ((l & 0xc0) == 0xc0) {
			if (pos + 1 >= len || ++jumps > MAX_POINTERS)
				return -1;
			size_t target = (size_t)(l & 0x3f) << 8 | buf[pos + 1];
			if (!jumped)
				end = pos + 2;
			jumped = 1;
			if (target >= pos)
				return -1;     /* pointers must point backwards */
			pos = target;
			continue;
		}
		if (l & 0xc0)
			return -1;
		if (l == 0) {
			if (!jumped)
				end = pos + 1;
			break;
		}
		if (pos + 1 + l > len || o + 1 + l + 1 > DNAME_MAXLEN)
			return -1;
		out->wire[o++] = (uint8_t)l;
		for (unsigned i = 1; i <= l; i++)
			out->wire[o++] = (uint8_t)ascii_lower(buf[pos + i]);
		nlabels++;
		pos += 1 + l;
	}
	out->wire[o++] = 0;
	out->len = (uint8_t)o;
	out->nlabels = (uint8_t)nlabels;
	*off = end;
	return 0;
}

static void next_section(struct wire_msg *m)
{
	while (m->left == 0 && m->section < 3) {
		m->section++;
		if (m->section < 3)
			m->left = m->count[m->section + 1];
	}
}

int wire_open(struct wire_msg *m, const uint8_t *buf, size_t len)
{
	size_t pos = 12;

	memset(m, 0, sizeof *m);
	if (len < 12)
		return -1;
	m->buf = buf;
	m->len = len;
	m->id = wire_u16(buf);
	m->flags = wire_u16(buf + 2);
	for (int i = 0; i < 4; i++)
		m->count[i] = wire_u16(buf + 4 + 2 * i);
	if (m->count[0] != 1)
		return -1;
	if (wire_name(buf, len, &pos, &m->qname) < 0 || pos + 4 > len)
		return -1;
	m->qtype = wire_u16(buf + pos);
	m->qclass = wire_u16(buf + pos + 2);
	m->pos = pos + 4;
	m->section = SEC_ANSWER;
	m->left = m->count[1];
	next_section(m);
	return 0;
}

int wire_next(struct wire_msg *m, struct wire_rr *rr)
{
	size_t pos = m->pos;

	if (m->section >= 3)
		return 0;
	if (wire_name(m->buf, m->len, &pos, &rr->owner) < 0 || pos + 10 > m->len)
		return -1;
	rr->type = wire_u16(m->buf + pos);
	rr->rclass = wire_u16(m->buf + pos + 2);
	rr->ttl = wire_u32(m->buf + pos + 4);
	rr->rdlen = wire_u16(m->buf + pos + 8);
	rr->rdoff = pos + 10;
	rr->section = m->section;
	if (rr->rdoff + rr->rdlen > m->len)
		return -1;
	if (rr->ttl > 0x7fffffffu)      /* RFC 2181 8: treat as zero */
		rr->ttl = 0;
	m->pos = rr->rdoff + rr->rdlen;
	m->left--;
	next_section(m);
	return 1;
}
