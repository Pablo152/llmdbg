#ifndef BILLRUN_REPORT_H
#define BILLRUN_REPORT_H

#include <stdio.h>

#include "run.h"

struct report_opts {
    int summary_only;
    const char *accounts_path;
    const char *reads_path;
};

void report_print(FILE *out, const struct run *r, const struct report_opts *o);

#endif
