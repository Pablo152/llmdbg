/* The resolver cache model.
 *
 * Positive data is kept as RRsets hanging off name-tree nodes, at most one
 * set per (name, type).  Every set is on the LRU list (most recently used
 * first) and on the expiry wheel.  Negative answers are kept as negative
 * entries on their node, on the wheel only.  All cache objects (nodes,
 * names, sets, records, negative entries) come from one size-class
 * allocator, c->mem.
 *
 * Memory accounting: c->used is the sum of rrset and negative-entry costs
 * (object sizes rounded to their size classes).  Before new data is linked
 * the cache evicts least recently used sets until it fits c->budget. */
#ifndef RRC_CACHE_H
#define RRC_CACHE_H

#include <stddef.h>
#include <stdint.h>

#include "list.h"
#include "pool.h"
#include "rrtype.h"
#include "sites.h"
#include "stats.h"
#include "capture.h"
#include "tree.h"
#include "wheel.h"

struct rr {
	struct rr *next;
	struct node *target;          /* linked target name (RRF_TARGET types) */
	uint16_t len;
	uint16_t pref;
	uint8_t data[];
};

struct rrset {
	struct rrset *next;           /* next set at the same owner */
	struct node *owner;
	struct dlink lru;
	struct wentry w;
	struct rr *rrs;
	const struct rrtype_info *type;
	uint32_t ttl;
	uint32_t bytes;               /* accounted cost */
	uint32_t stored;              /* clock (s) when stored */
	uint32_t hits;
	uint8_t rank;
	uint8_t nrr;
};

struct negent {
	struct negent *next;          /* next entry at the same node */
	struct node *node;
	struct wentry w;
	struct nref apex;             /* zone apex from the SOA of the answer */
	uint16_t type;                /* 0 for NXDOMAIN */
	uint8_t kind;
	uint32_t hits;
};

enum qresult { QR_HIT, QR_CNAME_HIT, QR_NEG_HIT, QR_MISS };

#define CNAME_MAX_CHAIN 8
#define NEG_TTL_MAX 10800
#define POS_TTL_MAX 604800

struct cache {
	struct pool nodes;
	struct mpool mem;
	struct sites sites;
	struct tree tree;
	struct dlink lru;
	struct wheel wheel;
	size_t used;
	size_t budget;
	size_t nsets, nrecs, nnegs;
	uint32_t now;
	struct cache_stats st;
};

void cache_init(struct cache *c, size_t budget, uint32_t start);
void cache_destroy(struct cache *c);
void cache_advance(struct cache *c, uint32_t now);

int cache_store(struct cache *c, const struct answer *a);
int cache_store_negative(struct cache *c, const struct dname *name,
			 const struct rrtype_info *type, uint32_t ttl, int kind,
			 const struct dname *apex);
void cache_flush(struct cache *c, const struct dname *name, int subtree);
void cache_make_room(struct cache *c, size_t need);

/* lookup.c */
enum qresult cache_query(struct cache *c, const struct dname *name,
			 const struct rrtype_info *type, const struct rrset **served);
struct rrset *node_rrset(const struct node *n, uint16_t type);

/* records.c */
size_t rr_alloc_size(uint16_t len);
struct rr *rr_new(struct cache *c, const struct rrtype_info *ti, const struct rdata *rd);
int rr_list_has(const struct rrset *rs, const uint8_t *data, uint16_t len);
void rr_list_add(struct cache *c, struct rrset *rs, struct rr *r);
void rr_list_free(struct cache *c, struct rrset *rs);
void rr_list_additional(struct cache *c, const struct rrset *rs);

/* rrset.c */
uint32_t rrset_cost(const struct rr *head);
struct rrset *rrset_stage(struct cache *c, const struct answer *a);
void rrset_free(struct cache *c, struct rrset *rs);
void rrset_discard(struct cache *c, struct rrset *rs);

/* negcache.c */
uint32_t negent_cost(void);
struct negent *neg_find(const struct node *n, uint16_t type, int kind);
struct negent *neg_nxdomain_cover(const struct cache *c, const struct dname *name);
struct negent *neg_add(struct cache *c, struct node *n, uint16_t type, int kind,
		       uint32_t ttl, struct node *apex);
void neg_drop(struct cache *c, struct negent *ne);
void neg_drop_all(struct cache *c, struct node *n);

#endif
