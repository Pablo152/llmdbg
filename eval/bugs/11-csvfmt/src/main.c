#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "invoice.h"

static void usage(void)
{
    fprintf(stderr, "usage: csvfmt [-o output.txt] invoice.csv\n"
                    "Formats an invoice export (semicolon-separated) as a printable text page.\n");
    exit(2);
}

int main(int argc, char **argv)
{
    const char *outpath = NULL;
    struct invoice inv;
    FILE *in, *out = stdout;
    int opt, rc;

    while ((opt = getopt(argc, argv, "o:")) != -1) {
        if (opt == 'o')
            outpath = optarg;
        else
            usage();
    }
    if (optind != argc - 1)
        usage();

    in = fopen(argv[optind], "r");
    if (!in) {
        fprintf(stderr, "%s: %s\n", argv[optind], strerror(errno));
        return 1;
    }
    rc = invoice_load(in, argv[optind], &inv);
    fclose(in);
    if (rc < 0) {
        invoice_free(&inv);
        return 1;
    }
    if (outpath) {
        out = fopen(outpath, "w");
        if (!out) {
            fprintf(stderr, "%s: %s\n", outpath, strerror(errno));
            invoice_free(&inv);
            return 1;
        }
    }
    invoice_print(out, &inv);
    if (out != stdout)
        fclose(out);
    invoice_free(&inv);
    return 0;
}
