#ifndef CSVFMT_INVOICE_H
#define CSVFMT_INVOICE_H

#include <stdio.h>

#include "vat.h"

#define DESC_COLS 28
#define UNIT_COLS 7

struct line {
    char sku[12];
    char unit[8];
    char vat[8];
    char *desc;
    long qty;           /* thousandths */
    long price;         /* thousandths of the currency unit */
    long net;           /* cents */
    int src_line;
};

struct party {
    char name[64];
    char addr[96];
    char extra[64];
};

struct invoice {
    char number[32];
    char date[16];
    char due[16];
    char currency[8];
    struct party seller;
    struct party customer;
    struct line *lines;
    int n;
    int cap;
    struct vat_book vat;
    long total_net;
    long total_tax;
};

int invoice_load(FILE *fp, const char *name, struct invoice *inv);
void invoice_print(FILE *out, struct invoice *inv);
void invoice_free(struct invoice *inv);

#endif
