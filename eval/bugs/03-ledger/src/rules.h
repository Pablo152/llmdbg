#ifndef LEDGER_RULES_H
#define LEDGER_RULES_H

enum match_kind { MATCH_PREFIX, MATCH_CONTAINS, MATCH_EXACT };
enum match_sign { SIGN_ANY, SIGN_CREDIT, SIGN_DEBIT };

struct rule {
    char *category;
    char *pattern;          /* upper-cased */
    enum match_kind kind;
    enum match_sign sign;
    int hits;
};

struct ruleset {
    struct rule *v;
    int n;
    int cap;
    char fallback[32];
};

int rules_load(const char *path, struct ruleset *rs);
void rules_free(struct ruleset *rs);
const char *rules_match(struct ruleset *rs, const char *desc, long cents);

#endif
