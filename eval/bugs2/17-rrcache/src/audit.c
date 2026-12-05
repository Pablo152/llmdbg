#include "audit.h"
#include "rdata.h"
#include "util.h"

#include <stdarg.h>
#include <stdlib.h>
#include <string.h>

struct audit {
	struct cache *c;
	FILE *out;
	unsigned long problems;
	size_t nodes, names, sets, recs, negs;
	unsigned long long bytes;
	unsigned long site_sets, site_names;
};

static void problem(struct audit *a, const char *fmt, ...)
{
	va_list ap;

	a->problems++;
	if (a->problems > AUDIT_MAX_REPORT)
		return;
	fputs("audit: ", a->out);
	va_start(ap, fmt);
	vfprintf(a->out, fmt, ap);
	va_end(ap);
	fputc('\n', a->out);
}

static const char *set_label(const struct rrset *rs, char *buf, size_t n)
{
	char name[DNAME_TEXTMAX];

	node_text(rs->owner, name, sizeof name);
	snprintf(buf, n, "%s/%s", name, rs->type->name);
	return buf;
}

static int has_kid(const struct node *p, const struct node *k)
{
	for (const struct node *x = p->kids; x != NULL; x = x->next)
		if (x == k)
			return 1;
	return 0;
}

static void check_records(struct audit *a, const struct rrset *rs, const char *label)
{
	const struct rrtype_info *ti = rs->type;
	unsigned n = 0;

	for (const struct rr *r = rs->rrs; r != NULL; r = r->next) {
		struct dname t;
		int want = (ti->flags & RRF_TARGET) && rdata_target(ti, r->data, r->len, &t) == 0 &&
			   !dname_is_root(&t);
		n++;
		if (!want) {
			if (r->target != NULL)
				problem(a, "%s: record without a target name is linked to one", label);
			continue;
		}
		if (r->target == NULL) {
			problem(a, "%s: record target is not linked", label);
			continue;
		}
	}
	if (n != rs->nrr)
		problem(a, "%s: %u records, set says %u", label, n, (unsigned)rs->nrr);
	a->recs += n;
}

static void check_sets(struct audit *a, struct node *nd)
{
	struct cache *c = a->c;
	char label[DNAME_TEXTMAX + 16];
	int cname = 0, other = 0;

	for (const struct rrset *rs = nd->sets; rs != NULL; rs = rs->next) {
		set_label(rs, label, sizeof label);
		if (rs->owner != nd)
			problem(a, "%s: set hangs off the wrong node", label);
		for (const struct rrset *o = rs->next; o != NULL; o = o->next)
			if (o->type == rs->type)
				problem(a, "%s: two sets of the same type", label);
		if (rs->type->code == RRT_CNAME)
			cname = 1;
		else if (rs->type->code != 46 && rs->type->code != 47)
			other = 1;
		if (rs->rank < RANK_GLUE || rs->rank > RANK_AUTH)
			problem(a, "%s: bad rank %u", label, (unsigned)rs->rank);
		uint32_t cost = rrset_cost(rs->rrs);
		if (rs->bytes != cost)
			problem(a, "%s: accounted %u bytes, records take %u", label, rs->bytes, cost);
		if (rs->w.expire != rs->stored + rs->ttl)
			problem(a, "%s: expires at %u, stored at %u with TTL %u", label, rs->w.expire,
				rs->stored, rs->ttl);
		if (rs->w.link.next == NULL || !wheel_placed(&c->wheel, &rs->w))
			problem(a, "%s: not on the expiry wheel where it belongs", label);
		if (rs->lru.next == NULL)
			problem(a, "%s: not on the LRU list", label);
		check_records(a, rs, label);
		a->sets++;
		a->bytes += rs->bytes;
	}
	if (cname && other) {
		char name[DNAME_TEXTMAX];
		problem(a, "%s: CNAME and other data at one name", node_text(nd, name, sizeof name));
	}
}

