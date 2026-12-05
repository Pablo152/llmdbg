#include "manifest.h"

#include <ctype.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct parser {
    struct manifest *m;
    const char *path;
    unsigned line;
    struct package *cur;      /* package block being read, or NULL */
    int overlay;              /* current section is an overlay */
    char *err;
};

static int fail(struct parser *ps, const char *fmt, const char *arg)
{
    int n = snprintf(ps->err, MF_ERRLEN, "%s:%u: ", ps->path, ps->line);
    if (n < 0 || n >= MF_ERRLEN)
        n = 0;
    snprintf(ps->err + n, MF_ERRLEN - (size_t)n, fmt, arg);
    return -1;
}

static char *trim(char *s)
{
    char *e;

    while (isspace((unsigned char)*s))
        s++;
    e = s + strlen(s);
    while (e > s && isspace((unsigned char)e[-1]))
        *--e = '\0';
    return s;
}

/* Splits "key rest of line" into key and rest. */
static char *split_word(char *s, char **rest)
{
    char *p = s;

    while (*p && !isspace((unsigned char)*p))
        p++;
    if (*p) {
        *p++ = '\0';
        while (isspace((unsigned char)*p))
            p++;
    }
    *rest = p;
    return s;
}

static int parse_size(const char *s, uint64_t *out)
{
    char *end;
    unsigned long long v;

    errno = 0;
    v = strtoull(s, &end, 10);
    if (errno || end == s)
        return -1;
    switch (*end) {
    case '\0': break;
    case 'K': v *= 1024ull; end++; break;
    case 'M': v *= 1024ull * 1024ull; end++; break;
    case 'G': v *= 1024ull * 1024ull * 1024ull; end++; break;
    default: return -1;
    }
    if (*end)
        return -1;
    *out = v;
    return 0;
}

static int parse_op(const char *s, enum dep_op *op)
{
    static const struct { const char *s; enum dep_op op; } ops[] = {
        { ">=", DEP_GE }, { "<=", DEP_LE }, { "=", DEP_EQ },
        { ">", DEP_GT }, { "<", DEP_LT },
    };

    for (size_t i = 0; i < sizeof ops / sizeof ops[0]; i++) {
        if (strcmp(s, ops[i].s) == 0) {
            *op = ops[i].op;
            return 0;
        }
    }
    return -1;
}

/* "name", or "name OP version". */
static int parse_dep(struct parser *ps, char *text)
{
    struct dep d = { NULL, DEP_ANY, NULL };
    char *rest, *name, *op, *ver;

    name = split_word(text, &rest);
    if (!*name)
        return fail(ps, "%s", "depends: missing name");
    if (package_find_dep(ps->cur, name))
        return fail(ps, "duplicate dependency %s", name);
    if (*rest) {
        op = split_word(rest, &rest);
        ver = split_word(rest, &rest);
        if (parse_op(op, &d.op) != 0 || !*ver || *rest)
            return fail(ps, "depends: bad constraint for %s", name);
        d.version = mf_strdup(ver);
    }
    d.name = mf_strdup(name);
    deplist_push(&ps->cur->deps, d);
    return 0;
}

static int set_once(struct parser *ps, char **field, const char *key,
                    const char *val)
{
    if (*field)
        return fail(ps, "%s given twice", key);
    if (!*val)
        return fail(ps, "%s: missing value", key);
    *field = mf_strdup(val);
    return 0;
}

static int package_line(struct parser *ps, char *key, char *val)
{
    struct package *p = ps->cur;

    if (strcmp(key, "version") == 0)
        return set_once(ps, &p->version, key, val);
    if (strcmp(key, "arch") == 0)
        return set_once(ps, &p->arch, key, val);
    if (strcmp(key, "license") == 0)
        return set_once(ps, &p->license, key, val);
    if (strcmp(key, "summary") == 0)
        return set_once(ps, &p->summary, key, val);
    if (strcmp(key, "size") == 0) {
        if (parse_size(val, &p->size) != 0)
            return fail(ps, "bad size '%s'", val);
        return 0;
    }
    if (strcmp(key, "depends") == 0)
        return parse_dep(ps, val);
    if (strcmp(key, "provides") == 0) {
        if (!*val)
            return fail(ps, "%s", "provides: missing value");
        if (!strvec_contains(&p->provides, val))
            strvec_add(&p->provides, val);
        return 0;
    }
    if (strcmp(key, "file") == 0) {
        if (val[0] != '/')
            return fail(ps, "file path must be absolute: %s", val);
        if (!strvec_contains(&p->files, val))
            strvec_add(&p->files, val);
        return 0;
    }
    return fail(ps, "unknown key '%s'", key);
}

