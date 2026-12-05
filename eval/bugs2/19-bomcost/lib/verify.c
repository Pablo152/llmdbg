/*
 * Consistency check of a whole file.  Reads pages into private buffers,
 * so the page cache of the handle is left alone.
 */
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>

#include "pcat_int.h"

struct vctx {
	struct pcat *st;
	void (*report)(const char *msg, void *arg);
	void *arg;
	int problems;
	uint8_t *raw;
	uint8_t *dec;
};

static void problem(struct vctx *v, const char *fmt, ...)
{
	char msg[200];
	va_list ap;

	v->problems++;
	if (v->report == NULL)
		return;
	va_start(ap, fmt);
	vsnprintf(msg, sizeof msg, fmt, ap);
	va_end(ap);
	v->report(msg, v->arg);
}

/*
 * Reads and decodes one page into v->dec.  Returns 1 if the page is usable,
 * 0 if a problem was reported, negative on I/O errors.
 */
static int load(struct vctx *v, const struct pcat_table *t, uint32_t pno, int type)
{
	int rc = pcat__read_page(v->st, pno, v->raw);

	if (rc == PCAT_EIO)
		return rc;
	if (rc == 0)
		rc = pcat__check_page(v->st, v->raw, pno);
	if (rc != 0) {
		problem(v, "%s: page %u: %s", t->name, (unsigned)pno, pcat_strerror(rc));
		return 0;
	}
	if (v->raw[4] != type || v->raw[5] != t->id) {
		problem(v, "%s: page %u: unexpected page type %u for table %u", t->name, (unsigned)pno,
		        v->raw[4], v->raw[5]);
		return 0;
	}
	pcat__decode_page(v->st, v->raw, v->dec);
	return 1;
}

static int check_data(struct vctx *v, const struct pcat_table *t)
{
	uint8_t prev[PCAT_MAX_KEY];
	int have_prev = 0;
	uint64_t total = 0;

	for (uint32_t i = 0; i < t->data_pages; i++) {
		uint32_t pno = t->first_data + i;
		unsigned count;
		int rc = load(v, t, pno, PT_DATA);

		if (rc < 0)
			return rc;
		if (rc == 0)
			continue;
		count = page_header(v->dec)->count;
		if (get_be16(v->raw + 6) > t->per_page)
			problem(v, "%s: page %u: %u records, at most %u fit", t->name, (unsigned)pno,
			        get_be16(v->raw + 6), t->per_page);
		if (count == 0)
			problem(v, "%s: page %u: empty data page", t->name, (unsigned)pno);
		for (unsigned s = 0; s < count; s++) {
			uint8_t key[PCAT_MAX_KEY];

			pcat__encode_key(t, page_record(t, v->dec, s), t->key_size, key);
			if (have_prev && memcmp(prev, key, t->key_size) >= 0)
				problem(v, "%s: page %u slot %u: key out of order", t->name, (unsigned)pno, s);
			memcpy(prev, key, t->key_size);
			have_prev = 1;
		}
		total += count;
	}
	if (total != t->nrecs)
		problem(v, "%s: %llu records in data pages, header says %u", t->name,
		        (unsigned long long)total, (unsigned)t->nrecs);
	return 0;
}

/* Encoded first key below an index or data page, for comparing with entries. */
static int first_key(struct vctx *v, const struct pcat_table *t, uint32_t pno, unsigned level,
                     uint8_t *key)
{
	for (;;) {
		int rc = load(v, t, pno, level == 0 ? PT_DATA : PT_INDEX);

		if (rc <= 0)
			return rc < 0 ? rc : 1;
		if (page_header(v->dec)->count == 0)
			return 1;
		if (level == 0) {
			pcat__encode_key(t, page_record(t, v->dec, 0), t->key_size, key);
			return 0;
		}
		pno = index_child(t, v->dec, 0);
		level--;
	}
}

static int check_index(struct vctx *v, const struct pcat_table *t, uint32_t pno, unsigned level,
                       unsigned depth)
{
	uint8_t *page;
	unsigned count;
	int rc;

	if (depth > PCAT_MAX_DEPTH) {
		problem(v, "%s: index deeper than %u levels", t->name, PCAT_MAX_DEPTH);
		return 0;
	}
	rc = load(v, t, pno, PT_INDEX);
	if (rc <= 0)
		return rc;
	if (page_header(v->dec)->level != level) {
		problem(v, "%s: index page %u: level %u, expected %u", t->name, (unsigned)pno,
		        page_header(v->dec)->level, level);
		return 0;
	}
	count = page_header(v->dec)->count;
	page = malloc(v->st->page_size);
	if (page == NULL)
		return PCAT_ENOMEM;
	memcpy(page, v->dec, v->st->page_size);
	for (unsigned i = 0; i < count; i++) {
		uint32_t child = index_child(t, page, i);
		uint8_t key[PCAT_MAX_KEY];

		if (i > 0 && memcmp(index_key(t, page, i - 1), index_key(t, page, i), t->key_size) >= 0)
			problem(v, "%s: index page %u: entry %u out of order", t->name, (unsigned)pno, i);
		if (level == 0 && (child < t->first_data || child - t->first_data >= t->data_pages)) {
			problem(v, "%s: index page %u: entry %u points outside the data pages", t->name,
			        (unsigned)pno, i);
			continue;
		}
		rc = first_key(v, t, child, level, key);
		if (rc < 0)
			break;
		if (rc == 0 && memcmp(key, index_key(t, page, i), t->key_size) != 0)
			problem(v, "%s: index page %u: entry %u does not match page %u", t->name,
			        (unsigned)pno, i, (unsigned)child);
		if (level > 0) {
			rc = check_index(v, t, child, level - 1, depth + 1);
			if (rc < 0)
				break;
		}
		rc = 0;
	}
	free(page);
	return rc < 0 ? rc : 0;
}

int pcat_verify(pcat *st, void (*report)(const char *msg, void *arg), void *arg)
{
	struct vctx v;
	int rc = 0;

	if (st == NULL)
		return PCAT_EINVAL;
	v.st = st;
	v.report = report;
	v.arg = arg;
	v.problems = 0;
	v.raw = malloc(st->page_size);
	v.dec = malloc(st->page_size);
	if (v.raw == NULL || v.dec == NULL) {
		free(v.raw);
		free(v.dec);
		return PCAT_ENOMEM;
	}
	for (unsigned i = 0; i < st->ntables && rc >= 0; i++) {
		const struct pcat_table *t = &st->tables[i];

		rc = check_data(&v, t);
		if (rc >= 0 && t->index_depth > 0)
			rc = check_index(&v, t, t->index_root, t->index_depth - 1, 0);
	}
	free(v.raw);
	free(v.dec);
	return rc < 0 ? rc : v.problems;
}
