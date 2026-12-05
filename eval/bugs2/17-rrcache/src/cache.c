/* Cache maintenance: storing answers, expiry, eviction and flushes. */
#include "cache.h"
#include "util.h"

#include <stdlib.h>
#include <string.h>

#define RRT_RRSIG 46
#define RRT_NSEC  47

static void fire(struct wentry *e, void *arg);

void cache_init(struct cache *c, size_t budget, uint32_t start)
{
	memset(c, 0, sizeof *c);
	pool_init(&c->nodes, "nodes", sizeof(struct node), 512);
	mpool_init(&c->mem, "cache");
	sites_init(&c->sites);
	tree_init(&c->tree, &c->nodes, &c->mem, &c->sites);
	dlist_init(&c->lru);
	wheel_init(&c->wheel, start);
	c->budget = budget;
	c->now = start;
}

void cache_destroy(struct cache *c)
{
	tree_destroy(&c->tree);
	sites_free(&c->sites);
	mpool_destroy(&c->mem);
	pool_destroy(&c->nodes);
}

/* Put rs on its owner (in place of old, if given), the LRU and the wheel. */
static void set_link(struct cache *c, struct node *owner, struct rrset *rs, struct rrset *old)
{
	if (old != NULL) {
		struct rrset **pp = &owner->sets;
		while (*pp != old)
			pp = &(*pp)->next;
		rs->next = old->next;
		*pp = rs;
		old->next = NULL;
	} else {
		rs->next = owner->sets;
		owner->sets = rs;
	}
	dlist_push_front(&c->lru, &rs->lru);
	wheel_add(&c->wheel, &rs->w);
	c->used += rs->bytes;
	c->nsets++;
	owner->site->sets++;
	owner->site->bytes += rs->bytes;
	if (c->used > c->st.peak_used)
		c->st.peak_used = c->used;
}

static void set_unlink(struct cache *c, struct rrset *rs)
{
	struct rrset **pp = &rs->owner->sets;

	while (*pp != NULL && *pp != rs)
		pp = &(*pp)->next;
	if (*pp != NULL)
		*pp = rs->next;
	rs->next = NULL;
	dlist_del(&rs->lru);
	if (rs->w.link.next != NULL)
		wheel_del(&c->wheel, &rs->w);
	c->used -= rs->bytes;
	c->nsets--;
	rs->owner->site->sets--;
	rs->owner->site->bytes -= rs->bytes;
}

/* Take rs out of the cache and free it.  The owner node stays even if it is
 * now empty; the caller trims it once it no longer needs it. */
static void set_drop(struct cache *c, struct rrset *rs)
{
	rr_list_free(c, rs);
	set_unlink(c, rs);
	rrset_free(c, rs);
}

static void evict_one(struct cache *c)
{
	struct rrset *rs = container_of(dlist_last(&c->lru), struct rrset, lru);
	struct node *owner = rs->owner;

	c->st.evicted++;
	c->st.evicted_bytes += rs->bytes;
	owner->site->evicted++;
	set_drop(c, rs);
	tree_trim(&c->tree, owner);
}

void cache_make_room(struct cache *c, size_t need)
{
	while (c->used + need > c->budget && !dlist_empty(&c->lru))
		evict_one(c);
}

static void fire(struct wentry *e, void *arg)
{
	struct cache *c = arg;

	if (e->kind == WK_RRSET) {
		struct rrset *rs = container_of(e, struct rrset, w);
		struct node *owner = rs->owner;
		c->st.expired++;
		set_drop(c, rs);
		tree_trim(&c->tree, owner);
	} else {
		struct negent *ne = container_of(e, struct negent, w);
		struct node *n = ne->node;
		c->st.neg_expired++;
		neg_drop(c, ne);
		tree_trim(&c->tree, n);
	}
}

void cache_advance(struct cache *c, uint32_t now)
{
	if (now <= c->now)
		return;
	wheel_advance(&c->wheel, now, fire, c);
	c->now = now;
}

static int coexists_with_cname(uint16_t type)
{
	return type == RRT_CNAME || type == RRT_RRSIG || type == RRT_NSEC;
}

/* RFC 2181 10.1: a name with a CNAME has no other data. */
static void resolve_conflicts(struct cache *c, struct node *owner, struct rrset *rs)
{
	if (rs->type->code == RRT_CNAME) {
		struct rrset *o = owner->sets;
		while (o != NULL) {
			struct rrset *next = o->next;
			if (o != rs && !coexists_with_cname(o->type->code)) {
				set_drop(c, o);
				c->st.conflicts++;
			}
			o = next;
		}
		neg_drop_all(c, owner);
	} else if (!coexists_with_cname(rs->type->code)) {
		struct rrset *cn = node_rrset(owner, RRT_CNAME);
		if (cn != NULL) {
			set_drop(c, cn);
			c->st.conflicts++;
		}
	}
}

