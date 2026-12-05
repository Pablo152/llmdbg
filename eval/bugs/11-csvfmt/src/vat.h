#ifndef CSVFMT_VAT_H
#define CSVFMT_VAT_H

#include <stdio.h>

struct vat_class {
    char code;
    const char *label;
    int rate_bp;
    long base;
    long tax;
    int lines;
};

struct vat_book {
    struct vat_class cls[6];
    int ncls;
};

void vat_init(struct vat_book *vb);
struct vat_class *vat_lookup(struct vat_book *vb, const char *code);
void vat_add(struct vat_book *vb, const char *code, long net_cents);
void vat_finish(struct vat_book *vb);
long vat_total_base(const struct vat_book *vb);
long vat_total_tax(const struct vat_book *vb);
void vat_print(FILE *out, const struct vat_book *vb);

#endif
