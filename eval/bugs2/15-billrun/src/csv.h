#ifndef BILLRUN_CSV_H
#define BILLRUN_CSV_H

#include <stddef.h>
#include <stdio.h>

#define CSV_MAX_FIELDS 24

/*
 * Line-oriented CSV reader.  Fields are separated by commas; a field may be
 * enclosed in double quotes, with "" standing for a quote character.  Blank
 * lines and lines starting with '#' are skipped.  Unquoted fields are
 * trimmed.  The field pointers stay valid until the next csv_read().
 */
struct csv {
    FILE *fp;
    const char *path;
    char *buf;
    size_t cap;
    long line;
    int nf;
    char *f[CSV_MAX_FIELDS];
};

struct csv_column {
    const char *name;
    int required;
    int index;          /* filled in by csv_header(); -1 if absent */
};

int csv_open(struct csv *c, const char *path);
int csv_read(struct csv *c);
int csv_header(struct csv *c, struct csv_column *cols, int ncols);
const char *csv_field(const struct csv *c, const struct csv_column *col);
void csv_close(struct csv *c);

#endif
