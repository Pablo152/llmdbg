#ifndef LEDGER_CSV_H
#define LEDGER_CSV_H

struct csv_row {
    int line;       /* 1-based line number in the file */
    int nf;
    char **f;
};

struct csv_table {
    char *text;
    char sep;
    int nrows;
    int cap;
    struct csv_row *rows;
};

int csv_load(const char *path, char sep, struct csv_table *t);
void csv_free(struct csv_table *t);
const char *csv_field(const struct csv_row *r, int i);

#endif
