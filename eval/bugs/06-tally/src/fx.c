#include "fx.h"

#include <stdlib.h>
#include <string.h>

struct rate {
	char code[4];
	int64_t micro_eur;     /* micro-euros per minor unit */
};

struct fx {
	struct rate *rates;
	size_t n;
};

static const struct rate period_rates[] = {
	{ "EUR", 1000000 },    /* 1 cent = 1 euro cent */
	{ "GBP", 1168400 },
	{ "USD", 921300 },
	{ "CHF", 1047900 },
	{ "SEK", 87600 },
	{ "DKK", 134100 },
	{ "NOK", 86900 },
};

struct fx *fx_load_default(void)
{
	struct fx *fx = malloc(sizeof *fx);
	if (!fx)
		return NULL;
	fx->n = sizeof period_rates / sizeof period_rates[0];
	fx->rates = malloc(sizeof period_rates);
	if (!fx->rates) {
		free(fx);
		return NULL;
	}
	memcpy(fx->rates, period_rates, sizeof period_rates);
	return fx;
}

void fx_free(struct fx *fx)
{
	if (fx) {
		free(fx->rates);
		free(fx);
	}
}

int fx_to_cents(const struct fx *fx, const char *currency, int64_t amount,
		int64_t *cents)
{
	for (size_t i = 0; i < fx->n; i++) {
		if (memcmp(fx->rates[i].code, currency, 4) == 0) {
			/* round half up; amounts are never negative */
			*cents = (amount * fx->rates[i].micro_eur + 500000) / 1000000;
			return 0;
		}
	}
	return -1;
}
