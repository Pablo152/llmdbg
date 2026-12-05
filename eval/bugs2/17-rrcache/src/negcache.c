/* Negative cache entries: NXDOMAIN for a whole name (and, per RFC 8020,
 * everything below it) and NODATA for one type at a name. */
#include "cache.h"
#include "util.h"

uint32_t negent_cost(void)
{
	return (uint32_t)mpool_class_size(sizeof(struct negent));
}

struct negent *neg_find(const struct node *n, uint16_t type, int kind)
{
	for (struct negent *ne = n->negs; ne != NULL; ne = ne->next)
		if (ne->kind == kind && (kind == NEG_NXDOMAIN || ne->type == type))
			return ne;
	return NULL;
}

struct negent *neg_nxdomain_cover(const struct cache *c, const struct dname *name)
{
	for (const struct node *n = tree_closest(&c->tree, name); n != NULL; n = n->parent) {
		struct negent *ne = neg_find(n, 0, NEG_NXDOMAIN);
		if (ne != NULL)
			return ne;
	}
	return NULL;
}

struct negent *neg_add(struct cache *c, struct node *n, uint16_t type, int kind, uint32_t ttl,
		       struct node *apex)
{
	struct negent *ne = mpool_alloc(&c->mem, sizeof *ne);

	ne->node = n;
	ne->type = kind == NEG_NXDOMAIN ? 0 : type;
	ne->kind = (uint8_t)kind;
	ne->w.kind = WK_NEG;
	ne->w.expire = c->now + ttl;
	ne->next = n->negs;
	n->negs = ne;
	nref_set(&c->tree, &ne->apex, apex);
	wheel_add(&c->wheel, &ne->w);
	c->used += negent_cost();
	c->nnegs++;
	if (c->used > c->st.peak_used)
		c->st.peak_used = c->used;
	return ne;
}

/* Unlink and free one entry.  The node is not trimmed here. */
void neg_drop(struct cache *c, struct negent *ne)
{
	struct negent **pp = &ne->node->negs;

	nref_clear(&c->tree, &ne->apex);

	while (*pp != NULL && *pp != ne)
		pp = &(*pp)->next;
	if (*pp == NULL)
		die("negative entry missing from its node");
	*pp = ne->next;
	if (ne->w.link.next != NULL)
		wheel_del(&c->wheel, &ne->w);
	c->used -= negent_cost();
	c->nnegs--;
	mpool_free(&c->mem, ne, sizeof *ne);
}

void neg_drop_all(struct cache *c, struct node *n)
{
	while (n->negs != NULL)
		neg_drop(c, n->negs);
}
