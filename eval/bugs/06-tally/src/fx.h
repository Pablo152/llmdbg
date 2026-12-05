#ifndef TALLY_FX_H
#define TALLY_FX_H

#include <stdint.h>

/*
 * Fixed exchange rates for the reporting period.  Amounts are converted to
 * euro cents; rates are stored as micro-euros per minor unit so that the
 * conversion is exact integer arithmetic and the totals do not depend on
 * the order in which transactions are added up.
 */
struct fx;

struct fx *fx_load_default(void);
void fx_free(struct fx *fx);

/* Returns 0 and sets *cents, or -1 if the currency is unknown. */
int fx_to_cents(const struct fx *fx, const char *currency, int64_t amount,
		int64_t *cents);

#endif
