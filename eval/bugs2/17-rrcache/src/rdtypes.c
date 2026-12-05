/* Record types whose rdata names another host (NS, CNAME, MX, SRV, HTTPS,
 * ...) link the record to that host's node, so that CNAME chains and
 * additional-section processing can follow rr->target instead of looking
 * the name up again.  A set holds one reference on each distinct target
 * node, however many of its records name it (MX, SRV and HTTPS sets often
 * repeat a host with different priorities, ports or parameters). */
#include "rdtypes.h"
#include "cache.h"
#include "rdata.h"

static int first_naming(const struct rrset *rs, const struct rr *r)
{
	for (const struct rr *p = rs->rrs; p != NULL && p != r; p = p->next)
		if (p->target == r->target)
			return 0;
	return 1;
}

static void target_link(struct cache *c, struct rrset *rs, struct rr *r)
{
	struct dname t;

	if (rdata_target(rs->type, r->data, r->len, &t) < 0 || dname_is_root(&t))
		return;
	r->target = tree_get(&c->tree, &t);
	if (first_naming(rs, r))
		node_hold(r->target);
}

static void target_release(struct cache *c, struct rrset *rs, struct rr *r)
{
	if (r->target != NULL && first_naming(rs, r))
		node_release(&c->tree, r->target);
}

static void host_additional(struct cache *c, const struct rrset *rs, const struct rr *r)
{
	if (r->target == NULL || !first_naming(rs, r))
		return;
	c->st.addl_wanted++;
	if (node_rrset(r->target, RRT_A) != NULL || node_rrset(r->target, RRT_AAAA) != NULL)
		c->st.addl_found++;
}

static const struct rdops plain_ops = { "plain", NULL, NULL, NULL };
static const struct rdops alias_ops = { "alias", target_link, target_release, NULL };
static const struct rdops host_ops = { "host", target_link, target_release, host_additional };

const struct rdops *rdops_for(const struct rrtype_info *ti)
{
	if (ti->flags & RRF_ADDL)
		return &host_ops;
	if (ti->flags & RRF_TARGET)
		return &alias_ops;
	return &plain_ops;
}
