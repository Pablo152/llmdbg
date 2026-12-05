/* varint.c - LEB128 variable-length integers */
#include "varint.h"

size_t varint_len(uint64_t v)
{
	size_t n = 1;

	while (v >= 0x80) {
		v >>= 7;
		n++;
	}
	return n;
}

size_t varint_put(unsigned char *p, uint64_t v)
{
	size_t n = 0;

	while (v >= 0x80) {
		p[n++] = (unsigned char)(v | 0x80);
		v >>= 7;
	}
	p[n++] = (unsigned char)v;
	return n;
}

size_t varint_get(const unsigned char *p, size_t n, uint64_t *v)
{
	uint64_t r = 0;
	unsigned shift = 0;
	size_t i;

	for (i = 0; i < n && i < VARINT_MAX; i++) {
		r |= (uint64_t)(p[i] & 0x7f) << shift;
		if ((p[i] & 0x80) == 0) {
			*v = r;
			return i + 1;
		}
		shift += 7;
	}
	return 0;
}

void vcur_init(struct vcur *c, const void *p, size_t n)
{
	c->p = p;
	c->left = n;
	c->bad = 0;
}

uint64_t vcur_uint(struct vcur *c)
{
	uint64_t v = 0;
	size_t k;

	if (c->bad)
		return 0;
	k = varint_get(c->p, c->left, &v);
	if (k == 0) {
		c->bad = 1;
		return 0;
	}
	c->p += k;
	c->left -= k;
	return v;
}

int64_t vcur_sint(struct vcur *c)
{
	return zigzag_dec(vcur_uint(c));
}

const unsigned char *vcur_bytes(struct vcur *c, size_t n)
{
	const unsigned char *p = c->p;

	if (c->bad || n > c->left) {
		c->bad = 1;
		return NULL;
	}
	c->p += n;
	c->left -= n;
	return p;
}
