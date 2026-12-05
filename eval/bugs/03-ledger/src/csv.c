#include "csv.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static char *slurp(const char *path, size_t *len)
{
    FILE *f = fopen(path, "rb");
    char *buf = NULL;
    size_t cap = 0, n = 0, got;

    if (!f)
        return NULL;
    do {
        if (cap - n < 4096) {
            char *nb;
            cap = cap ? cap * 2 : 16384;
            nb = realloc(buf, cap + 1);
            if (!nb) {
                free(buf);
                fclose(f);
                return NULL;
            }
            buf = nb;
        }
        got = fread(buf + n, 1, cap - n, f);
        n += got;
    } while (got > 0);
    fclose(f);
    buf[n] = '\0';
    *len = n;
    return buf;
}

static char detect_sep(const char *text)
{
    int semi = 0, comma = 0, tab = 0, quoted = 0;
    const char *p;

    for (p = text; *p && *p != '\n'; p++) {
        if (*p == '"')
            quoted = !quoted;
        else if (!quoted && *p == ';')
            semi++;
        else if (!quoted && *p == ',')
            comma++;
        else if (!quoted && *p == '\t')
            tab++;
    }
    if (tab > semi && tab > comma)
        return '\t';
    return semi >= comma && semi > 0 ? ';' : ',';
}

static int push_row(struct csv_table *t, int line, char **fields, int nf)
{
    struct csv_row *r;
    if (t->nrows == t->cap) {
        int ncap = t->cap ? t->cap * 2 : 64;
        struct csv_row *nr = realloc(t->rows, (size_t)ncap * sizeof *nr);
        if (!nr)
            return -1;
        t->rows = nr;
        t->cap = ncap;
    }
    r = &t->rows[t->nrows++];
    r->line = line;
    r->nf = nf;
    r->f = malloc((size_t)(nf ? nf : 1) * sizeof *r->f);
    if (!r->f)
        return -1;
    memcpy(r->f, fields, (size_t)nf * sizeof *fields);
    return 0;
}

/*
 * Splits the buffer in place.  Quoted fields are unescaped ("" -> ") and
 * may contain separators and newlines.  Blank lines are skipped.
 */
static int split(struct csv_table *t)
{
    char *fields[64];
    char *p = t->text, *w;
    int nf = 0, line = 1, row_line = 1;

    if ((unsigned char)p[0] == 0xef && (unsigned char)p[1] == 0xbb && (unsigned char)p[2] == 0xbf)
        p += 3;

    while (*p) {
        char *start = p;
        w = p;
        if (*p == '"') {
            p++;
            for (;;) {
                if (*p == '\0')
                    break;
                if (*p == '"') {
                    if (p[1] == '"') {
                        *w++ = '"';
                        p += 2;
                        continue;
                    }
                    p++;
                    break;
                }
                if (*p == '\n')
                    line++;
                *w++ = *p++;
            }
            while (*p && *p != t->sep && *p != '\n' && *p != '\r')
                p++;
        } else {
            while (*p && *p != t->sep && *p != '\n' && *p != '\r')
                p++;
            w = p;
        }
        if (nf < 64)
            fields[nf++] = start;

        if (*p == t->sep) {
            *w = '\0';
            p++;
            continue;
        }
        /* end of record */
        if (*p == '\r')
            *p++ = '\0';
        if (*p == '\n')
            *p++ = '\0';
        *w = '\0';
        if (!(nf == 1 && fields[0][0] == '\0')) {
            if (push_row(t, row_line, fields, nf) < 0)
                return -1;
        }
        nf = 0;
        row_line = ++line;
    }
    return 0;
}

int csv_load(const char *path, char sep, struct csv_table *t)
{
    size_t len;

    memset(t, 0, sizeof *t);
    t->text = slurp(path, &len);
    if (!t->text)
        return -1;
    t->sep = sep ? sep : detect_sep(t->text);
    if (split(t) < 0) {
        csv_free(t);
        errno = ENOMEM;
        return -1;
    }
    return 0;
}

void csv_free(struct csv_table *t)
{
    int i;
    for (i = 0; i < t->nrows; i++)
        free(t->rows[i].f);
    free(t->rows);
    free(t->text);
    memset(t, 0, sizeof *t);
}

const char *csv_field(const struct csv_row *r, int i)
{
    if (i < 0 || i >= r->nf)
        return "";
    return r->f[i];
}
