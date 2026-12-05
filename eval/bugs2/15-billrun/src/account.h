#ifndef BILLRUN_ACCOUNT_H
#define BILLRUN_ACCOUNT_H

#define ACCT_ID_LEN 12
#define METER_ID_LEN 12
#define CARD_LEN 24

enum account_flag {
    ACC_CL = 1 << 0,        /* separately metered controlled load (hot water) */
    ACC_GREEN = 1 << 1      /* GreenPower option, see green_pct */
};

struct account {
    char id[ACCT_ID_LEN];
    char premise[48];
    char region[4];
    char tariff[4];
    char meter[METER_ID_LEN];
    char route[8];
    int read_day;           /* scheduled read day of the month, 1-28 */
    int conc;               /* CONC_* */
    char card[CARD_LEN];    /* concession card number as entered */
    int fit;                /* FIT_* */
    int fit_start;          /* first day of the feed-in agreement */
    unsigned flags;
    int green_pct;
    long line;              /* line in the accounts file */
};

struct account_set {
    struct account *v;
    int n;
    int cap;
};

int accounts_load(const char *path, struct account_set *set);
const struct account *accounts_find(const struct account_set *set, const char *id);
void accounts_free(struct account_set *set);

#endif
