#include "loader.h"

#include <ctype.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct parse_state {
    const char *path;
    int lineno;
    struct geodb *db;
    struct load_stats *st;
    struct layer *layer;
    struct feature *feat;
    struct polygon *poly;
    int ring_open;
    int rings_seen;
    int declared_rings;
    int declared_verts;
    int verts_seen;
};

static int fail(struct parse_state *ps, const char *msg, const char *detail)
{
    if (detail)
        fprintf(stderr, "%s:%d: %s: %s\n", ps->path, ps->lineno, msg, detail);
    else
        fprintf(stderr, "%s:%d: %s\n", ps->path, ps->lineno, msg);
    return -1;
}

static char *skip_ws(char *s)
{
    while (*s == ' ' || *s == '\t')
        s++;
    return s;
}

static void rstrip(char *s)
{
    size_t n = strlen(s);
    while (n > 0 && isspace((unsigned char)s[n - 1]))
        s[--n] = '\0';
}

/* Reads a bare word or a double-quoted string; returns NULL at end of line. */
static char *read_word(char **ps)
{
    char *s = skip_ws(*ps), *w;
    if (*s == '\0')
        return NULL;
    if (*s == '"') {
        w = ++s;
        while (*s && *s != '"')
            s++;
        if (*s)
            *s++ = '\0';
    } else {
        w = s;
        while (*s && *s != ' ' && *s != '\t')
            s++;
        if (*s)
            *s++ = '\0';
    }
    *ps = s;
    return w;
}

static int parse_int(const char *s, int *out)
{
    char *end;
    long v;
    errno = 0;
    v = strtol(s, &end, 10);
    if (errno || *end || end == s || v < 0 || v > 1000000)
        return -1;
    *out = (int)v;
    return 0;
}

static int close_ring(struct parse_state *ps)
{
    int rc;
    if (!ps->ring_open)
        return 0;
    rc = polygon_ring_end(ps->poly);
    if (rc != GEOM_OK)
        return fail(ps, "cannot close ring", geom_strerror(rc));
    ps->ring_open = 0;
    ps->st->rings++;
    return 0;
}

static int cmd_layer(struct parse_state *ps, char *rest)
{
    char *name = read_word(&rest);
    if (ps->poly)
        return fail(ps, "layer inside feature", NULL);
    if (!name)
        return fail(ps, "layer needs a name", NULL);
    ps->layer = geodb_layer(ps->db, name);
    if (!ps->layer)
        return fail(ps, "out of memory", NULL);
    return 0;
}

static int cmd_feature(struct parse_state *ps, char *rest)
{
    char *name, *kv;
    const char *kind = NULL;
    int rings = 1, verts = -1;

    if (!ps->layer)
        return fail(ps, "feature outside of a layer", NULL);
    if (ps->poly)
        return fail(ps, "feature inside feature (missing 'end')", NULL);
    name = read_word(&rest);
    if (!name || !*name)
        return fail(ps, "feature needs a name", NULL);
    while ((kv = read_word(&rest)) != NULL) {
        char *eq = strchr(kv, '=');
        if (!eq)
            return fail(ps, "expected key=value", kv);
        *eq++ = '\0';
        if (strcmp(kv, "kind") == 0)
            kind = eq;
        else if (strcmp(kv, "rings") == 0) {
            if (parse_int(eq, &rings) < 0 || rings < 1)
                return fail(ps, "bad ring count", eq);
        } else if (strcmp(kv, "vertices") == 0) {
            if (parse_int(eq, &verts) < 0)
                return fail(ps, "bad vertex count", eq);
        } else {
            return fail(ps, "unknown attribute", kv);
        }
    }
    if (verts < 0)
        return fail(ps, "feature without vertices=", name);

    ps->poly = polygon_begin(&ps->db->arena, rings, verts);
    if (!ps->poly)
        return fail(ps, "invalid polygon declaration", name);
    ps->feat = layer_new_feature(ps->db, ps->layer, name, kind, ps->poly);
    if (!ps->feat)
        return fail(ps, "out of memory", NULL);
    ps->declared_rings = rings;
    ps->declared_verts = verts;
    ps->rings_seen = 0;
    ps->verts_seen = 0;
    ps->ring_open = 0;
    return 0;
}

