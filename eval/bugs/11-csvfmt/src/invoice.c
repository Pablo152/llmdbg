#include "invoice.h"

#include <stdlib.h>
#include <string.h>
#include <strings.h>

#include "csv.h"
#include "money.h"
#include "text.h"

#define PAGE_COLS 78

enum col { C_SKU, C_DESC, C_QTY, C_UNIT, C_PRICE, C_VAT, C_NCOLS };

static const char *const col_names[C_NCOLS][4] = {
    {"ref", "reference", "sku", NULL},
    {"designation", "description", "libelle", NULL},
    {"qte", "quantite", "qty", NULL},
    {"unite", "unit", NULL, NULL},
    {"pu_ht", "prix", "unit_price", NULL},
    {"tva", "vat", "code_tva", NULL},
};

static void set_str(char *dst, size_t n, const char *src)
{
    snprintf(dst, n, "%s", src);
}

static int meta_line(struct invoice *inv, char *text)
{
    char *colon = strchr(text, ':'), *key, *val;
    if (!colon)
        return 0;
    *colon = '\0';
    key = trim(text);
    val = trim(colon + 1);
    if (strcasecmp(key, "facture") == 0)
        set_str(inv->number, sizeof inv->number, val);
    else if (strcasecmp(key, "date") == 0)
        set_str(inv->date, sizeof inv->date, val);
    else if (strcasecmp(key, "echeance") == 0)
        set_str(inv->due, sizeof inv->due, val);
    else if (strcasecmp(key, "devise") == 0)
        set_str(inv->currency, sizeof inv->currency, val);
    else if (strcasecmp(key, "vendeur") == 0)
        set_str(inv->seller.name, sizeof inv->seller.name, val);
    else if (strcasecmp(key, "vendeur_adresse") == 0)
        set_str(inv->seller.addr, sizeof inv->seller.addr, val);
    else if (strcasecmp(key, "vendeur_siret") == 0)
        set_str(inv->seller.extra, sizeof inv->seller.extra, val);
    else if (strcasecmp(key, "client") == 0)
        set_str(inv->customer.name, sizeof inv->customer.name, val);
    else if (strcasecmp(key, "client_adresse") == 0)
        set_str(inv->customer.addr, sizeof inv->customer.addr, val);
    else if (strcasecmp(key, "client_tva") == 0)
        set_str(inv->customer.extra, sizeof inv->customer.extra, val);
    return 1;
}

static int map_header(const struct csv_reader *r, int map[C_NCOLS])
{
    int c, i, k;
    for (c = 0; c < C_NCOLS; c++)
        map[c] = -1;
    for (i = 0; i < r->nfields; i++) {
        const char *h = r->field[i];
        for (c = 0; c < C_NCOLS; c++)
            for (k = 0; col_names[c][k]; k++)
                if (map[c] < 0 && strcasecmp(h, col_names[c][k]) == 0)
                    map[c] = i;
    }
    for (c = 0; c < C_NCOLS; c++)
        if (map[c] < 0 && c != C_UNIT && c != C_VAT)
            return -1;
    return 0;
}

static struct line *new_line(struct invoice *inv)
{
    if (inv->n == inv->cap) {
        int ncap = inv->cap ? inv->cap * 2 : 32;
        struct line *nv = realloc(inv->lines, (size_t)ncap * sizeof *nv);
        if (!nv)
            return NULL;
        inv->lines = nv;
        inv->cap = ncap;
    }
    memset(&inv->lines[inv->n], 0, sizeof inv->lines[0]);
    return &inv->lines[inv->n++];
}

