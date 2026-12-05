#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "book.h"
#include "csv.h"
#include "import.h"
#include "report.h"
#include "rules.h"

static void usage(void)
{
    fprintf(stderr,
            "usage: ledger [-p profile] [-a account] [-r rules] [-c] [-x] -m YYYY-MM export.csv\n"
            "  -p profile  column/number conventions: de ch uk us iso (default de)\n"
            "  -a account  account name printed on the statement\n"
            "  -r rules    categorisation rules file\n"
            "  -m month    statement month\n"
            "  -c          print totals by category\n"
            "  -x          print bank references\n");
    exit(2);
}

static int load_book(const char *path, const struct profile *prof, struct ruleset *rules,
                     struct book *b)
{
    struct csv_table tab;
    struct importer im;
    int i;

    if (csv_load(path, prof->sep, &tab) < 0) {
        fprintf(stderr, "%s: %s\n", path, strerror(errno));
        return -1;
    }
    if (tab.nrows < 1) {
        fprintf(stderr, "%s: empty file\n", path);
        csv_free(&tab);
        return -1;
    }
    if (importer_start(&im, prof, rules, path, &tab.rows[0]) < 0) {
        csv_free(&tab);
        return -1;
    }
    for (i = 1; i < tab.nrows; i++)
        importer_add_row(&im, b, &tab.rows[i]);
    importer_finish(&im, b);
    csv_free(&tab);
    if (im.errors) {
        fprintf(stderr, "%s: %d row(s) rejected\n", path, im.errors);
        return -1;
    }
    return 0;
}

int main(int argc, char **argv)
{
    const char *prof_name = "de", *account = "Account", *rules_path = NULL;
    const struct profile *prof;
    struct ruleset rules;
    struct report_opts ro;
    struct book book;
    int opt, month = 0;

    memset(&ro, 0, sizeof ro);
    while ((opt = getopt(argc, argv, "p:a:r:m:cx")) != -1) {
        switch (opt) {
        case 'p':
            prof_name = optarg;
            break;
        case 'a':
            account = optarg;
            break;
        case 'r':
            rules_path = optarg;
            break;
        case 'm':
            if (month_key_parse(optarg, &month) < 0) {
                fprintf(stderr, "bad month '%s', expected YYYY-MM\n", optarg);
                return 2;
            }
            break;
        case 'c':
            ro.by_category = 1;
            break;
        case 'x':
            ro.show_refs = 1;
            break;
        default:
            usage();
        }
    }
    if (optind != argc - 1 || month == 0)
        usage();

    prof = profile_find(prof_name);
    if (!prof) {
        fprintf(stderr, "unknown profile '%s'\n", prof_name);
        return 2;
    }
    if (rules_path) {
        if (rules_load(rules_path, &rules) < 0) {
            fprintf(stderr, "%s: cannot load rules\n", rules_path);
            return 1;
        }
    } else {
        memset(&rules, 0, sizeof rules);
        snprintf(rules.fallback, sizeof rules.fallback, "Uncategorized");
    }

    book_init(&book, account);
    if (load_book(argv[optind], prof, &rules, &book) < 0) {
        book_free(&book);
        rules_free(&rules);
        return 1;
    }

    ro.month = month;
    ro.num = &prof->num;
    report_statement(stdout, &book, &ro);

    book_free(&book);
    rules_free(&rules);
    return 0;
}
