/* The record list of an RRset. */
#include "cache.h"
#include "rdtypes.h"
#include "util.h"

#include <string.h>

size_t rr_alloc_size(uint16_t len)
{
	return sizeof(struct rr) + len;
}

struct rr *rr_new(struct cache *c, const struct rrtype_info *ti, const struct rdata *rd)
{
	struct rr *r = mpool_alloc(&c->mem, rr_alloc_size(rd->len));

	r->len = rd->len;
	r->pref = (uint16_t)rdata_pref(ti, rd->data, rd->len);
	memcpy(r->data, rd->data, rd->len);
	return r;
}

int rr_list_has(const struct rrset *rs, const uint8_t *data, uint16_t len)
{
	for (const struct rr *r = rs->rrs; r != NULL; r = r->next)
		if (rdata_equal(r->data, r->len, data, len))
			return 1;
	return 0;
}

/* Append r and let its type link it. */
void rr_list_add(struct cache *c, struct rrset *rs, struct rr *r)
{
	const struct rdops *ops = rdops_for(rs->type);
	struct rr **pp = &rs->rrs;

	while (*pp != NULL)
		pp = &(*pp)->next;
	r->next = NULL;
	*pp = r;
	rs->nrr++;
	c->nrecs++;
	if (ops->link != NULL)
		ops->link(c, rs, r);
}

/* Empty the record list, letting each record's type release what it holds. */
void rr_list_free(struct cache *c, struct rrset *rs)
{
	const struct rdops *ops = rdops_for(rs->type);
	struct rr *r;

	while ((r = rs->rrs) != NULL) {
		if (ops->release != NULL)
			ops->release(c, rs, r);
		rs->rrs = r->next;
		rs->nrr--;
		c->nrecs--;
		mpool_free(&c->mem, r, rr_alloc_size(r->len));
	}
}

void rr_list_additional(struct cache *c, const struct rrset *rs)
{
	const struct rdops *ops = rdops_for(rs->type);

	if (ops->additional == NULL)
		return;
	for (const struct rr *r = rs->rrs; r != NULL; r = r->next)
		ops->additional(c, rs, r);
}
