#include "ingest.h"
#include "rdata.h"
#include "util.h"
#include "wire.h"

#include <stdio.h>
#include <string.h>

#define MAX_SETS 16

struct soa_info {
	int present;
	struct dname owner;
	uint32_t ttl;
	uint32_t minimum;
};

static struct answer sets[MAX_SETS];
static uint8_t set_section[MAX_SETS];

static void set_err(char *err, size_t errlen, const char *msg)
{
	if (errlen > 0)
		snprintf(err, errlen, "%s", msg);
}

static unsigned rank_for(unsigned section, uint16_t type, int aa)
{
	switch (section) {
	case SEC_ANSWER:
		return aa ? RANK_AUTH : RANK_ANSWER;
	case SEC_AUTHORITY:
		return type == RRT_NS ? (aa ? RANK_AUTH : RANK_REFERRAL) : RANK_NONE;
	default:
		return (type == RRT_A || type == RRT_AAAA) ? RANK_GLUE : RANK_NONE;
	}
}

/* Group the records of a message into sets.  Returns the number of sets or
 * -1 if the message is malformed. */
static int collect(struct ingest_stats *is, struct wire_msg *m, struct soa_info *soa,
		   char *err, size_t errlen)
{
	struct wire_rr rr;
	int nsets = 0, r;
	int aa = (m->flags & WIRE_AA) != 0;

	soa->present = 0;
	while ((r = wire_next(m, &rr)) == 1) {
		const struct rrtype_info *ti = rrtype_by_code(rr.type);
		if (rr.rclass != CLASS_IN || ti == NULL || (ti->flags & RRF_NOCACHE)) {
			is->ignored++;
			continue;
		}
		if (rr.type == RRT_SOA && rr.section == SEC_AUTHORITY) {
			struct rdata rd;
			if (rdata_decode(&rd, ti, m->buf, m->len, rr.rdoff, rr.rdlen, err, errlen) < 0)
				return -1;
			soa->present = 1;
			soa->owner = rr.owner;
			soa->ttl = rr.ttl;
			soa->minimum = wire_u32(rd.data + rd.len - 4);
			continue;
		}
		unsigned rank = rank_for(rr.section, rr.type, aa);
		if (rank == RANK_NONE) {
			is->ignored++;
			continue;
		}
		int k;
		for (k = 0; k < nsets; k++)
			if (set_section[k] == rr.section && sets[k].type == ti &&
			    dname_equal(&sets[k].owner, &rr.owner))
				break;
		if (k == nsets) {
			if (nsets == MAX_SETS) {
				set_err(err, errlen, "too many RRsets in one message");
				return -1;
			}
			memset(&sets[k], 0, offsetof(struct answer, rd));
			sets[k].owner = rr.owner;
			sets[k].type = ti;
			sets[k].ttl = rr.ttl;
			sets[k].rank = (uint8_t)rank;
			set_section[k] = (uint8_t)rr.section;
			nsets++;
		}
		struct answer *a = &sets[k];
		if (a->nrd == ANSWER_MAXRR) {
			set_err(err, errlen, "too many records in one RRset");
			return -1;
		}
		if (rdata_decode(&a->rd[a->nrd], ti, m->buf, m->len, rr.rdoff, rr.rdlen, err,
				 errlen) < 0)
			return -1;
		a->nrd++;
		if (rr.ttl < a->ttl)
			a->ttl = rr.ttl;
		is->records++;
	}
	if (r < 0) {
		set_err(err, errlen, "truncated resource record");
		return -1;
	}
	return nsets;
}

/* Follow the CNAMEs of the answer section from the question name. */
static void chain_end(int nsets, const struct dname *qname, struct dname *end)
{
	*end = *qname;
	for (int hops = 0; hops < CNAME_MAX_CHAIN; hops++) {
		int k;
		for (k = 0; k < nsets; k++)
			if (set_section[k] == SEC_ANSWER && sets[k].type->code == RRT_CNAME &&
			    dname_equal(&sets[k].owner, end))
				break;
		if (k == nsets || !sets[k].rd[0].has_target)
			return;
		*end = sets[k].rd[0].target;
	}
}

int ingest_upstream(struct cache *c, struct ingest_stats *is, const uint8_t *msg, size_t len,
		    char *err, size_t errlen)
{
	struct wire_msg m;
	struct soa_info soa;
	struct dname end;

	if (wire_open(&m, msg, len) < 0 || !(m.flags & WIRE_QR)) {
		set_err(err, errlen, "not a DNS response");
		return -1;
	}
	int nsets = collect(is, &m, &soa, err, errlen);
	if (nsets < 0)
		return -1;
	is->upstream++;
	for (int k = 0; k < nsets; k++) {
		cache_store(c, &sets[k]);
		is->sets++;
	}
	const struct rrtype_info *qt = rrtype_by_code(m.qtype);
	if (qt == NULL || (qt->flags & RRF_NOCACHE) || !soa.present)
		return 0;
	chain_end(nsets, &m.qname, &end);
	uint32_t nttl = soa.ttl < soa.minimum ? soa.ttl : soa.minimum;
	if (WIRE_RCODE(m.flags) == RCODE_NXDOMAIN) {
		cache_store_negative(c, &end, qt, nttl, NEG_NXDOMAIN, &soa.owner);
		is->negatives++;
	} else if (WIRE_RCODE(m.flags) == RCODE_NOERROR) {
		for (int k = 0; k < nsets; k++)
			if (set_section[k] == SEC_ANSWER && sets[k].type == qt &&
			    dname_equal(&sets[k].owner, &end))
				return 0;
		cache_store_negative(c, &end, qt, nttl, NEG_NODATA, &soa.owner);
		is->negatives++;
	}
	return 0;
}

