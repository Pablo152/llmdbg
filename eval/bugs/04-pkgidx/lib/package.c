#include "manifest.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void *mf_alloc(size_t n)
{
    void *p = calloc(1, n ? n : 1);
    if (!p) {
        fputs("libmanifest: out of memory\n", stderr);
        abort();
    }
    return p;
}

void *mf_realloc(void *p, size_t n)
{
    void *q = realloc(p, n ? n : 1);
    if (!q) {
        fputs("libmanifest: out of memory\n", stderr);
        abort();
    }
    return q;
}

char *mf_strdup(const char *s)
{
    size_t n;
    char *d;

    if (!s)
        return NULL;
    n = strlen(s) + 1;
    d = mf_alloc(n);
    memcpy(d, s, n);
    return d;
}

struct package *package_new(const char *name, unsigned line)
{
    struct package *p = mf_alloc(sizeof *p);

    p->name = mf_strdup(name);
    p->line = line;
    return p;
}

static void dep_clear(struct dep *d)
{
    free(d->name);
    free(d->version);
    d->name = d->version = NULL;
}

void package_free(struct package *p)
{
    if (!p)
        return;
    free(p->name);
    free(p->version);
    free(p->arch);
    free(p->license);
    free(p->summary);
    free(p->origin);
    for (size_t i = 0; i < p->deps.n; i++)
        dep_clear(&p->deps.v[i]);
    free(p->deps.v);
    strvec_free(&p->provides);
    strvec_free(&p->files);
    free(p);
}

struct dep *package_find_dep(struct package *p, const char *name)
{
    for (size_t i = 0; i < p->deps.n; i++)
        if (strcmp(p->deps.v[i].name, name) == 0)
            return &p->deps.v[i];
    return NULL;
}

/* Appends d; the list takes over the strings d points to. */
void deplist_push(struct deplist *l, struct dep d)
{
    if (l->n == l->cap) {
        l->cap = l->cap ? l->cap * 2 : 4;
        l->v = mf_realloc(l->v, l->cap * sizeof *l->v);
    }
    l->v[l->n++] = d;
}

/* Appends a copy of s. */
void strvec_add(struct strvec *v, const char *s)
{
    if (v->n == v->cap) {
        v->cap = v->cap ? v->cap * 2 : 4;
        v->v = mf_realloc(v->v, v->cap * sizeof *v->v);
    }
    v->v[v->n++] = mf_strdup(s);
}

int strvec_contains(const struct strvec *v, const char *s)
{
    for (size_t i = 0; i < v->n; i++)
        if (strcmp(v->v[i], s) == 0)
            return 1;
    return 0;
}

void strvec_free(struct strvec *v)
{
    for (size_t i = 0; i < v->n; i++)
        free(v->v[i]);
    free(v->v);
    v->v = NULL;
    v->n = v->cap = 0;
}

const char *dep_op_str(enum dep_op op)
{
    switch (op) {
    case DEP_EQ: return "=";
    case DEP_LT: return "<";
    case DEP_LE: return "<=";
    case DEP_GT: return ">";
    case DEP_GE: return ">=";
    case DEP_ANY: break;
    }
    return "";
}

static int is_digit(char c)
{
    return c >= '0' && c <= '9';
}

static int is_alpha(char c)
{
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z');
}

int version_cmp(const char *a, const char *b)
{
    while (*a || *b) {
        while (*a && !is_digit(*a) && !is_alpha(*a))
            a++;
        while (*b && !is_digit(*b) && !is_alpha(*b))
            b++;
        if (!*a || !*b)
            break;
        if (is_digit(*a) && is_digit(*b)) {
            unsigned long x = strtoul(a, (char **)&a, 10);
            unsigned long y = strtoul(b, (char **)&b, 10);
            if (x != y)
                return x < y ? -1 : 1;
        } else if (is_digit(*a)) {
            return 1;               /* numbers sort after letters */
        } else if (is_digit(*b)) {
            return -1;
        } else {
            const char *sa = a, *sb = b;
            size_t la, lb;
            int c;
            while (is_alpha(*a))
                a++;
            while (is_alpha(*b))
                b++;
            la = (size_t)(a - sa);
            lb = (size_t)(b - sb);
            c = strncmp(sa, sb, la < lb ? la : lb);
            if (c)
                return c;
            if (la != lb)
                return la < lb ? -1 : 1;
        }
    }
    if (*a)
        return 1;
    if (*b)
        return -1;
    return 0;
}

int dep_satisfied(const struct dep *d, const char *version)
{
    int c;

    if (d->op == DEP_ANY)
        return 1;
    if (!version)
        return 0;
    c = version_cmp(version, d->version);
    switch (d->op) {
    case DEP_EQ: return c == 0;
    case DEP_LT: return c < 0;
    case DEP_LE: return c <= 0;
    case DEP_GT: return c > 0;
    case DEP_GE: return c >= 0;
    case DEP_ANY: break;
    }
    return 1;
}
