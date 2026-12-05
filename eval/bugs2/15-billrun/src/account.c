#include "account.h"
#include "concession.h"
#include "csv.h"
#include "date.h"
#include "diag.h"
#include "feedin.h"
#include "strutil.h"

#include <stdlib.h>
#include <string.h>

enum {
    COL_ACCOUNT, COL_PREMISE, COL_REGION, COL_TARIFF, COL_METER, COL_ROUTE,
    COL_READ_DAY, COL_CONC, COL_CARD, COL_FIT, COL_FIT_START, COL_OPTIONS,
    NCOLS
};

static int valid_meter(const char *s)
{
    int i;

    if (s[0] != 'M' && s[0] != 'S')
        return 0;
    for (i = 1; i < 8; i++)
        if (s[i] < '0' || s[i] > '9')
            return 0;
    return s[8] == '\0';
}

static int valid_account_id(const char *s)
{
    int i;

    if (s[0] != 'A')
        return 0;
    for (i = 1; i < 7; i++)
        if (s[i] < '0' || s[i] > '9')
            return 0;
    return s[7] == '\0';
}

static int parse_options(char *s, struct account *a, const char *path, long line)
{
    char *w[8];
    int n = str_split_words(s, w, 8);
    int i;

    for (i = 0; i < n; i++) {
        if (strcmp(w[i], "CL") == 0) {
            a->flags |= ACC_CL;
        } else if (w[i][0] == 'G' && str_parse_int(w[i] + 1, 1, 100, &a->green_pct) == 0) {
            a->flags |= ACC_GREEN;
        } else {
            diag_error(path, line, "unknown option '%s'", w[i]);
            return -1;
        }
    }
    return 0;
}

static int parse_row(struct csv *c, struct csv_column *col, struct account *a)
{
    const char *path = c->path;
    long line = c->line;
    const char *s;
    char opts[64];

    memset(a, 0, sizeof *a);
    a->line = line;

    s = csv_field(c, &col[COL_ACCOUNT]);
    if (!valid_account_id(s)) {
        diag_error(path, line, "bad account number '%s'", s);
        return -1;
    }
    str_copy(a->id, sizeof a->id, s);
    str_copy(a->premise, sizeof a->premise, csv_field(c, &col[COL_PREMISE]));

    s = csv_field(c, &col[COL_REGION]);
    if (strlen(s) != 3 || !str_is_upper_alnum(s)) {
        diag_error(path, line, "bad region '%s'", s);
        return -1;
    }
    str_copy(a->region, sizeof a->region, s);

    s = csv_field(c, &col[COL_TARIFF]);
    if (strlen(s) != 2 || !str_is_upper_alnum(s)) {
        diag_error(path, line, "bad tariff '%s'", s);
        return -1;
    }
    str_copy(a->tariff, sizeof a->tariff, s);

    s = csv_field(c, &col[COL_METER]);
    if (!valid_meter(s)) {
        diag_error(path, line, "bad meter number '%s'", s);
        return -1;
    }
    str_copy(a->meter, sizeof a->meter, s);

    s = csv_field(c, &col[COL_ROUTE]);
    if (strlen(s) >= sizeof a->route || !str_is_upper_alnum(s)) {
        diag_error(path, line, "bad route '%s'", s);
        return -1;
    }
    str_copy(a->route, sizeof a->route, s);

    if (str_parse_int(csv_field(c, &col[COL_READ_DAY]), 1, 28, &a->read_day) < 0) {
        diag_error(path, line, "read day must be 1-28");
        return -1;
    }

    s = csv_field(c, &col[COL_CONC]);
    a->conc = conc_code_parse(s);
    if (a->conc < 0) {
        diag_error(path, line, "unknown concession '%s'", s);
        return -1;
    }
    s = csv_field(c, &col[COL_CARD]);
    if (a->conc != CONC_NONE && *s == '\0') {
        diag_error(path, line, "concession without card number");
        return -1;
    }
    if (str_copy(a->card, sizeof a->card, s) >= sizeof a->card) {
        diag_error(path, line, "card number too long");
        return -1;
    }

    s = csv_field(c, &col[COL_FIT]);
    a->fit = fit_plan_parse(s);
    if (a->fit < 0) {
        diag_error(path, line, "unknown feed-in plan '%s'", s);
        return -1;
    }
    s = csv_field(c, &col[COL_FIT_START]);
    if (a->fit != FIT_NONE) {
        if (date_parse(s, &a->fit_start) < 0) {
            diag_error(path, line, "bad feed-in start date '%s'", s);
            return -1;
        }
    } else if (*s != '\0') {
        diag_warn(path, line, "feed-in start date without a plan ignored");
    }

    str_copy(opts, sizeof opts, csv_field(c, &col[COL_OPTIONS]));
    if (parse_options(opts, a, path, line) < 0)
        return -1;
    return 0;
}

static int by_id(const void *x, const void *y)
{
    const struct account *a = x, *b = y;

    return strcmp(a->id, b->id);
}

int accounts_load(const char *path, struct account_set *set)
{
    struct csv_column col[NCOLS] = {
        [COL_ACCOUNT] = { "account", 1, -1 },
        [COL_PREMISE] = { "premise", 0, -1 },
        [COL_REGION] = { "region", 1, -1 },
        [COL_TARIFF] = { "tariff", 1, -1 },
        [COL_METER] = { "meter", 1, -1 },
        [COL_ROUTE] = { "route", 1, -1 },
        [COL_READ_DAY] = { "read_day", 1, -1 },
        [COL_CONC] = { "concession", 1, -1 },
        [COL_CARD] = { "card", 1, -1 },
        [COL_FIT] = { "fit_plan", 1, -1 },
        [COL_FIT_START] = { "fit_start", 1, -1 },
        [COL_OPTIONS] = { "options", 0, -1 },
    };
    struct csv c;
    int n, i, bad = 0;

    memset(set, 0, sizeof *set);
    if (csv_open(&c, path) < 0)
        return -1;
    if (csv_header(&c, col, NCOLS) < 0) {
        csv_close(&c);
        return -1;
    }
    while ((n = csv_read(&c)) > 0) {
        struct account a;

        if (parse_row(&c, col, &a) < 0) {
            bad++;
            continue;
        }
        if (set->n == set->cap) {
            int cap = set->cap ? set->cap * 2 : 256;
            struct account *v = realloc(set->v, (size_t)cap * sizeof *v);

            if (v == NULL)
                diag_fatal("out of memory loading %s", path);
            set->v = v;
            set->cap = cap;
        }
        set->v[set->n++] = a;
    }
    csv_close(&c);
    if (n < 0)
        return -1;

    qsort(set->v, (size_t)set->n, sizeof *set->v, by_id);
    for (i = 1; i < set->n; i++) {
        if (strcmp(set->v[i - 1].id, set->v[i].id) == 0) {
            diag_error(path, set->v[i].line, "account %s also on line %ld",
                       set->v[i].id, set->v[i - 1].line);
            bad++;
        }
    }
    return bad ? -1 : 0;
}

const struct account *accounts_find(const struct account_set *set, const char *id)
{
    struct account key;

    str_copy(key.id, sizeof key.id, id);
    return bsearch(&key, set->v, (size_t)set->n, sizeof *set->v, by_id);
}

void accounts_free(struct account_set *set)
{
    free(set->v);
    memset(set, 0, sizeof *set);
}
