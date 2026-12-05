/* dict.c - word dictionary for payload text */
#include "dict.h"

#include <string.h>

#define OP_LIT	0x00u
#define OP_NEW	0x80u
#define OP_REF	0xc0u
#define LIT_MAX	128u
#define NEW_MAX	64u

void dict_init(struct dict *d)
{
	unsigned i;

	memset(d, 0, sizeof(*d));
	for (i = 0; i < DICT_HASH; i++)
		d->head[i] = DICT_NONE;
	for (i = 0; i < DICT_SIZE; i++)
		d->chain[i] = DICT_NONE;
	d->recent = DICT_NONE;
}

static unsigned word_hash(const char *w, size_t n)
{
	uint32_t h = 2166136261u;	/* FNV-1a */
	size_t i;

	for (i = 0; i < n; i++)
		h = (h ^ (unsigned char)w[i]) * 16777619u;
	return (h ^ (h >> 16)) & (DICT_HASH - 1);
}

int dict_find(const struct dict *d, const char *w, size_t n)
{
	unsigned e;

	for (e = d->head[word_hash(w, n)]; e != DICT_NONE; e = d->chain[e])
		if (d->len[e] == n && memcmp(d->text[e], w, n) == 0)
			return (int)e;
	return -1;
}

/* Take entry e out of its hash chain. */
static void unlink_entry(struct dict *d, unsigned e)
{
	unsigned h = word_hash(d->text[e], d->len[e]);
	uint16_t *link = &d->head[h];

	while (*link != DICT_NONE) {
		if (*link == e) {
			*link = d->chain[e];
			d->chain[e] = DICT_NONE;
			return;
		}
		link = &d->chain[*link];
	}
}

unsigned dict_enter(struct dict *d, const char *w, size_t n)
{
	unsigned e = d->next;
	unsigned h = word_hash(w, n);

	if (d->len[e] != 0)
		unlink_entry(d, e);
	else
		d->filled++;
	if (d->recent == e)
		d->recent = DICT_NONE;
	memcpy(d->text[e], w, n);
	d->len[e] = (uint8_t)n;
	d->chain[e] = d->head[h];
	d->head[h] = (uint16_t)e;
	d->next = (e + 1) % DICT_SIZE;
	d->words++;
	return e;
}

size_t dict_bound(size_t n)
{
	/* Worst case: three-letter words between single separators, each
	 * word a NEW (4 bytes) and each separator a LIT (2 bytes). */
	return n + n / 2 + 4;
}

static int word_char(unsigned char c)
{
	return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
	       (c >= '0' && c <= '9') || c == '_';
}

/* Flush the pending literal bytes [lit, end) to out. */
static size_t put_literal(unsigned char *out, const unsigned char *lit,
			  const unsigned char *end)
{
	size_t o = 0;

	while (lit < end) {
		size_t k = (size_t)(end - lit);

		if (k > LIT_MAX)
			k = LIT_MAX;
		out[o++] = (unsigned char)(OP_LIT | (k - 1));
		memcpy(out + o, lit, k);
		o += k;
		lit += k;
	}
	return o;
}

size_t dict_encode(struct dict *d, const unsigned char *in, size_t n,
		   unsigned char *out)
{
	const unsigned char *p = in, *end = in + n, *lit = in;
	size_t o = 0;

	while (p < end) {
		const unsigned char *w = p;
		size_t k;
		int e;

		if (!word_char(*p)) {
			p++;
			continue;
		}
		while (p < end && word_char(*p))
			p++;
		k = (size_t)(p - w);
		if (k < DICT_WORD_MIN || k > DICT_WORD_MAX)
			continue;	/* stays in the literal run */
		o += put_literal(out + o, lit, w);
		lit = p;
		/* Words often repeat within a burst: try the last one first. */
		if (d->recent != DICT_NONE && d->len[d->recent] == k &&
		    memcmp(d->text[d->recent], w, k) == 0)
			e = d->recent;
		else
			e = dict_find(d, (const char *)w, k);
		if (e >= 0) {
			out[o++] = (unsigned char)(OP_REF | ((unsigned)e >> 8));
			out[o++] = (unsigned char)(e & 0xff);
			d->recent = (uint16_t)e;
			d->refs++;
		} else {
			out[o++] = (unsigned char)(OP_NEW | (k - 1));
			memcpy(out + o, w, k);
			o += k;
			dict_enter(d, (const char *)w, k);
			d->news++;
		}
	}
	d->literal_bytes += (size_t)(end - lit);
	o += put_literal(out + o, lit, end);
	return o;
}

long dict_decode(struct dict *d, const unsigned char *in, size_t n,
		 unsigned char *out, size_t cap)
{
	size_t i = 0, o = 0;

	while (i < n) {
		unsigned op = in[i++];
		size_t k;

		if (op < OP_NEW) {
			k = (op & 0x7f) + 1;
			if (k > n - i || k > cap - o)
				return -1;
			memcpy(out + o, in + i, k);
		} else if (op < OP_REF) {
			k = (op & 0x3f) + 1;
			if (k > n - i || k > cap - o || k < DICT_WORD_MIN ||
			    k > DICT_WORD_MAX)
				return -1;
			memcpy(out + o, in + i, k);
			dict_enter(d, (const char *)in + i, k);
		} else {
			unsigned e;

			if (i >= n)
				return -1;
			e = ((op & 0x3f) << 8) | in[i++];
			if (e >= DICT_SIZE || d->len[e] == 0)
				return -1;
			k = d->len[e];
			if (k > cap - o)
				return -1;
			memcpy(out + o, d->text[e], k);
			o += k;
			continue;
		}
		i += k;
		o += k;
	}
	return (long)o;
}