static int cmd_ring(struct parse_state *ps)
{
    int rc;
    if (!ps->poly)
        return fail(ps, "ring outside of a feature", NULL);
    if (close_ring(ps) < 0)
        return -1;
    rc = polygon_ring_begin(ps->poly);
    if (rc != GEOM_OK)
        return fail(ps, "cannot start ring", geom_strerror(rc));
    ps->ring_open = 1;
    ps->rings_seen++;
    return 0;
}

static int cmd_end(struct parse_state *ps)
{
    int rc;
    if (!ps->poly)
        return fail(ps, "'end' outside of a feature", NULL);
    if (close_ring(ps) < 0)
        return -1;
    if (ps->rings_seen != ps->declared_rings)
        return fail(ps, "ring count does not match declaration", ps->feat->name);
    if (ps->verts_seen != ps->declared_verts)
        return fail(ps, "vertex count does not match declaration", ps->feat->name);
    rc = polygon_finish(ps->poly);
    if (rc != GEOM_OK)
        return fail(ps, "invalid polygon", geom_strerror(rc));
    ps->st->features++;
    ps->poly = NULL;
    ps->feat = NULL;
    return 0;
}

static int vertex_line(struct parse_state *ps, char *s)
{
    char *end;
    double x, y;
    int rc;

    if (!ps->poly || !ps->ring_open)
        return fail(ps, "coordinates outside of a ring", NULL);
    errno = 0;
    x = strtod(s, &end);
    if (end == s)
        return fail(ps, "bad x coordinate", s);
    s = end;
    y = strtod(s, &end);
    if (end == s || errno)
        return fail(ps, "bad y coordinate", s);
    if (*skip_ws(end) != '\0')
        return fail(ps, "trailing text after coordinates", end);
    if (ps->verts_seen >= ps->declared_verts)
        return fail(ps, "more vertices than declared", NULL);
    rc = polygon_add(ps->poly, x, y);
    if (rc != GEOM_OK)
        return fail(ps, "cannot add vertex", geom_strerror(rc));
    ps->verts_seen++;
    ps->st->vertices++;
    return 0;
}

int load_geo_file(const char *path, struct geodb *db, struct load_stats *st)
{
    struct parse_state ps;
    char line[1024];
    FILE *f;
    int rc = 0;

    memset(st, 0, sizeof *st);
    memset(&ps, 0, sizeof ps);
    ps.path = path;
    ps.db = db;
    ps.st = st;

    f = fopen(path, "r");
    if (!f) {
        fprintf(stderr, "%s: %s\n", path, strerror(errno));
        return -1;
    }
    while (rc == 0 && fgets(line, sizeof line, f)) {
        char *s, *word, *rest;
        ps.lineno++;
        st->lines++;
        rstrip(line);
        s = skip_ws(line);
        if (*s == '\0' || *s == '#')
            continue;
        if (isdigit((unsigned char)*s) || *s == '-' || *s == '+' || *s == '.') {
            rc = vertex_line(&ps, s);
            continue;
        }
        rest = s;
        word = read_word(&rest);
        if (strcmp(word, "layer") == 0)
            rc = cmd_layer(&ps, rest);
        else if (strcmp(word, "feature") == 0)
            rc = cmd_feature(&ps, rest);
        else if (strcmp(word, "ring") == 0)
            rc = cmd_ring(&ps);
        else if (strcmp(word, "end") == 0)
            rc = cmd_end(&ps);
        else
            rc = fail(&ps, "unknown keyword", word);
    }
    fclose(f);
    if (rc == 0 && ps.poly)
        rc = fail(&ps, "unexpected end of file inside feature", NULL);
    return rc;
}
