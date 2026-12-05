#include <string.h>

#include "fx.h"
#include "money.h"
#include "util.h"

static int add_rate(const void *rec, void *arg)
{
	const struct fx_rec *r = rec;
	struct fxtab *fx = arg;
	struct fx_rate *e;

	if (fx->n == FX_MAX)
		die("too many currencies in the catalogue");
	if (r->rate_e9 <= 0)
		die("currency %.4s: rate is not positive", r->cur);
	e = &fx->v[fx->n++];
	field_str(e->cur, r->cur, sizeof r->cur);
	e->rate_e9 = r->rate_e9;
	e->valid_from = r->valid_from;
	if (r->rate_e9 == 1000000000LL && fx->base[0] == 0)
		strcpy(fx->base, e->cur);
	return PCAT_NEXT;
}

void fx_load(struct fxtab *fx, struct db *db)
{
	int rc;

	memset(fx, 0, sizeof *fx);
	rc = db_scan(db, db->fx, add_rate, fx);
	if (rc != 0)
		die("%s: reading exchange rates: %s", db->path, pcat_strerror(rc));
	if (fx->base[0] == 0)
		die("%s: no base currency (rate 1) in the exchange rates", db->path);
}

int fx_rate(const struct fxtab *fx, const char *cur, int64_t *rate_e9)
{
	for (unsigned i = 0; i < fx->n; i++) {
		if (strcmp(fx->v[i].cur, cur) == 0) {
			*rate_e9 = fx->v[i].rate_e9;
			return 0;
		}
	}
	return -1;
}

int fx_to_base(const struct fxtab *fx, const char *cur, int64_t amount_e6, int64_t *out_e6)
{
	for (unsigned i = 0; i < fx->n; i++) {
		if (field_eq(cur, CUR_LEN, fx->v[i].cur)) {
			*out_e6 = mul_div(amount_e6, fx->v[i].rate_e9, 1000000000LL);
			return 0;
		}
	}
	return -1;
}
