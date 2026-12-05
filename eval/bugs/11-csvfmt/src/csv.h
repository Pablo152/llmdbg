#ifndef CSVFMT_CSV_H
#define CSVFMT_CSV_H

#include <stdio.h>

#define CSV_MAX_FIELDS 16

struct csv_reader {
    FILE *fp;
    char sep;
    int line;
    char buf[2048];
    char *field[CSV_MAX_FIELDS];
    int nfields;
};

void csv_open(struct csv_reader *r, FILE *fp, char sep);
int csv_read(struct csv_reader *r);
const char *csv_get(const struct csv_reader *r, int i);

#endif
