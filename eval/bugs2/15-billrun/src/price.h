#ifndef BILLRUN_PRICE_H
#define BILLRUN_PRICE_H

#include "account.h"
#include "bill.h"
#include "period.h"
#include "terms.h"
#include "usage.h"

#define GST_RATE 0.10
#define GREEN_RATE 0.0473       /* $/kWh for 100% GreenPower */

void price_bill(const struct account *a, const struct period *p, const struct terms *t,
                const struct usage *u, struct bill *b);

#endif
