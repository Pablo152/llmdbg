#ifndef LEDGER_IMPORT_H
#define LEDGER_IMPORT_H

#include "book.h"
#include "csv.h"
#include "date.h"
#include "money.h"
#include "rules.h"

struct profile {
    const char *name;
    char sep;
    enum date_style date_style;
    struct numfmt num;
};

struct importer {
    const struct profile *prof;
    struct ruleset *rules;
    int col_date;
    int col_desc;
    int col_amount;
    int col_debit;
    int col_credit;
    int col_currency;
    int col_ref;
    int col_balance;
    int rows_done;
    int errors;
    const char *path;
};

const struct profile *profile_find(const char *name);
int importer_start(struct importer *im, const struct profile *prof, struct ruleset *rules,
                   const char *path, const struct csv_row *header);
int importer_add_row(struct importer *im, struct book *b, const struct csv_row *row);
void importer_finish(struct importer *im, struct book *b);

#endif
