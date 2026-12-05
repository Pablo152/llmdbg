#include "rules.h"

#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static char *dup_upper(const char *s)
{
    size_t n = strlen(s), i;
    char *r = malloc(n + 1);
    if (!r)
        return NULL;
    for (i = 0; i <= n; i++)
        r[i] = (char)toupper((unsigned char)s[i]);
    return r;
}

static char *next_token(char **ps)
{
    char *s = *ps, *tok;
    while (*s == ' ' || *s == '\t')
        s++;
    if (*s == '\0' || *s == '#')
        return NULL;
    tok = s;
    if (*s == '"') {
        tok = ++s;
        while (*s && *s != '"')
            s++;
    } else {
        while (*s && *s != ' ' && *s != '\t')
            s++;
    }
    if (*s)
        *s++ = '\0';
    *ps = s;
    return tok;
}

static int add_rule(struct ruleset *rs, const char *cat, const char *kind,
                    const char *pat, const char *sign, int line)
{
    struct rule r;

    memset(&r, 0, sizeof r);
    if (strcmp(kind, "prefix") == 0)
        r.kind = MATCH_PREFIX;
    else if (strcmp(kind, "contains") == 0)
        r.kind = MATCH_CONTAINS;
    else if (strcmp(kind, "exact") == 0)
        r.kind = MATCH_EXACT;
    else {
        fprintf(stderr, "rules:%d: unknown match kind '%s'\n", line, kind);
        return -1;
    }
    if (!sign || strcmp(sign, "any") == 0)
        r.sign = SIGN_ANY;
    else if (strcmp(sign, "credit") == 0)
        r.sign = SIGN_CREDIT;
    else if (strcmp(sign, "debit") == 0)
        r.sign = SIGN_DEBIT;
    else {
        fprintf(stderr, "rules:%d: unknown sign filter '%s'\n", line, sign);
        return -1;
    }
    r.category = strdup(cat);
    r.pattern = dup_upper(pat);
    if (!r.category || !r.pattern)
        return -1;

    if (rs->n == rs->cap) {
        int ncap = rs->cap ? rs->cap * 2 : 16;
        struct rule *nv = realloc(rs->v, (size_t)ncap * sizeof *nv);
        if (!nv)
            return -1;
        rs->v = nv;
        rs->cap = ncap;
    }
    rs->v[rs->n++] = r;
    return 0;
}

int rules_load(const char *path, struct ruleset *rs)
{
    char line[512];
    FILE *f = fopen(path, "r");
    int lineno = 0, rc = 0;

    memset(rs, 0, sizeof *rs);
    snprintf(rs->fallback, sizeof rs->fallback, "Uncategorized");
    if (!f)
        return -1;
    while (fgets(line, sizeof line, f)) {
        char *p = line, *cat, *kind, *pat, *sign;
        lineno++;
        line[strcspn(line, "\r\n")] = '\0';
        if (!(cat = next_token(&p)))
            continue;
        if (strcmp(cat, "fallback") == 0) {
            char *name = next_token(&p);
            if (name)
                snprintf(rs->fallback, sizeof rs->fallback, "%s", name);
            continue;
        }
        kind = next_token(&p);
        pat = kind ? next_token(&p) : NULL;
        if (!pat) {
            fprintf(stderr, "%s:%d: expected: category kind pattern [sign]\n", path, lineno);
            rc = -1;
            break;
        }
        sign = next_token(&p);
        if (add_rule(rs, cat, kind, pat, sign, lineno) < 0) {
            rc = -1;
            break;
        }
    }
    fclose(f);
    return rc;
}

void rules_free(struct ruleset *rs)
{
    int i;
    for (i = 0; i < rs->n; i++) {
        free(rs->v[i].category);
        free(rs->v[i].pattern);
    }
    free(rs->v);
    memset(rs, 0, sizeof *rs);
}

static int match_one(const struct rule *r, const char *udesc)
{
    switch (r->kind) {
    case MATCH_PREFIX:
        return strncmp(udesc, r->pattern, strlen(r->pattern)) == 0;
    case MATCH_CONTAINS:
        return strstr(udesc, r->pattern) != NULL;
    case MATCH_EXACT:
        return strcmp(udesc, r->pattern) == 0;
    }
    return 0;
}

const char *rules_match(struct ruleset *rs, const char *desc, long cents)
{
    char udesc[128];
    size_t i;
    int k;

    for (i = 0; desc[i] && i < sizeof udesc - 1; i++)
        udesc[i] = (char)toupper((unsigned char)desc[i]);
    udesc[i] = '\0';

    for (k = 0; k < rs->n; k++) {
        struct rule *r = &rs->v[k];
        if (r->sign == SIGN_CREDIT && cents < 0)
            continue;
        if (r->sign == SIGN_DEBIT && cents > 0)
            continue;
        if (match_one(r, udesc)) {
            r->hits++;
            return r->category;
        }
    }
    return rs->fallback;
}
