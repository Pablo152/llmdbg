/*
 * Searching the static B+-tree index of a table.
 */
#include "pcat_int.h"

/*
 * Index entries hold the first key below their child.  Returns the last
 * entry whose key is less than the search key (or entry 0), so that a
 * run of equal key prefixes spanning several children is entered at its
 * start.
 */
static unsigned search_entries(const struct pcat_table *t, const uint8_t *page, const uint8_t *ekey,
                               size_t len)
{
	unsigned count = page_header(page)->count;
	unsigned lo = 0, hi = count;

	/* invariant: every entry before lo has key < ekey, every entry at or after hi has key >= ekey */
	while (lo < hi) {
		unsigned mid = lo + (hi - lo) / 2;

		if (memcmp(index_key(t, page, mid), ekey, len) < 0)
			lo = mid + 1;
		else
			hi = mid;
	}
	return lo > 0 ? lo - 1 : 0;
}

/*
 * Finds the data page where a search for the encoded key (or key prefix)
 * should start.
 */
int pcat__descend(struct pcat *st, const struct pcat_table *t, const uint8_t *ekey, size_t len,
                  uint32_t *data_page)
{
	uint32_t pno = t->index_root;

	if (t->index_depth == 0) {
		*data_page = t->first_data;
		return 0;
	}
	for (unsigned depth = 0; depth < t->index_depth; depth++) {
		const uint8_t *page;
		const struct page_hdr *h;
		unsigned level = t->index_depth - 1 - depth;
		unsigned e;
		int rc;

		rc = pcat__fetch(st, pno, PT_INDEX, t->id, &page);
		if (rc != 0)
			return rc;
		h = page_header(page);
		if (h->level != level || h->count == 0)
			return PCAT_ECORRUPT;
		e = search_entries(t, page, ekey, len);
		pno = index_child(t, page, e);
	}
	if (pno < t->first_data || pno - t->first_data >= t->data_pages)
		return PCAT_ECORRUPT;
	*data_page = pno;
	return 0;
}

/*
 * First slot of a cached data page whose key is not less than the encoded
 * key; the record count if there is none.
 */
unsigned pcat__lower_bound(const struct pcat_table *t, const uint8_t *page, const uint8_t *ekey,
                           size_t len)
{
	unsigned lo = 0, hi = page_header(page)->count;

	while (lo < hi) {
		unsigned mid = lo + (hi - lo) / 2;

		if (pcat__key_cmp(t, page_record(t, page, mid), ekey, len) < 0)
			lo = mid + 1;
		else
			hi = mid;
	}
	return lo;
}
