#define _POSIX_C_SOURCE 200809L

#include "csv.h"
#include "diag.h"

#include <errno.h>
#include <stdlib.h>
#include <string.h>

int csv_open(struct csv *c, const char *path)
{
    memset(c, 0, sizeof *c);
    c->path = path;
    c->fp = fopen(path, "r");
    if (c->fp == NULL) {
        diag_error(path, 0, "cannot open: %s", strerror(errno));
        return -1;
    }
    return 0;
}

void csv_close(struct csv *c)
{
    if (c->fp != NULL)
        fclose(c->fp);
    free(c->buf);
    c->fp = NULL;
    c->buf = NULL;
    c->cap = 0;
}

static char *skip_blanks(char *p)
{
    while (*p == ' ' || *p == '\t')
        p++;
    return p;
}

/* Split c->buf in place. */
static int split(struct csv *c)
{
    char *p = c->buf;

    c->nf = 0;
    for (;;) {
        char *start, *end;
        int last;

        if (c->nf == CSV_MAX_FIELDS) {
            diag_error(c->path, c->line, "more than %d fields", CSV_MAX_FIELDS);
            return -1;
        }
        p = skip_blanks(p);
        if (*p == '"') {
            char *out;

            start = out = ++p;
            for (;;) {
                if (*p == '\0') {
                    diag_error(c->path, c->line, "unterminated quoted field");
                    return -1;
                }
                if (*p == '"') {
                    if (p[1] == '"') {
                        *out++ = '"';
                        p += 2;
                        continue;
                    }
                    p++;
                    break;
                }
                *out++ = *p++;
            }
            p = skip_blanks(p);
            if (*p != ',' && *p != '\0') {
                diag_error(c->path, c->line, "text after closing quote");
                return -1;
            }
            last = *p == '\0';
            *out = '\0';
        } else {
            start = p;
            while (*p != ',' && *p != '\0')
                p++;
            last = *p == '\0';
            end = p;
            while (end > start && (end[-1] == ' ' || end[-1] == '\t'))
                end--;
            *end = '\0';
        }
        c->f[c->nf++] = start;
        if (last)
            break;
        p++;
    }
    return c->nf;
}

/* Next record: number of fields, 0 at end of file, -1 on error. */
int csv_read(struct csv *c)
{
    for (;;) {
        ssize_t n = getline(&c->buf, &c->cap, c->fp);
        char *p;

        if (n < 0) {
            if (ferror(c->fp)) {
                diag_error(c->path, c->line, "read error");
                return -1;
            }
            return 0;
        }
        c->line++;
        while (n > 0 && (c->buf[n - 1] == '\n' || c->buf[n - 1] == '\r'))
            c->buf[--n] = '\0';
        p = skip_blanks(c->buf);
        if (*p == '\0' || *p == '#')
            continue;
        if ((size_t)n != strlen(c->buf)) {
            diag_error(c->path, c->line, "NUL byte in line");
            return -1;
        }
        return split(c);
    }
}

/* Read the header line and look up the columns by name. */
int csv_header(struct csv *c, struct csv_column *cols, int ncols)
{
    int n = csv_read(c);
    int i, j, missing = 0;

    if (n <= 0) {
        if (n == 0)
            diag_error(c->path, c->line, "empty file");
        return -1;
    }
    for (i = 0; i < ncols; i++) {
        cols[i].index = -1;
        for (j = 0; j < n; j++) {
            if (strcmp(c->f[j], cols[i].name) == 0) {
                cols[i].index = j;
                break;
            }
        }
        if (cols[i].index < 0 && cols[i].required) {
            diag_error(c->path, c->line, "missing column '%s'", cols[i].name);
            missing++;
        }
    }
    return missing ? -1 : 0;
}

/* Field of the current record for a column; "" if absent or short line. */
const char *csv_field(const struct csv *c, const struct csv_column *col)
{
    if (col->index < 0 || col->index >= c->nf)
        return "";
    return c->f[col->index];
}
