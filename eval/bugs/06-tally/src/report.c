#include "report.h"

#include <inttypes.h>

/* 123456789 -> "1,234,567.89" */
static const char *money(int64_t cents, char *buf, size_t cap)
{
	char digits[32];
	char tmp[32];
	int neg = cents < 0;
	uint64_t v = neg ? (uint64_t)(-cents) : (uint64_t)cents;
	int n = snprintf(digits, sizeof digits, "%" PRIu64, v / 100);
	int o = 0;
	for (int i = 0; i < n; i++) {
		if (i && (n - i) % 3 == 0)
			tmp[o++] = ',';
		tmp[o++] = digits[i];
	}
	tmp[o] = '\0';
	snprintf(buf, cap, "%s%s.%02u", neg ? "-" : "", tmp, (unsigned)(v % 100));
	return buf;
}

void report_stores(FILE *out, struct store_table *t)
{
	struct store *list[MAX_STORES];
	unsigned n = stores_list(t, list, MAX_STORES);
	char a[48], b[48], c[48];
	uint64_t count = 0, sales = 0, refunds = 0, voids = 0;
	int64_t gross = 0, refunded = 0, net = 0;

	fprintf(out, "%-5s %9s %9s %8s %7s %16s %14s %16s\n", "store", "txns",
		"sales", "refunds", "voids", "gross EUR", "refunded EUR", "net EUR");
	for (unsigned i = 0; i < n; i++) {
		struct store *s = list[i];
		pthread_mutex_lock(&s->lock);
		fprintf(out, "S%02u   %9" PRIu64 " %9" PRIu64 " %8" PRIu64 " %7" PRIu64
			" %16s %14s %16s\n", s->number, s->count, s->sales,
			s->refunds, s->voids, money(s->gross, a, sizeof a),
			money(s->refunded, b, sizeof b), money(s->net, c, sizeof c));
		count += s->count;
		sales += s->sales;
		refunds += s->refunds;
		voids += s->voids;
		gross += s->gross;
		refunded += s->refunded;
		net += s->net;
		pthread_mutex_unlock(&s->lock);
	}
	fprintf(out, "%-5s %9" PRIu64 " %9" PRIu64 " %8" PRIu64 " %7" PRIu64
		" %16s %14s %16s\n", "all", count, sales, refunds, voids,
		money(gross, a, sizeof a), money(refunded, b, sizeof b),
		money(net, c, sizeof c));
}

void report_returns(FILE *out, const struct returns *r)
{
	char a[48], b[48];
	fprintf(out, "\nrefunds by reason\n");
	for (int i = RR_DAMAGED; i < RR_COUNT; i++)
		fprintf(out, "  %-12s %8" PRIu64 " %14s EUR\n",
			txn_reason_name((enum refund_reason)i), r->count[i],
			money(r->cents[i], a, sizeof a));
	fprintf(out, "flagged for review (>= %s EUR): %" PRIu64 " refunds, %s EUR\n",
		money(r->review_threshold, a, sizeof a), r->flagged,
		money(r->flagged_cents, b, sizeof b));
}

int report_self_check(FILE *out, struct store_table *t, const struct returns *r,
		      const struct worker *w, unsigned nworkers)
{
	struct store *list[MAX_STORES];
	unsigned n = stores_list(t, list, MAX_STORES);
	uint64_t s_count = 0, s_refunds = 0;
	int64_t s_net = 0, s_refunded = 0;
	uint64_t w_count = 0;
	int64_t w_net = 0;
	uint64_t r_count = 0;
	int64_t r_cents = 0;
	int bad = 0;
	char a[48], b[48];

	for (unsigned i = 0; i < n; i++) {
		const struct store *s = list[i];
		s_count += s->count;
		s_refunds += s->refunds;
		s_net += s->net;
		s_refunded += s->refunded;
		if (s->count != s->sales + s->refunds + s->voids) {
			fprintf(out, "self-check: S%02u: %" PRIu64 " transactions but "
				"%" PRIu64 " sales + refunds + voids\n", s->number,
				s->count, s->sales + s->refunds + s->voids);
			bad = 1;
		}
		if (s->net != s->gross - s->refunded) {
			fprintf(out, "self-check: S%02u: net %s != gross - refunded %s\n",
				s->number, money(s->net, a, sizeof a),
				money(s->gross - s->refunded, b, sizeof b));
			bad = 1;
		}
	}
	for (unsigned i = 0; i < nworkers; i++) {
		w_count += w[i].count;
		w_net += w[i].net;
	}
	for (int i = 0; i < RR_COUNT; i++) {
		r_count += r->count[i];
		r_cents += r->cents[i];
	}

	if (s_count != w_count) {
		fprintf(out, "self-check: stores hold %" PRIu64 " transactions, workers "
			"accounted %" PRIu64 "\n", s_count, w_count);
		bad = 1;
	}
	if (s_net != w_net) {
		fprintf(out, "self-check: stores net %s EUR, workers net %s EUR\n",
			money(s_net, a, sizeof a), money(w_net, b, sizeof b));
		bad = 1;
	}
	if (s_refunds != r_count || s_refunded != r_cents) {
		fprintf(out, "self-check: store refunds %" PRIu64 " (%s EUR), by reason "
			"%" PRIu64 " (%s EUR)\n", s_refunds, money(s_refunded, a, sizeof a),
			r_count, money(r_cents, b, sizeof b));
		bad = 1;
	}
	fprintf(out, "self-check: %s\n", bad ? "FAILED" : "ok");
	return bad;
}
