/*
 * Converting pages between the file format and the cached form, and
 * encoding keys for comparison.
 */
#include "pcat_int.h"

static void put16(uint8_t *d, uint16_t v)
{
	memcpy(d, &v, sizeof v);
}

static void put32(uint8_t *d, uint32_t v)
{
	memcpy(d, &v, sizeof v);
}

static void put64(uint8_t *d, uint64_t v)
{
	memcpy(d, &v, sizeof v);
}

/*
 * CHAR fields are space-padded in the file and NUL-padded in memory.
 */
static void decode_text(uint8_t *dst, const uint8_t *src, size_t n)
{
	int tail = 1;

	while (n-- > 0) {
		uint8_t c = src[n];

		if (tail && (c == ' ' || c == 0))
			c = 0;
		else
			tail = 0;
		dst[n] = c;
	}
}

static void zero_fill(uint8_t *dst, size_t n)
{
	while (n-- > 0)
		*dst++ = 0;
}

static void decode_record(const struct pcat_table *t, const uint8_t *src, uint8_t *dst)
{
	for (unsigned i = 0; i < t->nplan; i++) {
		const struct dec_op *op = &t->plan[i];
		const uint8_t *s = src + op->offset;
		uint8_t *d = dst + op->offset;

		switch (op->type) {
		case PCAT_U8:
			*d = *s;
			break;
		case PCAT_U16:
			put16(d, get_be16(s));
			break;
		case PCAT_U32:
		case PCAT_I32:
			put32(d, get_be32(s));
			break;
		case PCAT_U64:
		case PCAT_I64:
			put64(d, get_be64(s));
			break;
		case PCAT_CHAR:
			decode_text(d, s, op->size);
			break;
		default:
			zero_fill(d, op->size);
			break;
		}
	}
}

static void decode_index(const struct pcat_table *t, const uint8_t *raw, uint8_t *out, unsigned count)
{
	const uint8_t *s = raw + PAGE_HDR;
	uint8_t *d = out + PAGE_HDR;

	for (unsigned i = 0; i < count; i++) {
		put32(d, get_be32(s));
		memcpy(d + 4, s + 4, t->key_size);
		s += t->ent_disk;
		d += t->ent_mem;
	}
}

static const struct pcat_table *table_by_id(const struct pcat *st, unsigned id)
{
	for (unsigned i = 0; i < st->ntables; i++)
		if (st->tables[i].id == id)
			return &st->tables[i];
	return NULL;
}

/*
 * Decodes a raw page that has passed pcat__check_page().  For data and
 * index pages the count is clamped to what fits in a page, so a damaged
 * page cannot make readers run off the end of the buffer.
 */
void pcat__decode_page(const struct pcat *st, const uint8_t *raw, uint8_t *out)
{
	struct page_hdr h;
	const struct pcat_table *t;

	h.crc = get_be32(raw);
	h.type = raw[4];
	h.table = raw[5];
	h.count = get_be16(raw + 6);
	h.page_no = get_be32(raw + 8);
	h.level = raw[12];
	h.flags = raw[13];
	h.spare = 0;

	t = table_by_id(st, h.table);
	if (h.type == PT_DATA && t != NULL) {
		if (h.count > t->per_page)
			h.count = (uint16_t)t->per_page;
		for (unsigned i = 0; i < h.count; i++)
			decode_record(t, page_record(t, raw, i), out + PAGE_HDR + (size_t)i * t->rec_size);
	} else if (h.type == PT_INDEX && t != NULL) {
		if (h.count > t->ents_per_page)
			h.count = (uint16_t)t->ents_per_page;
		decode_index(t, raw, out, h.count);
	} else {
		memcpy(out + PAGE_HDR, raw + PAGE_HDR, st->page_size - PAGE_HDR);
	}
	memcpy(out, &h, sizeof h);
}

/*
 * Encodes the first `len` bytes of the key of a record (or of a
 * record-shaped key buffer) in host layout.  `len` is rounded down to a
 * field boundary; returns the number of bytes written.
 */
size_t pcat__encode_key(const struct pcat_table *t, const void *rec, size_t len, uint8_t *out)
{
	const uint8_t *r = rec;
	size_t n = 0;

	for (unsigned i = 0; i < t->key_fields; i++) {
		const struct field_desc *f = &t->fields[i];
		const uint8_t *s = r + f->offset;
		uint8_t *d = out + f->offset;
		uint64_t v;

		if ((size_t)f->offset + f->size > len)
			break;
		switch (f->type) {
		case PCAT_CHAR: {
			size_t k = 0;

			while (k < f->size && s[k] != 0) {
				d[k] = s[k];
				k++;
			}
			while (k < f->size)
				d[k++] = 0;
			break;
		}
		case PCAT_U8:
			d[0] = s[0];
			break;
		case PCAT_U16: {
			uint16_t x;

			memcpy(&x, s, 2);
			d[0] = (uint8_t)(x >> 8);
			d[1] = (uint8_t)x;
			break;
		}
		case PCAT_U32:
		case PCAT_I32: {
			uint32_t x;

			memcpy(&x, s, 4);
			if (f->type == PCAT_I32)
				x ^= 0x80000000u;
			for (int b = 0; b < 4; b++)
				d[b] = (uint8_t)(x >> (24 - 8 * b));
			break;
		}
		default:
			memcpy(&v, s, 8);
			if (f->type == PCAT_I64)
				v ^= 0x8000000000000000ull;
			for (int b = 0; b < 8; b++)
				d[b] = (uint8_t)(v >> (56 - 8 * b));
			break;
		}
		n = (size_t)f->offset + f->size;
	}
	return n;
}

/*
 * Compares the key of a cached record with an encoded key of `len` bytes.
 */
int pcat__key_cmp(const struct pcat_table *t, const uint8_t *rec, const uint8_t *ekey, size_t len)
{
	uint8_t buf[PCAT_MAX_KEY];
	size_t n = pcat__encode_key(t, rec, len, buf);

	if (n < len)
		len = n;
	return memcmp(buf, ekey, len);
}