int invoice_load(FILE *fp, const char *name, struct invoice *inv)
{
    struct csv_reader r;
    int map[C_NCOLS], have_header = 0, nf;

    memset(inv, 0, sizeof *inv);
    set_str(inv->currency, sizeof inv->currency, "EUR");
    vat_init(&inv->vat);
    csv_open(&r, fp, ';');

    while ((nf = csv_read(&r)) >= 0) {
        struct line *ln;
        const char *v;

        if (nf == 0)
            continue;
        if (r.field[0][0] == '#') {
            meta_line(inv, r.field[0] + 1);
            continue;
        }
        if (!have_header) {
            if (map_header(&r, map) < 0) {
                fprintf(stderr, "%s:%d: header lacks ref/designation/qte/pu_ht\n", name, r.line);
                return -1;
            }
            have_header = 1;
            continue;
        }
        ln = new_line(inv);
        if (!ln)
            return -1;
        ln->src_line = r.line;
        set_str(ln->sku, sizeof ln->sku, csv_get(&r, map[C_SKU]));
        set_str(ln->unit, sizeof ln->unit, csv_get(&r, map[C_UNIT]));
        set_str(ln->vat, sizeof ln->vat, csv_get(&r, map[C_VAT]));
        ln->desc = strdup(trim((char *)csv_get(&r, map[C_DESC])));
        if (!ln->desc)
            return -1;
        v = csv_get(&r, map[C_QTY]);
        if (parse_milli(v, &ln->qty) < 0) {
            fprintf(stderr, "%s:%d: bad quantity '%s'\n", name, r.line, v);
            return -1;
        }
        v = csv_get(&r, map[C_PRICE]);
        if (parse_milli(v, &ln->price) < 0) {
            fprintf(stderr, "%s:%d: bad unit price '%s'\n", name, r.line, v);
            return -1;
        }
        ln->net = mul_round_cents(ln->qty, ln->price);
    }
    if (!have_header) {
        fprintf(stderr, "%s: no header line\n", name);
        return -1;
    }
    return 0;
}

static void rule(FILE *out, int cols)
{
    int i;
    for (i = 0; i < cols; i++)
        fputc('-', out);
    fputc('\n', out);
}

static void print_party_block(FILE *out, const struct party *p, int centered)
{
    char buf[128];
    const char *rows[3] = {p->name, p->addr, p->extra};
    int i;
    for (i = 0; i < 3; i++) {
        if (!rows[i][0])
            continue;
        if (centered) {
            center(buf, sizeof buf, rows[i], PAGE_COLS);
            fprintf(out, "%s\n", buf);
        } else {
            fprintf(out, "%-8s%s\n", i == 0 ? "Client" : "", rows[i]);
        }
    }
}

static void print_line(FILE *out, struct invoice *inv, const struct line *ln)
{
    char desc[DESC_COLS + 1];
    char unit[UNIT_COLS + 1];
    char code[8];
    char qty[16];
    char price[16];
    char net[24];

    copy_upper(code, sizeof code, ln->vat);
    fit_columns(desc, ln->desc, DESC_COLS);
    fit_columns(unit, ln->unit, UNIT_COLS);
    fmt_milli(ln->qty, qty, sizeof qty);
    fmt_cents((ln->price + 5) / 10, price, sizeof price);
    fmt_cents(ln->net, net, sizeof net);
    fprintf(out, "%-8s %s %6s %s %10s %12s\n", ln->sku, desc, qty, unit, price, net);
    vat_add(&inv->vat, code, ln->net);
}

static void total_row(FILE *out, const char *label, long cents, const char *cur)
{
    char amt[32];
    fmt_cents(cents, amt, sizeof amt);
    fprintf(out, "%52s %-10s %12s %s\n", "", label, amt, cur);
}

void invoice_print(FILE *out, struct invoice *inv)
{
    int i;

    print_party_block(out, &inv->seller, 1);
    fputc('\n', out);
    fprintf(out, "Facture %-20s %40s %s\n", inv->number, "Date", inv->date);
    if (inv->due[0])
        fprintf(out, "%69s %s\n", "Echeance", inv->due);
    print_party_block(out, &inv->customer, 0);
    fputc('\n', out);

    fprintf(out, "%-8s %-*s %6s %-*s %10s %12s\n", "Ref", DESC_COLS, "Designation", "Qte",
            UNIT_COLS, "Unite", "PU HT", "Total HT");
    rule(out, PAGE_COLS);
    for (i = 0; i < inv->n; i++)
        print_line(out, inv, &inv->lines[i]);
    rule(out, PAGE_COLS);

    vat_finish(&inv->vat);
    inv->total_net = vat_total_base(&inv->vat);
    inv->total_tax = vat_total_tax(&inv->vat);
    total_row(out, "Total HT", inv->total_net, inv->currency);
    fputc('\n', out);
    vat_print(out, &inv->vat);
    fputc('\n', out);
    total_row(out, "Total TVA", inv->total_tax, inv->currency);
    total_row(out, "Total TTC", inv->total_net + inv->total_tax, inv->currency);
}

void invoice_free(struct invoice *inv)
{
    int i;
    for (i = 0; i < inv->n; i++)
        free(inv->lines[i].desc);
    free(inv->lines);
    memset(inv, 0, sizeof *inv);
}
