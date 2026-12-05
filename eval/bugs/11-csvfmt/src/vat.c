#include "vat.h"

#include <string.h>

#include "money.h"

/* French rates as of 2024. */
static const struct vat_class rates[] = {
    {'N', "taux normal", 2000, 0, 0, 0},
    {'I', "taux intermediaire", 1000, 0, 0, 0},
    {'R', "taux reduit", 550, 0, 0, 0},
    {'P', "taux particulier", 210, 0, 0, 0},
    {'E', "exonere", 0, 0, 0, 0},
};

void vat_init(struct vat_book *vb)
{
    memset(vb, 0, sizeof *vb);
    vb->ncls = (int)(sizeof rates / sizeof rates[0]);
    memcpy(vb->cls, rates, sizeof rates);
}

/* An empty or unrecognised code falls back to the normal rate. */
struct vat_class *vat_lookup(struct vat_book *vb, const char *code)
{
    int i;
    for (i = 0; i < vb->ncls; i++)
        if (vb->cls[i].code == code[0])
            return &vb->cls[i];
    return &vb->cls[0];
}

void vat_add(struct vat_book *vb, const char *code, long net_cents)
{
    struct vat_class *c = vat_lookup(vb, code);
    c->base += net_cents;
    c->lines++;
}

/* Tax is computed once per rate on the summed base, as on the printed invoice. */
void vat_finish(struct vat_book *vb)
{
    int i;
    for (i = 0; i < vb->ncls; i++)
        vb->cls[i].tax = percent_of(vb->cls[i].base, vb->cls[i].rate_bp);
}

long vat_total_base(const struct vat_book *vb)
{
    long s = 0;
    int i;
    for (i = 0; i < vb->ncls; i++)
        s += vb->cls[i].base;
    return s;
}

long vat_total_tax(const struct vat_book *vb)
{
    long s = 0;
    int i;
    for (i = 0; i < vb->ncls; i++)
        s += vb->cls[i].tax;
    return s;
}

void vat_print(FILE *out, const struct vat_book *vb)
{
    char base[32], tax[32], rate[16];
    int i;

    fprintf(out, "  %-4s %-20s %8s %14s %12s\n", "Code", "TVA", "Taux", "Base HT", "Montant");
    for (i = 0; i < vb->ncls; i++) {
        const struct vat_class *c = &vb->cls[i];
        if (c->lines == 0)
            continue;
        fmt_cents(c->base, base, sizeof base);
        fmt_cents(c->tax, tax, sizeof tax);
        fmt_rate(c->rate_bp, rate, sizeof rate);
        fprintf(out, "  %-4c %-20s %8s %14s %12s\n", c->code, c->label, rate, base, tax);
    }
}