/* Positive data proves the name and all its ancestors exist. */
static void clear_negatives(struct cache *c, struct node *owner, uint16_t type)
{
	struct negent *ne;

	if ((ne = neg_find(owner, type, NEG_NODATA)) != NULL)
		neg_drop(c, ne);
	for (struct node *n = owner; n != NULL; n = n->parent)
		if ((ne = neg_find(n, 0, NEG_NXDOMAIN)) != NULL)
			neg_drop(c, ne);
}

int cache_store(struct cache *c, const struct answer *a)
{
	struct node *owner;
	struct rrset *old, *rs;
	uint32_t ttl = a->ttl;

	c->st.answers++;
	if (ttl == 0) {
		c->st.ttl0++;
		return 0;
	}
	if (ttl > POS_TTL_MAX) {
		ttl = POS_TTL_MAX;
		c->st.capped++;
	}
	rs = rrset_stage(c, a);
	if (rs == NULL) {
		c->st.rejected++;
		return -1;
	}
	rs->ttl = ttl;
	cache_make_room(c, rs->bytes);

	owner = tree_get(&c->tree, &a->owner);
	old = node_rrset(owner, a->type->code);
	if (old != NULL && old->rank > a->rank) {
		rrset_discard(c, rs);
		c->st.refused++;
		return 0;
	}
	rs->owner = owner;
	rs->stored = c->now;
	rs->w.expire = c->now + ttl;
	set_link(c, owner, rs, old);
	if (old != NULL) {
		set_drop(c, old);
		c->st.replaced++;
	}
	resolve_conflicts(c, owner, rs);
	clear_negatives(c, owner, a->type->code);

	c->st.stored++;
	c->st.type[a->type->slot].stored++;
	c->st.rank_stored[a->rank]++;
	stats_count_ttl(&c->st, ttl);
	owner->site->stored++;
	return 1;
}

int cache_store_negative(struct cache *c, const struct dname *name,
			 const struct rrtype_info *type, uint32_t ttl, int kind,
			 const struct dname *apex)
{
	struct node *n, *an;
	struct negent *old, *ne;
	uint16_t code = kind == NEG_NXDOMAIN ? 0 : type->code;

	c->st.negatives++;
	if (ttl == 0) {
		c->st.ttl0++;
		return 0;
	}
	if (ttl > NEG_TTL_MAX)
		ttl = NEG_TTL_MAX;
	cache_make_room(c, negent_cost());

	n = tree_get(&c->tree, name);
	an = tree_get(&c->tree, apex);
	old = neg_find(n, code, kind);
	ne = neg_add(c, n, code, kind, ttl, an);
	if (old != NULL) {
		neg_drop(c, old);
		c->st.neg_replaced++;
	}
	if (kind == NEG_NXDOMAIN) {
		/* the name is gone: so is everything cached for it */
		while (n->sets != NULL) {
			set_drop(c, n->sets);
			c->st.conflicts++;
		}
		for (struct negent *e = n->negs, *next; e != NULL; e = next) {
			next = e->next;
			if (e != ne)
				neg_drop(c, e);
		}
	} else {
		struct rrset *rs = node_rrset(n, code);
		if (rs != NULL) {
			set_drop(c, rs);
			c->st.conflicts++;
		}
	}
	c->st.neg_stored++;
	n->site->negs++;
	return 1;
}

static void flush_node(struct cache *c, struct node *n)
{
	while (n->sets != NULL) {
		set_drop(c, n->sets);
		c->st.flushed++;
	}
	while (n->negs != NULL) {
		neg_drop(c, n->negs);
		c->st.neg_flushed++;
	}
	tree_trim(&c->tree, n);
}

void cache_flush(struct cache *c, const struct dname *name, int subtree)
{
	struct node *top = tree_find(&c->tree, name);
	struct dname *names;
	size_t count;

	c->st.flush_ops++;
	if (top == NULL)
		return;
	if (subtree) {
		names = tree_subtree_names(top, &count);
	} else {
		names = xmalloc(sizeof *names);
		names[0] = *name;
		count = 1;
	}
	/* deepest names first, so that emptied parents can go as well */
	for (size_t i = count; i-- > 0;) {
		struct node *n = tree_find(&c->tree, &names[i]);
		if (n != NULL)
			flush_node(c, n);
	}
	free(names);
}
