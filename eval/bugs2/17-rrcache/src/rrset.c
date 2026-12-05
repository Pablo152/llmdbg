/* Building RRsets from answers, and freeing them. */
#include "cache.h"
#include "rdata.h"
#include "util.h"

#include <string.h>

uint32_t rrset_cost(const struct rr *head)
{
	size_t n = mpool_class_size(sizeof(struct rrset));

	for (const struct rr *r = head; r != NULL; r = r->next)
		n += mpool_class_size(rr_alloc_size(r->len));
	return (uint32_t)n;
}

static int name_is(const struct node *n, const struct dname *d)
{
	return n->namelen == d->len && memcmp(n->name, d->wire, d->len) == 0;
}

/* Would caching "owner CNAME target" close a loop of cached CNAMEs? */
static int cname_loops(const struct node *target, const struct dname *owner)
{
	const struct node *n = target;

	for (int i = 0; i < CNAME_MAX_CHAIN && n != NULL; i++) {
		if (name_is(n, owner))
			return 1;
		const struct rrset *cn = node_rrset(n, RRT_CNAME);
		if (cn == NULL)
			return 0;
		n = cn->rrs->target;
	}
	return 0;
}

/* Build an unlinked set from an answer.  Duplicate rdata is dropped (an
 * RRset is a set).  The records are linked to their targets as they are
 * added, so the set can wait for its owner while the cache makes room. */
struct rrset *rrset_stage(struct cache *c, const struct answer *a)
{
	struct rrset *rs = mpool_alloc(&c->mem, sizeof *rs);

	rs->type = a->type;
	rs->ttl = a->ttl;
	rs->rank = a->rank;
	rs->w.kind = WK_RRSET;
	for (unsigned i = 0; i < a->nrd; i++) {
		const struct rdata *rd = &a->rd[i];
		if (rr_list_has(rs, rd->data, rd->len))
			continue;
		rr_list_add(c, rs, rr_new(c, a->type, rd));
	}
	rs->bytes = rrset_cost(rs->rrs);
	if (a->type->code == RRT_CNAME && rs->rrs->target != NULL &&
	    cname_loops(rs->rrs->target, &a->owner)) {
		rrset_discard(c, rs);
		return NULL;
	}
	return rs;
}

void rrset_free(struct cache *c, struct rrset *rs)
{
	if (rs->rrs != NULL)
		die("rrset freed with records attached");
	mpool_free(&c->mem, rs, sizeof *rs);
}

/* Throw away a set that never made it into the cache. */
void rrset_discard(struct cache *c, struct rrset *rs)
{
	rr_list_free(c, rs);
	rrset_free(c, rs);
}
