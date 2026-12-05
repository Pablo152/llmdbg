/* Answering client queries from the cache. */
#include "cache.h"
#include "util.h"

struct rrset *node_rrset(const struct node *n, uint16_t type)
{
	for (struct rrset *rs = n->sets; rs != NULL; rs = rs->next)
		if (rs->type->code == type)
			return rs;
	return NULL;
}

static void touch(struct cache *c, struct rrset *rs)
{
	dlist_move_front(&c->lru, &rs->lru);
	rs->hits++;
}

/* Keep each site's most queried cached name for the report. */
static void count_hit(struct cache *c, struct node *n)
{
	struct site *s = n->site;

	n->hits++;
	if (s->hot.node == n || n->hits > s->hot_hits) {
		nref_set(&c->tree, &s->hot, n);
		s->hot_hits = n->hits;
	}
}

static enum qresult account(struct cache *c, struct type_stats *ts, struct site *site,
			    enum qresult r)
{
	switch (r) {
	case QR_HIT:
		c->st.hits++;
		ts->hits++;
		site->hits++;
		break;
	case QR_CNAME_HIT:
		c->st.hits++;
		c->st.cname_hits++;
		ts->hits++;
		site->hits++;
		break;
	case QR_NEG_HIT:
		c->st.neg_hits++;
		ts->neg_hits++;
		site->hits++;
		break;
	case QR_MISS:
		c->st.misses++;
		ts->misses++;
		break;
	}
	return r;
}

enum qresult cache_query(struct cache *c, const struct dname *name,
			 const struct rrtype_info *type, const struct rrset **served)
{
	struct type_stats *ts = &c->st.type[type->slot];
	struct site *site = site_for(&c->sites, name);
	struct negent *ne;
	struct node *n, *qnode;

	*served = NULL;
	c->st.queries++;
	ts->queries++;
	site->queries++;

	/* RFC 8020: an NXDOMAIN at the name or above it answers for everything below */
	ne = neg_nxdomain_cover(c, name);
	if (ne != NULL) {
		ne->hits++;
		return account(c, ts, site, QR_NEG_HIT);
	}
	qnode = n = tree_find(&c->tree, name);
	if (n == NULL)
		return account(c, ts, site, QR_MISS);

	for (int hops = 0;; hops++) {
		struct rrset *rs = node_rrset(n, type->code);
		if (rs != NULL) {
			touch(c, rs);
			rr_list_additional(c, rs);
			count_hit(c, qnode);
			*served = rs;
			return account(c, ts, site, hops > 0 ? QR_CNAME_HIT : QR_HIT);
		}
		ne = neg_find(n, type->code, NEG_NODATA);
		if (ne != NULL) {
			ne->hits++;
			return account(c, ts, site, QR_NEG_HIT);
		}
		if (type->code == RRT_CNAME)
			break;
		struct rrset *cn = node_rrset(n, RRT_CNAME);
		if (cn == NULL || cn->rrs == NULL || cn->rrs->target == NULL)
			break;
		if (hops == CNAME_MAX_CHAIN) {
			c->st.chain_too_long++;
			break;
		}
		touch(c, cn);
		n = cn->rrs->target;
		ne = neg_find(n, 0, NEG_NXDOMAIN);
		if (ne != NULL) {
			ne->hits++;
			return account(c, ts, site, QR_NEG_HIT);
		}
	}
	return account(c, ts, site, QR_MISS);
}
