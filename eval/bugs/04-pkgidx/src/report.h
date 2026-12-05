#ifndef PKGIDX_REPORT_H
#define PKGIDX_REPORT_H

#include <stdio.h>

struct manifest;

struct report_opts {
    int show_packages;
    int show_files;
    int top_n;
};

void report_summary(FILE *out, const struct manifest *m);
void report_packages(FILE *out, const struct manifest *m, int show_files);
void report_overrides(FILE *out, const struct manifest *m);
int report_dependencies(FILE *out, const struct manifest *m);
void report_dependents(FILE *out, const struct manifest *m, int top_n);
void report_conflicts(FILE *out, const struct manifest *m);
int report_package(FILE *out, const struct manifest *m, const char *name);

#endif