static size_t list_rdata(char *buf, size_t n, const struct rrtype_info *ti,
			 const struct rdata *rd, unsigned nrd)
{
	size_t o = 0;

	buf[0] = '\0';
	for (unsigned i = 0; i < nrd && o + 4 < n; i++) {
		if (i > 0)
			o += (size_t)snprintf(buf + o, n - o, ", ");
		if (o + 1 < n)
			o += rdata_format(buf + o, n - o, ti, rd[i].data, rd[i].len);
	}
	return o;
}

int ingest_client(struct cache *c, struct ingest_stats *is, struct verify *v, uint64_t ms,
		  const uint8_t *query, size_t qlen, const uint8_t *resp, size_t rlen,
		  char *err, size_t errlen)
{
	struct wire_msg q, m;
	struct soa_info soa;
	struct dname end;
	struct ingest_stats scratch;
	const struct rrset *served;
	static struct rdata got[ANSWER_MAXRR];
	unsigned ngot = 0;

	if (wire_open(&q, query, qlen) < 0 || (q.flags & WIRE_QR)) {
		set_err(err, errlen, "not a DNS query");
		return -1;
	}
	const struct rrtype_info *qt = rrtype_by_code(q.qtype);
	if (qt == NULL || (qt->flags & RRF_NOCACHE)) {
		set_err(err, errlen, "query for a meta type");
		return -1;
	}
	is->clients++;
	enum qresult r = cache_query(c, &q.qname, qt, &served);
	if (served == NULL || (r != QR_HIT && r != QR_CNAME_HIT))
		return 0;

	/* What the resolver answered: the records of the queried type at the
	 * end of the CNAME chain. */
	if (wire_open(&m, resp, rlen) < 0 || !(m.flags & WIRE_QR)) {
		set_err(err, errlen, "client response is not a DNS response");
		return -1;
	}
	memset(&scratch, 0, sizeof scratch);
	int nsets = collect(&scratch, &m, &soa, err, errlen);
	if (nsets < 0)
		return -1;
	chain_end(nsets, &q.qname, &end);
	for (int k = 0; k < nsets; k++)
		if (set_section[k] == SEC_ANSWER && sets[k].type == qt &&
		    dname_equal(&sets[k].owner, &end)) {
			ngot = sets[k].nrd;
			memcpy(got, sets[k].rd, ngot * sizeof got[0]);
		}

	v->checked++;
	int same = ngot == served->nrr;
	for (unsigned i = 0; same && i < ngot; i++)
		same = rr_list_has(served, got[i].data, got[i].len);
	if (same)
		return 0;
	v->differ++;
	if (v->nlisted < VERIFY_LIST) {
		char when[32], name[DNAME_TEXTMAX], a[128], b[128];
		struct rdata mine[ANSWER_MAXRR];
		unsigned nmine = 0;
		for (const struct rr *x = served->rrs; x != NULL && nmine < ANSWER_MAXRR; x = x->next) {
			mine[nmine].len = x->len;
			memcpy(mine[nmine].data, x->data, x->len);
			nmine++;
		}
		list_rdata(a, sizeof a, qt, mine, nmine);
		list_rdata(b, sizeof b, qt, got, ngot);
		snprintf(v->listed[v->nlisted++], sizeof v->listed[0], "%s %s %s: served %s; resolver sent %s",
			 fmt_clock(when, sizeof when, ms), dname_str(&q.qname, name, sizeof name), qt->name,
			 a, ngot ? b : "nothing");
	}
	return 0;
}

int ingest_command(struct cache *c, struct ingest_stats *is, const uint8_t *text, size_t len,
		   char *err, size_t errlen)
{
	char line[300], *arg;
	struct dname d;

	if (len == 0 || len >= sizeof line) {
		set_err(err, errlen, "bad command");
		return -1;
	}
	memcpy(line, text, len);
	line[len] = '\0';
	arg = strchr(line, ' ');
	if (arg == NULL || dname_from_text(&d, arg + 1) < 0) {
		set_err(err, errlen, "bad command argument");
		return -1;
	}
	*arg = '\0';
	if (strcmp(line, "flush") == 0)
		cache_flush(c, &d, 0);
	else if (strcmp(line, "flushtree") == 0)
		cache_flush(c, &d, 1);
	else {
		set_err(err, errlen, "unknown command");
		return -1;
	}
	is->commands++;
	return 0;
}
