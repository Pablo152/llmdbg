#ifndef BILLRUN_CONCESSION_H
#define BILLRUN_CONCESSION_H

#include "account.h"
#include "cardreg.h"
#include "period.h"

enum conc_code { CONC_NONE, CONC_PEN, CONC_VET, CONC_HCC, CONC_LIH, CONC_MED, CONC_LSE, CONC_NCODES };

enum conc_kind {
    CK_NONE,
    CK_DAILY,       /* fixed amount per covered day */
    CK_PERCENT      /* percentage of usage and supply charges, pro rata */
};

struct conc_type {
    int code;
    const char *tag;
    const char *name;
    int kind;
    double daily;           /* $/day, CK_DAILY */
    double pct;             /* fraction, CK_PERCENT */
    int card_class;         /* class of card in the concession register */
    int levy_exempt;        /* covered days are exempt from the environmental levy */
};

/*
 * Concession terms of one account for one period.  A card that counts for
 * the period is paid for the days of the period it covers (daily
 * concessions), or for that share of the usage and supply charges
 * (percentage concessions).
 */
struct conc_terms {
    const struct conc_type *type;
    int status;             /* enum cover_status */
    struct card_window card;    /* filled in if the card is in the register */
    int days;
    int grace;
    double share;
    double levy_exempt;     /* fraction of the period exempt from the levy */
};

const struct conc_type *conc_type_get(int code);
int conc_code_parse(const char *tag);
int conc_terms(const struct account *a, const struct period *p, struct conc_terms *ct);
int conc_renewal_due(const struct conc_terms *ct, const struct period *p);

#endif
