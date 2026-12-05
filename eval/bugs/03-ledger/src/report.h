#ifndef LEDGER_REPORT_H
#define LEDGER_REPORT_H

#include <stdio.h>

#include "book.h"
#include "money.h"

struct report_opts {
    int month;              /* yyyymm */
    int show_refs;
    int by_category;
    const struct numfmt *num;
};

void report_statement(FILE *out, const struct book *b, const struct report_opts *o);

#endif
