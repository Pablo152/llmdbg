#include <stdlib.h>
#include <string.h>

#include "util.h"
#include "workctr.h"

static int add_wc(const void *rec, void *arg)
{
	const struct wc_rec *r = rec;
	struct wctab *wt = arg;
	struct workctr *w;

	wt->v = xrealloc(wt->v, (wt->n + 1) * sizeof *wt->v);
	w = &wt->v[wt->n++];
	field_str(w->wc, r->wc, sizeof r->wc);
	field_str(w->desc, r->desc, sizeof r->desc);
	w->labour_e2 = r->labour_e2;
	w->machine_e2 = r->machine_e2;
	w->ovh_bp = r->ovh_bp;
	w->eff_bp = r->eff_bp ? r->eff_bp : 10000;
	return PCAT_NEXT;
}

void wc_load(struct wctab *wt, struct db *db)
{
	int rc;

	memset(wt, 0, sizeof *wt);
	rc = db_scan(db, db->wctr, add_wc, wt);
	if (rc != 0)
		die("%s: reading work centres: %s", db->path, pcat_strerror(rc));
}

void wc_free(struct wctab *wt)
{
	free(wt->v);
	memset(wt, 0, sizeof *wt);
}

/* wc is a fixed-width field of WC_LEN bytes; the table is in key order */
const struct workctr *wc_find(const struct wctab *wt, const char *wc)
{
	char key[WC_LEN + 1];
	size_t lo = 0, hi = wt->n;

	field_str(key, wc, WC_LEN);
	while (lo < hi) {
		size_t mid = lo + (hi - lo) / 2;
		int c = strcmp(wt->v[mid].wc, key);

		if (c == 0)
			return &wt->v[mid];
		if (c < 0)
			lo = mid + 1;
		else
			hi = mid;
	}
	return NULL;
}
