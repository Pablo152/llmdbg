/* The name tree: one node per cached owner name and per name that cached
 * records point to, plus every ancestor of those names up to the root.
 * Nodes are found through a hash table on the canonical wire name.
 *
 * A node stays allocated while it holds data (rrsets or negative entries),
 * has children, or is referenced.  References are taken with node_hold()
 * by anything that keeps a node pointer outside the tree itself: cached
 * records naming the node as their target (so that lookups can follow
 * rr->target directly), negative entries naming their zone apex, the
 * per-site statistics.  tree_trim() releases a node that no longer
 * satisfies any of those conditions, and then its parent if that became
 * unused as well. */
#ifndef RRC_TREE_H
#define RRC_TREE_H

#include <stddef.h>
#include <stdint.h>

#include "dname.h"
#include "nref.h"
#include "pool.h"
#include "sites.h"

struct rrset;
struct negent;

struct node {
	struct node *hnext;          /* hash chain */
	struct node *parent;
	struct node *kids;           /* first child */
	struct node *prev, *next;    /* siblings */
	struct rrset *sets;          /* cached rrsets, at most one per type */
	struct negent *negs;         /* negative entries */
	struct site *site;
	uint8_t *name;               /* canonical wire form */
	uint32_t hash;
	uint32_t refs;
	uint32_t nkids;
	uint32_t hits;               /* queries answered at this name */
	uint8_t namelen;
	uint8_t nlabels;
	uint16_t flags;
};

struct tree {
	struct node **buckets;
	size_t nbuckets;
	size_t count;                /* nodes in the table, root included */
	struct node *root;
	struct pool *nodes;
	struct mpool *mem;           /* names */
	struct sites *sites;
	unsigned long created;
	unsigned long removed;
};

void tree_init(struct tree *t, struct pool *nodes, struct mpool *mem, struct sites *sites);
void tree_destroy(struct tree *t);

struct node *tree_find(const struct tree *t, const struct dname *d);
struct node *tree_get(struct tree *t, const struct dname *d);
struct node *tree_closest(const struct tree *t, const struct dname *d);

void node_hold(struct node *n);
void node_release(struct tree *t, struct node *n);
void tree_trim(struct tree *t, struct node *n);
int node_unused(const struct tree *t, const struct node *n);

void nref_set(struct tree *t, struct nref *r, struct node *n);
void nref_clear(struct tree *t, struct nref *r);

void node_dname(const struct node *n, struct dname *d);
const char *node_text(const struct node *n, char *buf, size_t len);

/* Calls fn for every node in hash-table order. fn must not add or remove nodes. */
void tree_foreach(const struct tree *t, void (*fn)(struct node *, void *), void *arg);

/* The names of n and all its descendants, parents before children.
 * Returns a malloc'd array; *count receives the length. */
struct dname *tree_subtree_names(const struct node *n, size_t *count);

#endif
