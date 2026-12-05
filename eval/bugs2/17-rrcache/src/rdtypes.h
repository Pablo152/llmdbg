/* Per-type record behaviour, looked up from the RR type's flags. */
#ifndef RRC_RDTYPES_H
#define RRC_RDTYPES_H

#include "rrtype.h"

struct cache;
struct rrset;
struct rr;

struct rdops {
	const char *name;
	/* Called once a record has been added to its set. */
	void (*link)(struct cache *c, struct rrset *rs, struct rr *r);
	/* Called for each record of a set that is being emptied, before the
	 * record is freed. */
	void (*release)(struct cache *c, struct rrset *rs, struct rr *r);
	/* Additional-section processing when the set answers a query. */
	void (*additional)(struct cache *c, const struct rrset *rs, const struct rr *r);
};

const struct rdops *rdops_for(const struct rrtype_info *ti);

#endif
