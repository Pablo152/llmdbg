#ifndef LEDGER_BOOK_H
#define LEDGER_BOOK_H

#include "date.h"

struct txn {
    struct date date;
    long serial;
    long cents;
    int seq;                /* order of appearance, keeps sorting stable */
    int src_line;
    const char *category;
    char desc[72];
    char ref[24];
};

struct book {
    char account[40];
    char currency[4];
    long opening;           /* balance before the first imported row */
    struct txn *v;
    int n;
    int cap;
};

void book_init(struct book *b, const char *account);
void book_free(struct book *b);
struct txn *book_append(struct book *b);
void book_sort(struct book *b);
long book_balance_before(const struct book *b, long serial);
int book_range(const struct book *b, long from, long to, int *first);

#endif
