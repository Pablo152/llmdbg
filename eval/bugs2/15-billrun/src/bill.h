#ifndef BILLRUN_BILL_H
#define BILLRUN_BILL_H

#include "account.h"
#include "money.h"
#include "period.h"
#include "reads.h"

/* Why an account was not billed. */
enum exception_code {
    EX_NONE,
    EX_NO_READS,        /* no usable reads for the meter */
    EX_NOT_STARTED,     /* first read after the end of the period */
    EX_SHORT_PERIOD,
    EX_TARIFF,          /* tariff not in the price sheet */
    EX_REGION,          /* unknown network region */
    EX_NO_PRICES,       /* period not covered by the price sheet */
    EX_NO_ESTIMATE,     /* a register could not be read or estimated */
    EX_NEGATIVE,        /* a register went backwards (meter exchange?) */
    EX_NCODES
};

struct bill {
    const struct account *acct;
    int status;                 /* EX_NONE if billed */
    int from, to, days;
    char from_type, to_type;
    int tariff_kind;
    double kwh;                 /* everything billed as consumption */
    double cl_kwh;
    double export_kwh;
    unsigned estimated;         /* registers estimated at either end */
    int est_basis;
    int apportioned;
    int remote;                 /* the meter is read remotely */
    int conc_status;
    int conc_days;
    int conc_grace;
    int renewal_due;
    double levy_rate;
    cents_t energy;             /* usage charges, controlled load excluded */
    cents_t cl;                 /* controlled load usage and supply */
    cents_t supply;
    cents_t levy;
    cents_t green;
    cents_t conc;               /* concession (credit) */
    cents_t feedin;             /* feed-in credit */
    cents_t gst;
    cents_t total;
};

int bill_account(const struct readbook *rb, const struct account *a, const struct period *p,
                 struct bill *b);
const char *exception_text(int code);

#endif
