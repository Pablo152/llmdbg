/*
 * Lookups and iteration.
 */
#include "pcat_int.h"

struct position {
	uint32_t pno;		/* data page */
	unsigned slot;
	const uint8_t *page;	/* cached page, valid until the next fetch */
};

static int check_table(const pcat *st, const pcat_table *t)
{
	if (st == NULL || t == NULL || t->owner != st)
		return PCAT_EINVAL;
	return 0;
}

static uint32_t end_page(const struct pcat_table *t)
{
	return t->first_data + t->data_pages;
}

/*
 * Positions on the first record whose key is not less than the encoded key.
 * Sets pos->page to NULL if there is no such record.
 */
static int seek(struct pcat *st, const struct pcat_table *t, const uint8_t *ekey, size_t len,
                struct position *pos)
{
	uint32_t pno;
	int rc;

	pos->page = NULL;
	if (t->data_pages == 0)
		return 0;
	rc = pcat__descend(st, t, ekey, len, &pno);
	if (rc != 0)
		return rc;
	for (; pno < end_page(t); pno++) {
		const uint8_t *page;
		unsigned slot;

		rc = pcat__fetch(st, pno, PT_DATA, t->id, &page);
		if (rc != 0)
			return rc;
		slot = pcat__lower_bound(t, page, ekey, len);
		if (slot < page_header(page)->count) {
			pos->pno = pno;
			pos->slot = slot;
			pos->page = page;
			return 0;
		}
	}
	return 0;
}

/*
 * Re-reads the page of the position (an earlier callback may have caused it
 * to be evicted) and moves to the next page when the slot has run past
 * the end.  Sets pos->page to NULL at the end of the table.
 */
static int settle(struct pcat *st, const struct pcat_table *t, struct position *pos)
{
	while (pos->pno < end_page(t)) {
		int rc = pcat__fetch(st, pos->pno, PT_DATA, t->id, &pos->page);

		if (rc != 0)
			return rc;
		if (pos->slot < page_header(pos->page)->count)
			return 0;
		pos->pno++;
		pos->slot = 0;
	}
	pos->page = NULL;
	return 0;
}

int pcat_get(pcat *st, const pcat_table *t, const void *key, const void **rec)
{
	uint8_t ekey[PCAT_MAX_KEY];
	struct position pos;
	const uint8_t *r;
	size_t len;
	int rc;

	if ((rc = check_table(st, t)) != 0)
		return rc;
	if (key == NULL || rec == NULL)
		return PCAT_EINVAL;
	len = pcat__encode_key(t, key, t->key_size, ekey);
	rc = seek(st, t, ekey, len, &pos);
	if (rc != 0)
		return rc;
	if (pos.page == NULL)
		return PCAT_ENOTFOUND;
	r = page_record(t, pos.page, pos.slot);
	if (pcat__key_cmp(t, r, ekey, len) != 0)
		return PCAT_ENOTFOUND;
	*rec = r;
	return 0;
}

int pcat_copy(pcat *st, const pcat_table *t, const void *key, void *buf)
{
	const void *rec;
	int rc;

	if (buf == NULL)
		return PCAT_EINVAL;
	rc = pcat_get(st, t, key, &rec);
	if (rc != 0)
		return rc;
	memcpy(buf, rec, t->rec_size);
	return 0;
}

/* Runs a callback with the page of its record pinned. */
static int visit(struct pcat *st, const uint8_t *page, pcat_visit fn, const void *rec, void *arg)
{
	unsigned slot;
	int rc = pcat__pin(st, page, &slot);

	if (rc != 0)
		return rc;
	rc = fn(rec, arg);
	pcat__unpin(st, slot);
	if (rc < 0)
		return rc;
	return rc == PCAT_NEXT ? PCAT_NEXT : PCAT_STOP;
}

int pcat_scan(pcat *st, const pcat_table *t, pcat_visit fn, void *arg)
{
	struct position pos;
	int rc;

	if ((rc = check_table(st, t)) != 0)
		return rc;
	if (fn == NULL)
		return PCAT_EINVAL;
	pos.pno = t->first_data;
	pos.slot = 0;
	for (;;) {
		rc = settle(st, t, &pos);
		if (rc != 0)
			return rc;
		if (pos.page == NULL)
			return 0;
		rc = visit(st, pos.page, fn, page_record(t, pos.page, pos.slot), arg);
		if (rc != PCAT_NEXT)
			return rc < 0 ? rc : 0;
		pos.slot++;
	}
}

int pcat_range(pcat *st, const pcat_table *t, const void *key, size_t prefix, pcat_visit fn, void *arg)
{
	uint8_t ekey[PCAT_MAX_KEY];
	struct position pos;
	size_t len;
	int rc;

	if ((rc = check_table(st, t)) != 0)
		return rc;
	if (key == NULL || fn == NULL || prefix == 0 || prefix > t->key_size)
		return PCAT_EINVAL;
	len = pcat__encode_key(t, key, prefix, ekey);
	if (len != prefix)
		return PCAT_EINVAL;
	rc = seek(st, t, ekey, len, &pos);
	if (rc != 0 || pos.page == NULL)
		return rc;
	for (;;) {
		const uint8_t *r;

		rc = settle(st, t, &pos);
		if (rc != 0)
			return rc;
		if (pos.page == NULL)
			return 0;
		r = page_record(t, pos.page, pos.slot);
		if (pcat__key_cmp(t, r, ekey, len) != 0)
			return 0;
		rc = visit(st, pos.page, fn, r, arg);
		if (rc != PCAT_NEXT)
			return rc < 0 ? rc : 0;
		pos.slot++;
	}
}