static void check_node(struct node *nd, void *arg)
{
	struct audit *a = arg;
	struct cache *c = a->c;
	struct dname d;
	char name[DNAME_TEXTMAX];

	node_dname(nd, &d);
	node_text(nd, name, sizeof name);
	a->nodes++;
	a->names++;
	if (nd->hash != dname_hash(nd->name, nd->namelen))
		problem(a, "%s: hash does not match the name", name);
	if (tree_find(&c->tree, &d) != nd)
		problem(a, "%s: lookup by name finds a different node", name);
	if (nd != c->tree.root) {
		if (nd->parent == NULL || !has_kid(nd->parent, nd))
			problem(a, "%s: not among its parent's children", name);
		else if (nd->parent->nlabels + 1 != nd->nlabels)
			problem(a, "%s: parent is not one label shorter", name);
		if (node_unused(&c->tree, nd))
			problem(a, "%s: kept although unused", name);
	}
	unsigned kids = 0;
	for (const struct node *k = nd->kids; k != NULL; k = k->next) {
		kids++;
		if (k->parent != nd)
			problem(a, "%s: child with a different parent", name);
	}
	if (kids != nd->nkids)
		problem(a, "%s: %u children, node says %u", name, kids, nd->nkids);
	check_sets(a, nd);
	for (const struct negent *ne = nd->negs; ne != NULL; ne = ne->next) {
		if (ne->node != nd)
			problem(a, "%s: negative entry on the wrong node", name);
		if (ne->w.link.next == NULL || !wheel_placed(&c->wheel, &ne->w))
			problem(a, "%s: negative entry not on the expiry wheel", name);
		a->negs++;
		a->bytes += negent_cost();
	}
	a->site_names++;
}

static void check_lru(struct audit *a)
{
	struct cache *c = a->c;
	size_t n = 0;

	for (const struct dlink *l = c->lru.next; l != &c->lru; l = l->next) {
		const struct rrset *rs = container_of(l, struct rrset, lru);
		struct dname d;
		if (++n > a->sets + 1) {
			problem(a, "LRU list is longer than the number of cached sets");
			return;
		}
		node_dname(rs->owner, &d);
		if (tree_find(&c->tree, &d) != rs->owner)
			problem(a, "LRU list holds a set whose owner is not in the tree");
	}
	if (n != a->sets)
		problem(a, "LRU list has %zu sets, the tree %zu", n, a->sets);
}

static void check_totals(struct audit *a)
{
	struct cache *c = a->c;
	char b1[32], b2[32];
	size_t nsites;
	struct site **sites = sites_list(&c->sites, &nsites);
	unsigned long ssets = 0, snames = 0;

	for (size_t i = 0; i < nsites; i++) {
		ssets += sites[i]->sets;
		snames += sites[i]->names;
	}
	free(sites);
	if (c->used != a->bytes)
		problem(a, "cache accounts %s bytes, sets and negative entries hold %s",
			fmt_count(b1, sizeof b1, c->used), fmt_count(b2, sizeof b2, a->bytes));
	if (c->nsets != a->sets || c->nrecs != a->recs || c->nnegs != a->negs)
		problem(a, "counters say %zu sets / %zu records / %zu negative, found %zu / %zu / %zu",
			c->nsets, c->nrecs, c->nnegs, a->sets, a->recs, a->negs);
	if (c->tree.count != a->nodes)
		problem(a, "tree counts %zu names, found %zu", c->tree.count, a->nodes);
	if (c->wheel.count != a->sets + a->negs)
		problem(a, "expiry wheel holds %zu entries, cache %zu", c->wheel.count,
			a->sets + a->negs);
	if (ssets != a->sets || snames != a->nodes)
		problem(a, "site totals say %lu sets / %lu names, found %zu / %zu", ssets, snames,
			a->sets, a->nodes);
	size_t blocks = a->names + a->sets + a->recs + a->negs;
	if (mpool_live(&c->mem) != blocks || c->nodes.live != a->nodes)
		problem(a, "allocator has %zu blocks and %zu nodes live, the cache uses %zu and %zu",
			mpool_live(&c->mem), c->nodes.live, blocks, a->nodes);
}

unsigned long cache_audit(struct cache *c, FILE *out)
{
	struct audit a;

	memset(&a, 0, sizeof a);
	a.c = c;
	a.out = out;
	tree_foreach(&c->tree, check_node, &a);
	check_lru(&a);
	check_totals(&a);
	if (a.problems > AUDIT_MAX_REPORT)
		fprintf(out, "audit: ... %lu more\n", a.problems - AUDIT_MAX_REPORT);
	if (a.problems == 0)
		fprintf(out, "audit: ok\n");
	else
		fprintf(out, "audit: %lu problem%s\n", a.problems, a.problems == 1 ? "" : "s");
	return a.problems;
}
