/*
 * Page cache: a fixed number of page buffers, replaced in CLOCK
 * (second chance) order, and a hash table from page number to buffer.
 */
#include <stdlib.h>

#include "pcat_int.h"

static unsigned bucket_of(const struct cache *c, uint32_t pno)
{
	uint32_t h = pno * 0x9e3779b1u;

	return (h >> 16) & (c->nbuckets - 1);
}

int pcat__cache_init(struct pcat *st, unsigned nframes)
{
	struct cache *c = &st->cache;
	unsigned nb = 1;

	if (nframes < PCAT_MIN_PAGES)
		nframes = PCAT_MIN_PAGES;
	while (nb < nframes * 2)
		nb <<= 1;
	c->frames = calloc(nframes, sizeof *c->frames);
	c->buckets = malloc(nb * sizeof *c->buckets);
	c->arena = malloc((size_t)nframes * st->page_size);
	if (c->frames == NULL || c->buckets == NULL || c->arena == NULL) {
		pcat__cache_free(st);
		return PCAT_ENOMEM;
	}
	c->nframes = nframes;
	c->nbuckets = nb;
	c->hand = 0;
	for (unsigned i = 0; i < nb; i++)
		c->buckets[i] = PCAT_NOFRAME;
	for (unsigned i = 0; i < nframes; i++) {
		c->frames[i].page_no = PCAT_NOPAGE;
		c->frames[i].chain = PCAT_NOFRAME;
		c->frames[i].data = c->arena + (size_t)i * st->page_size;
	}
	st->stats.cache_pages = nframes;
	st->pin_limit = PCAT_DEFAULT_PINS;
	if (st->pin_limit + PCAT_MIN_FREE > nframes)
		st->pin_limit = nframes - PCAT_MIN_FREE;
	st->stats.pin_limit = st->pin_limit;
	return 0;
}

void pcat__cache_free(struct pcat *st)
{
	struct cache *c = &st->cache;

	free(c->frames);
	free(c->buckets);
	free(c->arena);
	c->frames = NULL;
	c->buckets = NULL;
	c->arena = NULL;
	c->nframes = 0;
}

static struct frame *lookup(struct cache *c, uint32_t pno)
{
	for (uint32_t i = c->buckets[bucket_of(c, pno)]; i != PCAT_NOFRAME; i = c->frames[i].chain)
		if (c->frames[i].page_no == pno)
			return &c->frames[i];
	return NULL;
}

static void unlink_frame(struct cache *c, uint32_t idx)
{
	uint32_t *pp = &c->buckets[bucket_of(c, c->frames[idx].page_no)];

	while (*pp != PCAT_NOFRAME) {
		if (*pp == idx) {
			*pp = c->frames[idx].chain;
			break;
		}
		pp = &c->frames[*pp].chain;
	}
	c->frames[idx].chain = PCAT_NOFRAME;
	c->frames[idx].page_no = PCAT_NOPAGE;
	c->frames[idx].used = 0;
}

static void link_frame(struct cache *c, uint32_t idx, uint32_t pno)
{
	unsigned b = bucket_of(c, pno);

	c->frames[idx].page_no = pno;
	c->frames[idx].chain = c->buckets[b];
	c->buckets[b] = idx;
	c->frames[idx].used = 1;
}

/*
 * Chooses the buffer to load the next page into: the first one at or after
 * the hand that is free or has not been referenced since the hand last
 * passed it.  Referenced buffers get their bit cleared on the way; pinned
 * buffers are passed over.
 */
static uint32_t choose_victim(struct cache *c)
{
	for (unsigned steps = 0; steps < 2 * c->nframes + 1; steps++) {
		uint32_t idx = c->hand;
		struct frame *f = &c->frames[idx];

		c->hand = (c->hand + 1) % c->nframes;
		if (f->pins > 0)
			continue;
		if (!f->used || !f->ref)
			return idx;
		f->ref = 0;
	}
	return PCAT_NOFRAME;
}

static int check_kind(const uint8_t *page, int type, unsigned table)
{
	const struct page_hdr *h = page_header(page);

	if (h->type != type || h->table != table)
		return PCAT_ECORRUPT;
	return 0;
}

/*
 * Returns the cached, decoded copy of page `pno`, reading it if necessary.
 * The page must be of the given type and belong to the given table.
 */
int pcat__fetch(struct pcat *st, uint32_t pno, int type, unsigned table, const uint8_t **out)
{
	struct cache *c = &st->cache;
	struct frame *f;
	uint32_t idx;
	int rc;

	st->stats.fetches++;
	f = lookup(c, pno);
	if (f != NULL) {
		st->stats.hits++;
		f->ref = 1;
		*out = f->data;
		return check_kind(f->data, type, table);
	}

	idx = choose_victim(c);
	if (idx == PCAT_NOFRAME)
		return PCAT_EBUSY;
	f = &c->frames[idx];
	if (f->used) {
		unlink_frame(c, idx);
		st->stats.evictions++;
	}
	rc = pcat__read_page(st, pno, st->iobuf);
	if (rc == 0)
		rc = pcat__check_page(st, st->iobuf, pno);
	if (rc != 0)
		return rc;
	pcat__decode_page(st, st->iobuf, f->data);
	link_frame(c, idx, pno);
	f->ref = 1;
	*out = f->data;
	return check_kind(f->data, type, table);
}
