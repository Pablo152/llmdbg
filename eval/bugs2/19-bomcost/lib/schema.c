/*
 * Table schemas: parsing the field descriptors, and the public accessors
 * for tables and fields.
 */
#include <stdlib.h>

#include "pcat_int.h"

static size_t natural_size(unsigned type)
{
	switch (type) {
	case PCAT_U8:
		return 1;
	case PCAT_U16:
		return 2;
	case PCAT_U32:
	case PCAT_I32:
		return 4;
	case PCAT_U64:
	case PCAT_I64:
		return 8;
	default:
		return 0;
	}
}

static void copy_name(char *dst, const uint8_t *src, size_t n)
{
	size_t len = n;

	while (len > 0 && (src[len - 1] == ' ' || src[len - 1] == 0))
		len--;
	memcpy(dst, src, len);
	dst[len] = 0;
}

static int build_plan(struct pcat_table *t)
{
	size_t at = 0;
	unsigned n = 0;

	t->plan = calloc(2 * (size_t)t->nfields + 1, sizeof *t->plan);
	if (t->plan == NULL)
		return PCAT_ENOMEM;
	for (unsigned i = 0; i < t->nfields; i++) {
		const struct field_desc *f = &t->fields[i];

		if (f->offset > at) {
			t->plan[n].offset = (uint16_t)at;
			t->plan[n].size = (uint16_t)(f->offset - at);
			t->plan[n].type = 0;
			n++;
		}
		t->plan[n].offset = f->offset;
		t->plan[n].size = f->size;
		t->plan[n].type = f->type;
		n++;
		at = (size_t)f->offset + f->size;
	}
	if (at < t->rec_size) {
		t->plan[n].offset = (uint16_t)at;
		t->plan[n].size = (uint16_t)(t->rec_size - at);
		t->plan[n].type = 0;
		n++;
	}
	t->nplan = n;
	return 0;
}

/*
 * Parses the descriptors of table t from a raw schema page, starting at
 * byte `off`.  Fields must be in offset order without overlap; the key
 * fields come first and cover the start of the record without gaps.
 */
int pcat__parse_schema(struct pcat *st, struct pcat_table *t, const uint8_t *page, unsigned off)
{
	size_t end = 0;

	if (t->nfields == 0 || t->nfields > PCAT_MAX_FIELDS || t->key_fields == 0 ||
	    t->key_fields > t->nfields)
		return PCAT_EFORMAT;
	if ((size_t)off + (size_t)t->nfields * FIELD_DESC_SIZE > st->page_size)
		return PCAT_EFORMAT;
	t->fields = calloc(t->nfields, sizeof *t->fields);
	if (t->fields == NULL)
		return PCAT_ENOMEM;
	t->key_size = 0;
	for (unsigned i = 0; i < t->nfields; i++) {
		const uint8_t *d = page + off + (size_t)i * FIELD_DESC_SIZE;
		struct field_desc *f = &t->fields[i];
		size_t nat;

		copy_name(f->name, d, PCAT_NAME_LEN);
		f->type = d[16];
		f->flags = d[17];
		f->offset = get_be16(d + 18);
		f->size = get_be16(d + 20);
		if (f->name[0] == 0 || f->size == 0 || f->offset < end ||
		    (size_t)f->offset + f->size > t->rec_size)
			return PCAT_EFORMAT;
		nat = natural_size(f->type);
		if (f->type == PCAT_CHAR) {
			if (f->size > PCAT_MAX_KEY && (f->flags & FIELD_KEY))
				return PCAT_EFORMAT;
		} else if (nat == 0 || nat != f->size || f->offset % nat != 0) {
			return PCAT_EFORMAT;
		}
		if (i < t->key_fields) {
			if (!(f->flags & FIELD_KEY) || f->offset != t->key_size)
				return PCAT_EFORMAT;
			t->key_size += f->size;
		} else if (f->flags & FIELD_KEY) {
			return PCAT_EFORMAT;
		}
		end = (size_t)f->offset + f->size;
	}
	if (t->key_size == 0 || t->key_size > PCAT_MAX_KEY)
		return PCAT_EFORMAT;
	return build_plan(t);
}

unsigned pcat_table_count(const pcat *st)
{
	return st->ntables;
}

const pcat_table *pcat_table_at(const pcat *st, unsigned i)
{
	return i < st->ntables ? &st->tables[i] : NULL;
}

int pcat_table_find(const pcat *st, const char *name, const pcat_table **out)
{
	if (st == NULL || name == NULL || out == NULL)
		return PCAT_EINVAL;
	for (unsigned i = 0; i < st->ntables; i++) {
		if (strcmp(st->tables[i].name, name) == 0) {
			*out = &st->tables[i];
			return 0;
		}
	}
	return PCAT_ENOTABLE;
}

const char *pcat_table_name(const pcat_table *t)
{
	return t->name;
}

size_t pcat_record_size(const pcat_table *t)
{
	return t->rec_size;
}

size_t pcat_key_size(const pcat_table *t)
{
	return t->key_size;
}

uint32_t pcat_record_count(const pcat_table *t)
{
	return t->nrecs;
}

unsigned pcat_field_count(const pcat_table *t)
{
	return t->nfields;
}

static void fill_field(const struct field_desc *f, struct pcat_field *out)
{
	out->name = f->name;
	out->type = (enum pcat_type)f->type;
	out->offset = f->offset;
	out->size = f->size;
	out->key = (f->flags & FIELD_KEY) != 0;
}

int pcat_field_at(const pcat_table *t, unsigned i, struct pcat_field *out)
{
	if (t == NULL || out == NULL || i >= t->nfields)
		return PCAT_EINVAL;
	fill_field(&t->fields[i], out);
	return 0;
}

int pcat_field_find(const pcat_table *t, const char *name, struct pcat_field *out)
{
	if (t == NULL || name == NULL || out == NULL)
		return PCAT_EINVAL;
	for (unsigned i = 0; i < t->nfields; i++) {
		if (strcmp(t->fields[i].name, name) == 0) {
			fill_field(&t->fields[i], out);
			return 0;
		}
	}
	return PCAT_ENOFIELD;
}

const char *pcat_type_name(enum pcat_type type)
{
	switch (type) {
	case PCAT_CHAR:
		return "char";
	case PCAT_U8:
		return "u8";
	case PCAT_U16:
		return "u16";
	case PCAT_U32:
		return "u32";
	case PCAT_I32:
		return "i32";
	case PCAT_U64:
		return "u64";
	case PCAT_I64:
		return "i64";
	}
	return "?";
}
