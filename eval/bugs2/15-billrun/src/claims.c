#include "claims.h"
#include "cardreg.h"
#include "concession.h"
#include "date.h"
#include "strutil.h"

#include <errno.h>
#include <stdio.h>
#include <string.h>

int claims_write(const char *path, const struct run *r)
{
    FILE *fp = fopen(path, "w");
    char d1[DATE_BUFSZ], d2[DATE_BUFSZ], amount[MONEY_BUFSZ];
    int i, n = 0;

    if (fp == NULL) {
        fprintf(stderr, "billrun: %s: %s\n", path, strerror(errno));
        return -1;
    }
    fprintf(fp, "cycle,%04d-%02d\n", r->cycle_y, r->cycle_m);
    fprintf(fp, "account,card,concession,from,to,days,grace_days,amount\n");
    for (i = 0; i < r->nbills; i++) {
        const struct bill *b = &r->bills[i];
        const struct account *a = b->acct;
        char card[CARD_LEN];

        if (b->status != EX_NONE || b->conc <= 0)
            continue;
        if (card_normalise(a->card, card, sizeof card) < 0)
            str_copy(card, sizeof card, a->card);
        fprintf(fp, "%s,%s,%s,%s,%s,%d,%d,%s\n", a->id, card, conc_type_get(a->conc)->tag,
                date_format(b->from, d1), date_format(b->to, d2), b->conc_days, b->conc_grace,
                money_format_plain(b->conc, amount, sizeof amount));
        n++;
    }
    fprintf(fp, "total,%d\n", n);
    if (fclose(fp) != 0) {
        fprintf(stderr, "billrun: %s: write error\n", path);
        return -1;
    }
    return n;
}
