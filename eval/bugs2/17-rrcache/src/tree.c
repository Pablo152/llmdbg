#include "tree.h"
#include "util.h"

#include <stdlib.h>
#include <string.h>

#define TREE_INITIAL_BUCKETS 1024

static size_t bucket_of(const struct tree *t, uint32_t h)
{
	return h & (t->nbuckets - 1);
}

static void hash_insert(struct tree *t, struct node *n)
{
	size_t b = bucket_of(t, n->hash);

	n->hnext = t->buckets[b];
	t->buckets[b] = n;
}

static void hash_remove(struct tree *t, struct node *n)
{
	struct node **pp = &t->buckets[bucket_of(t, n->hash)];

	while (*pp != NULL && *pp != n)
		pp = &(*pp)->hnext;
	if (*pp == NULL)
		die("name tree: node missing from its hash chain");
	*pp = n->hnext;
	n->hnext = NULL;
}

static void hash_grow(struct tree *t)
{
	size_t old = t->nbuckets;
	struct node **ob = t->buckets;

	t->nbuckets = old * 2;
	t->buckets = xcalloc(t->nbuckets, sizeof *t->buckets);
	for (size_t i = 0; i < old; i++) {
		struct node *n = ob[i];
		while (n != NULL) {
			struct node *next = n->hnext;
			hash_insert(t, n);
			n = next;
		}
	}
	free(ob);
}

static struct node *node_new(struct tree *t, struct node *parent, const struct dname *d,
			     uint32_t h)
{
	struct node *n = pool_alloc(t->nodes);

	n->name = mpool_alloc(t->mem, d->len);
	memcpy(n->name, d->wire, d->len);
	n->namelen = d->len;
	n->nlabels = d->nlabels;
	n->hash = h;
	n->parent = parent;
	if (parent != NULL) {
		n->next = parent->kids;
		if (parent->kids != NULL)
			parent->kids->prev = n;
		parent->kids = n;
		parent->nkids++;
	}
	n->site = (parent == NULL) ? t->sites->other : site_for(t->sites, d);
	n->site->names++;
	if (t->count + 1 > t->nbuckets)
		hash_grow(t);
	hash_insert(t, n);
	t->count++;
	t->created++;
	return n;
}

void tree_init(struct tree *t, struct pool *nodes, struct mpool *mem, struct sites *sites)
{
	struct dname root;

	memset(t, 0, sizeof *t);
	t->nodes = nodes;
	t->mem = mem;
	t->sites = sites;
	t->nbuckets = TREE_INITIAL_BUCKETS;
	t->buckets = xcalloc(t->nbuckets, sizeof *t->buckets);
	dname_root(&root);
	t->root = node_new(t, NULL, &root, dname_hash(root.wire, root.len));
}

void tree_destroy(struct tree *t)
{
	free(t->buckets);
	t->buckets = NULL;
	t->nbuckets = 0;
	t->count = 0;
	t->root = NULL;
}

struct node *tree_find(const struct tree *t, const struct dname *d)
{
	uint32_t h = dname_hash(d->wire, d->len);

	for (struct node *n = t->buckets[bucket_of(t, h)]; n != NULL; n = n->hnext)
		if (n->hash == h && n->namelen == d->len && memcmp(n->name, d->wire, d->len) == 0)
			return n;
	return NULL;
}

struct node *tree_get(struct tree *t, const struct dname *d)
{
	struct node *n = tree_find(t, d);

	if (n != NULL)
		return n;
	struct dname pd;
	dname_parent(&pd, d);
	struct node *parent = tree_get(t, &pd);
	return node_new(t, parent, d, dname_hash(d->wire, d->len));
}

struct node *tree_closest(const struct tree *t, const struct dname *d)
{
	struct dname cur = *d;

	for (;;) {
		struct node *n = tree_find(t, &cur);
		if (n != NULL)
			return n;
		if (dname_is_root(&cur))
			return t->root;
		dname_parent(&cur, &cur);
	}
}

void node_hold(struct node *n)
{
	n->refs++;
}

void node_release(struct tree *t, struct node *n)
{
	n->refs--;
	if (n->refs == 0)
		tree_trim(t, n);
}

void nref_set(struct tree *t, struct nref *r, struct node *n)
{
	struct node *old = r->node;

	if (n == old)
		return;
	if (n != NULL)
		node_hold(n);
	r->node = n;
	if (old != NULL)
		node_release(t, old);
}

void nref_clear(struct tree *t, struct nref *r)
{
	nref_set(t, r, NULL);
}

int node_unused(const struct tree *t, const struct node *n)
{
	return n != t->root && n->sets == NULL && n->negs == NULL && n->kids == NULL &&
	       n->refs == 0;
}

static void node_remove(struct tree *t, struct node *n)
{
	struct node *p = n->parent;

	hash_remove(t, n);
	if (n->prev != NULL)
		n->prev->next = n->next;
	else
		p->kids = n->next;
	if (n->next != NULL)
		n->next->prev = n->prev;
	p->nkids--;
	n->site->names--;
	mpool_free(t->mem, n->name, n->namelen);
	t->count--;
	t->removed++;
	pool_free(t->nodes, n);
}

void tree_trim(struct tree *t, struct node *n)
{
	while (n != NULL && node_unused(t, n)) {
		struct node *parent = n->parent;
		node_remove(t, n);
		n = parent;
	}
}

void node_dname(const struct node *n, struct dname *d)
{
	memcpy(d->wire, n->name, n->namelen);
	d->len = n->namelen;
	d->nlabels = n->nlabels;
}

const char *node_text(const struct node *n, char *buf, size_t len)
{
	dname_to_text(buf, len, n->name);
	return buf;
}

void tree_foreach(const struct tree *t, void (*fn)(struct node *, void *), void *arg)
{
	for (size_t i = 0; i < t->nbuckets; i++)
		for (struct node *n = t->buckets[i]; n != NULL; n = n->hnext)
			fn(n, arg);
}

struct dname *tree_subtree_names(const struct node *top, size_t *count)
{
	size_t cap = 16, n = 0, sp = 0, scap = 16;
	struct dname *v = xmalloc(cap * sizeof *v);
	const struct node **stack = xmalloc(scap * sizeof *stack);

	stack[sp++] = top;
	while (sp > 0) {
		const struct node *cur = stack[--sp];
		if (n == cap) {
			cap *= 2;
			v = xrealloc(v, cap * sizeof *v);
		}
		node_dname(cur, &v[n++]);
		for (const struct node *k = cur->kids; k != NULL; k = k->next) {
			if (sp == scap) {
				scap *= 2;
				stack = xrealloc(stack, scap * sizeof *stack);
			}
			stack[sp++] = k;
		}
	}
	free(stack);
	*count = n;
	return v;
}