static int finish_package(struct parser *ps)
{
    struct package *p = ps->cur;
    const char *section;

    ps->cur = NULL;
    if (!ps->overlay) {
        if (!p->version || !p->arch) {
            package_free(p);
            return fail(ps, "%s", "package needs at least version and arch");
        }
        if (manifest_add_package(ps->m, p) != 0) {
            int rc = fail(ps, "duplicate package %s", p->name);
            package_free(p);
            return rc;
        }
        return 0;
    }
    section = ps->m->sections[ps->m->nsections - 1].name;
    if (!manifest_find(ps->m, p->name) && (!p->version || !p->arch)) {
        package_free(p);
        return fail(ps, "%s", "new package needs at least version and arch");
    }
    if (manifest_merge(ps->m, p, section, ps->err) != 0) {
        package_free(p);
        return -1;
    }
    return 0;
}

static int section_line(struct parser *ps, char *s)
{
    struct manifest *m = ps->m;
    struct section *sec;
    char *end = strchr(s, ']'), *rest, *kind, *name;

    if (!end || end[1])
        return fail(ps, "%s", "malformed section header");
    *end = '\0';
    kind = split_word(s + 1, &rest);
    if (strcmp(kind, "base") == 0) {
        if (m->nsections)
            return fail(ps, "%s", "[base] must be the first section");
        name = kind;
        ps->overlay = 0;
    } else if (strcmp(kind, "overlay") == 0) {
        if (!m->nsections)
            return fail(ps, "%s", "overlay before [base]");
        name = trim(rest);
        if (!*name)
            return fail(ps, "%s", "overlay needs a name");
        ps->overlay = 1;
    } else {
        return fail(ps, "unknown section kind '%s'", kind);
    }
    if (m->nsections == m->seccap) {
        m->seccap = m->seccap ? m->seccap * 2 : 4;
        m->sections = mf_realloc(m->sections, m->seccap * sizeof *m->sections);
    }
    sec = &m->sections[m->nsections++];
    memset(sec, 0, sizeof *sec);
    sec->name = mf_strdup(name);
    sec->overlay = ps->overlay;
    return 0;
}

static int parse_line(struct parser *ps, char *raw)
{
    char *s = trim(raw), *key, *val;
    char *hash = strchr(s, '#');

    if (hash && (hash == s || isspace((unsigned char)hash[-1]))) {
        *hash = '\0';
        s = trim(s);
    }
    if (!*s)
        return 0;
    if (*s == '[') {
        if (ps->cur)
            return fail(ps, "%s", "section header inside a package block");
        return section_line(ps, s);
    }
    key = split_word(s, &val);
    if (!ps->cur) {
        if (strcmp(key, "package") != 0)
            return fail(ps, "expected 'package', got '%s'", key);
        if (!ps->m->nsections)
            return fail(ps, "%s", "package outside of a section");
        if (!*val || strchr(val, ' '))
            return fail(ps, "%s", "package needs one name");
        ps->cur = package_new(val, ps->line);
        return 0;
    }
    if (strcmp(key, "end") == 0)
        return finish_package(ps);
    return package_line(ps, key, val);
}

struct manifest *manifest_load(const char *path, char err[MF_ERRLEN])
{
    struct parser ps;
    struct manifest *m;
    FILE *f = fopen(path, "r");
    char buf[1024];
    int rc = 0;

    if (!f) {
        snprintf(err, MF_ERRLEN, "%s: %s", path, strerror(errno));
        return NULL;
    }
    m = mf_alloc(sizeof *m);
    m->path = mf_strdup(path);
    hindex_init(&m->by_name, 64);
    hindex_init(&m->by_provide, 16);
    hindex_init(&m->by_file, 16);

    memset(&ps, 0, sizeof ps);
    ps.m = m;
    ps.path = path;
    ps.err = err;
    while (rc == 0 && fgets(buf, sizeof buf, f)) {
        ps.line++;
        if (!strchr(buf, '\n') && !feof(f)) {
            rc = fail(&ps, "%s", "line too long");
            break;
        }
        rc = parse_line(&ps, buf);
    }
    fclose(f);
    if (rc == 0 && ps.cur)
        rc = fail(&ps, "package %s is missing 'end'", ps.cur->name);
    if (rc != 0) {
        package_free(ps.cur);
        manifest_free(m);
        return NULL;
    }
    manifest_build_indexes(m);
    return m;
}
