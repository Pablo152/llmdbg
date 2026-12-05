#include "concession.h"
#include "cardreg.h"

#include <string.h>

/* 2024-25 concession schedule. */
static const struct conc_type conc_types[CONC_NCODES] = {
    { CONC_NONE, "",    "none",                 CK_NONE,    0.0,    0.0,   0,      0 },
    { CONC_PEN,  "PEN", "Pensioner",            CK_DAILY,   0.9512, 0.0,   CC_PEN, 0 },
    { CONC_VET,  "VET", "Veterans' Affairs",    CK_DAILY,   0.9512, 0.0,   CC_VET, 0 },
    { CONC_HCC,  "HCC", "Health Care Card",     CK_PERCENT, 0.0,    0.175, CC_HCC, 0 },
    { CONC_LIH,  "LIH", "Low Income Household", CK_PERCENT, 0.0,    0.150, CC_LIH, 0 },
    { CONC_MED,  "MED", "Medical Cooling",      CK_DAILY,   0.4381, 0.0,   CC_MED, 1 },
    { CONC_LSE,  "LSE", "Life Support",         CK_DAILY,   1.1200, 0.0,   CC_LSE, 1 },
};

const struct conc_type *conc_type_get(int code)
{
    if (code < 0 || code >= CONC_NCODES)
        return &conc_types[CONC_NONE];
    return &conc_types[code];
}

int conc_code_parse(const char *tag)
{
    int i;

    for (i = 0; i < CONC_NCODES; i++)
        if (strcmp(conc_types[i].tag, tag) == 0)
            return i;
    return -1;
}

/*
 * The concession terms of an account for period p.  Cards that are not in
 * the register or have been cancelled are listed for the concession team.
 */
int conc_terms(const struct account *a, const struct period *p, struct conc_terms *ct)
{
    const struct conc_type *ty = conc_type_get(a->conc);
    struct cover c;

    ct->type = ty;
    ct->status = CV_NONE;
    ct->days = 0;
    ct->grace = 0;
    ct->share = 0.0;
    ct->levy_exempt = 0.0;
    if (ty->kind == CK_NONE)
        return 0;

    ct->status = cardreg_check(a->card, ty->card_class, p, &ct->card);
    if (ct->status != CV_OK)
        return 0;

    ct->days = period_cover(p, ct->card.from, ct->card.end, &c);
    ct->share = c.share;
    ct->grace = period_cover(p, ct->card.valid_to + 1, ct->card.end, &c);
    if (ty->levy_exempt)
        ct->levy_exempt = ct->share;
    return 0;
}

/* The card runs out within two cycles after this period: send a reminder. */
int conc_renewal_due(const struct conc_terms *ct, const struct period *p)
{
    if (ct->status != CV_OK)
        return 0;
    return ct->card.valid_to >= p->to && ct->card.valid_to < p->to + 62;
}
