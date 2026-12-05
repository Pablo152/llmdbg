/*
 * billrun -- monthly electricity billing run.
 *
 * Reads the customer accounts and the meter reads, bills every account for
 * one billing cycle and prints the billing register with the totals the
 * finance and concession teams reconcile against.
 */
#include "account.h"
#include "claims.h"
#include "date.h"
#include "diag.h"
#include "reads.h"
#include "report.h"
#include "run.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void usage(void)
{
    fprintf(stderr,
            "usage: billrun -c YYYY-MM [-a ACCOUNT] [-k CLAIMS.csv] [-s] ACCOUNTS.csv READS.mdf\n"
            "  -c YYYY-MM   billing cycle (the month of the closing reads)\n"
            "  -a ACCOUNT   bill only this account\n"
            "  -k FILE      write the concession claim file\n"
            "  -s           totals only, no register lines\n");
    exit(2);
}

int main(int argc, char **argv)
{
    struct account_set accounts;
    struct readbook reads;
    struct run run;
    struct report_opts opts;
    const char *cycle = NULL, *only = NULL, *claims = NULL;
    int i, cy = 0, cm = 0, status = 0;

    memset(&opts, 0, sizeof opts);
    for (i = 1; i < argc && argv[i][0] == '-'; i++) {
        if (strcmp(argv[i], "-c") == 0 && i + 1 < argc)
            cycle = argv[++i];
        else if (strcmp(argv[i], "-a") == 0 && i + 1 < argc)
            only = argv[++i];
        else if (strcmp(argv[i], "-k") == 0 && i + 1 < argc)
            claims = argv[++i];
        else if (strcmp(argv[i], "-s") == 0)
            opts.summary_only = 1;
        else
            usage();
    }
    if (cycle == NULL || argc - i != 2)
        usage();
    if (date_parse_month(cycle, &cy, &cm) < 0)
        diag_fatal("bad cycle '%s' (want YYYY-MM)", cycle);
    opts.accounts_path = argv[i];
    opts.reads_path = argv[i + 1];

    if (accounts_load(opts.accounts_path, &accounts) < 0)
        diag_fatal("%s: %d error(s), nothing billed", opts.accounts_path, diag_errors());
    if (reads_load(opts.reads_path, &reads) < 0)
        diag_fatal("%s: %d error(s), nothing billed", opts.reads_path, diag_errors());
    if (only != NULL && accounts_find(&accounts, only) == NULL)
        diag_fatal("no account %s in %s", only, opts.accounts_path);

    memset(&run, 0, sizeof run);
    run.accounts = &accounts;
    run.reads = &reads;
    run.cycle_y = cy;
    run.cycle_m = cm;
    run.only = only;
    billing_run(&run);

    report_print(stdout, &run, &opts);
    if (claims != NULL && claims_write(claims, &run) < 0)
        status = 1;
    if (fflush(stdout) != 0) {
        perror("billrun: stdout");
        return 1;
    }

    run_free(&run);
    reads_free(&reads);
    accounts_free(&accounts);
    return status;
}
