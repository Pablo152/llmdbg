/*
 * Work centres and their hourly rates.
 */
#ifndef WORKCTR_H
#define WORKCTR_H

#include <stddef.h>
#include <stdint.h>

#include "db.h"

struct workctr {
	char wc[WC_LEN + 1];
	char desc[29];
	uint32_t labour_e2;
	uint32_t machine_e2;
	uint32_t ovh_bp;
	uint32_t eff_bp;
};

struct wctab {
	struct workctr *v;
	size_t n;
};

void wc_load(struct wctab *wt, struct db *db);
void wc_free(struct wctab *wt);
const struct workctr *wc_find(const struct wctab *wt, const char *wc);

#endif
