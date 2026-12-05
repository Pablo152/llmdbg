/*
 * Exchange rates into the base currency.
 */
#ifndef FX_H
#define FX_H

#include <stdint.h>

#include "db.h"

#define FX_MAX 64

struct fx_rate {
	char cur[CUR_LEN + 1];
	int64_t rate_e9;
	uint32_t valid_from;
};

struct fxtab {
	struct fx_rate v[FX_MAX];
	unsigned n;
	char base[CUR_LEN + 1];
};

void fx_load(struct fxtab *fx, struct db *db);

/* Rate of a currency given as a C string; -1 if unknown. */
int fx_rate(const struct fxtab *fx, const char *cur, int64_t *rate_e9);

/* Converts an amount in `cur` (a fixed-width field) into the base currency. */
int fx_to_base(const struct fxtab *fx, const char *cur, int64_t amount_e6, int64_t *out_e6);

#endif
