/* pkgidx: summarises a fleet package manifest after its overlays have been
   applied: package table, overlay changes, dependency problems, the most
   depended-on packages and file conflicts. */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "manifest.h"
#include "report.h"

static void usage(void)
{
    fprintf(stderr,
            "usage: pkgidx [-f] [-n N] [-p PACKAGE] manifest\n"
            "  -f          list the files of every package\n"
            "  -n N        how many entries in the most depended-on list (5)\n"
            "  -p PACKAGE  show one package instead of the full report\n");
    exit(2);
}

int main(int argc, char **argv)
{
    char err[MF_ERRLEN];
    struct manifest *m;
    const char *one = NULL;
    int opt, show_files = 0, top_n = 5, problems = 0;

    while ((opt = getopt(argc, argv, "fn:p:")) != -1) {
        switch (opt) {
        case 'f':
            show_files = 1;
            break;
        case 'n':
            top_n = atoi(optarg);
            if (top_n <= 0)
                usage();
            break;
        case 'p':
            one = optarg;
            break;
        default:
            usage();
        }
    }
    if (optind + 1 != argc)
        usage();

    m = manifest_load(argv[optind], err);
    if (!m) {
        fprintf(stderr, "pkgidx: %s\n", err);
        return 1;
    }

    if (one) {
        if (report_package(stdout, m, one) != 0)
            problems = 1;
    } else {
        report_summary(stdout, m);
        report_packages(stdout, m, show_files);
        report_overrides(stdout, m);
        problems = report_dependencies(stdout, m);
        report_dependents(stdout, m, top_n);
        report_conflicts(stdout, m);
    }
    fflush(stdout);

    manifest_free(m);
    return problems ? 3 : 0;
}
