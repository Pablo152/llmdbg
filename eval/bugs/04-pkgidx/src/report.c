#include "report.h"

#include <inttypes.h>
#include <stdlib.h>
#include <string.h>

#include "manifest.h"

static void human_size(uint64_t bytes, char *buf, size_t len)
{
    const char *units[] = { "B", "KiB", "MiB", "GiB" };
    double v = (double)bytes;
    int u = 0;

    while (v >= 1024.0 && u < 3) {
        v /= 1024.0;
        u++;
    }
    if (u == 0)
        snprintf(buf, len, "%" PRIu64 " B", bytes);
    else
        snprintf(buf, len, "%.1f %s", v, units[u]);
}

static int cmp_pkg_name(const void *a, const void *b)
{
    const struct package *x = *(const struct package *const *)a;
    const struct package *y = *(const struct package *const *)b;
    return strcmp(x->name, y->name);
}

/* Returns a freshly allocated array of the packages sorted by name. */
static const struct package **sorted_packages(const struct manifest *m)
{
    const struct package **v = malloc((m->npkgs ? m->npkgs : 1) * sizeof *v);

    if (!v) {
        perror("pkgidx");
        exit(1);
    }
    for (size_t i = 0; i < m->npkgs; i++)
        v[i] = m->pkgs[i];
    qsort(v, m->npkgs, sizeof *v, cmp_pkg_name);
    return v;
}

void report_summary(FILE *out, const struct manifest *m)
{
    uint64_t total = 0;
    size_t files = 0, deps = 0;
    char sz[32];

    for (size_t i = 0; i < m->npkgs; i++) {
        total += m->pkgs[i]->size;
        files += m->pkgs[i]->files.n;
        deps += m->pkgs[i]->deps.n;
    }
    human_size(total, sz, sizeof sz);
    fprintf(out, "manifest %s\n", m->path);
    fprintf(out, "  %zu packages, %zu dependencies, %zu files, %s installed\n",
            m->npkgs, deps, files, sz);
    for (size_t i = 0; i < m->nsections; i++) {
        const struct section *s = &m->sections[i];
        fprintf(out, "  section %-22s %3zu added, %3zu changed\n",
                s->overlay ? s->name : "[base]", s->added, s->changed);
    }
}

void report_packages(FILE *out, const struct manifest *m, int show_files)
{
    const struct package **v = sorted_packages(m);
    char sz[32];

    fprintf(out, "\n%-18s %-14s %-7s %10s %4s %5s  %s\n", "package", "version",
            "arch", "size", "deps", "files", "origin");
    for (size_t i = 0; i < m->npkgs; i++) {
        const struct package *p = v[i];
        human_size(p->size, sz, sizeof sz);
        fprintf(out, "%-18s %-14s %-7s %10s %4zu %5zu  %s\n", p->name,
                p->version, p->arch, sz, p->deps.n, p->files.n,
                p->origin ? p->origin : "-");
        if (show_files)
            for (size_t j = 0; j < p->files.n; j++)
                fprintf(out, "    %s\n", p->files.v[j]);
    }
    free(v);
}

void report_overrides(FILE *out, const struct manifest *m)
{
    if (!m->novr)
        return;
    fprintf(out, "\noverlay changes:\n");
    for (size_t i = 0; i < m->novr; i++) {
        const struct override *o = &m->ovr[i];
        const struct package *now = manifest_find(m, o->entry->name);
        fprintf(out, "  %-18s %-12s -> %-12s [%s]", o->entry->name,
                o->old_version ? o->old_version : "?",
                now && now->version ? now->version : "?", o->section);
        if (o->entry->deps.n)
            fprintf(out, " deps:%zu", o->entry->deps.n);
        if (o->entry->files.n)
            fprintf(out, " files:%zu", o->entry->files.n);
        fputc('\n', out);
    }
}

/* Prints unresolved and unsatisfied dependencies; returns their number. */
int report_dependencies(FILE *out, const struct manifest *m)
{
    const struct package **v = sorted_packages(m);
    int problems = 0;

    fprintf(out, "\ndependency check:\n");
    for (size_t i = 0; i < m->npkgs; i++) {
        const struct package *p = v[i];
        for (size_t j = 0; j < p->deps.n; j++) {
            const struct dep *d = &p->deps.v[j];
            const struct package *prov = manifest_provider(m, d->name);
            if (!prov) {
                fprintf(out, "  %s: requires %s, which nothing provides\n",
                        p->name, d->name);
                problems++;
            } else if (strcmp(prov->name, d->name) == 0 &&
                       !dep_satisfied(d, prov->version)) {
                fprintf(out, "  %s: requires %s %s %s, found %s\n", p->name,
                        d->name, dep_op_str(d->op), d->version, prov->version);
                problems++;
            }
        }
    }
    if (!problems)
        fprintf(out, "  all dependencies resolved\n");
    free(v);
    return problems;
}

struct rdep {
    const struct package *pkg;
    size_t count;
};

static int cmp_rdep(const void *a, const void *b)
{
    const struct rdep *x = a, *y = b;
    if (x->count != y->count)
        return x->count < y->count ? 1 : -1;
    return strcmp(x->pkg->name, y->pkg->name);
}

void report_dependents(FILE *out, const struct manifest *m, int top_n)
{
    struct rdep *r = calloc(m->npkgs ? m->npkgs : 1, sizeof *r);
    size_t n = 0;

    if (!r) {
        perror("pkgidx");
        exit(1);
    }
    for (size_t i = 0; i < m->npkgs; i++) {
        r[i].pkg = m->pkgs[i];
        r[i].count = 0;
    }
    for (size_t i = 0; i < m->npkgs; i++) {
        const struct package *p = m->pkgs[i];
        for (size_t j = 0; j < p->deps.n; j++) {
            const struct package *prov = manifest_provider(m, p->deps.v[j].name);
            for (size_t k = 0; prov && k < m->npkgs; k++)
                if (r[k].pkg == prov)
                    r[k].count++;
        }
    }
    qsort(r, m->npkgs, sizeof *r, cmp_rdep);
    fprintf(out, "\nmost depended-on:\n");
    for (size_t i = 0; i < m->npkgs && (int)n < top_n; i++) {
        if (!r[i].count)
            break;
        fprintf(out, "  %-18s %zu\n", r[i].pkg->name, r[i].count);
        n++;
    }
    free(r);
}

void report_conflicts(FILE *out, const struct manifest *m)
{
    size_t shown = 0;

    fprintf(out, "\nfile conflicts: %zu\n", m->file_conflicts);
    if (!m->file_conflicts)
        return;
    for (size_t i = 0; i < m->npkgs; i++) {
        const struct package *p = m->pkgs[i];
        for (size_t j = 0; j < p->files.n; j++) {
            const struct package *owner = manifest_file_owner(m, p->files.v[j]);
            if (owner && owner != p) {
                fprintf(out, "  %s: %s and %s\n", p->files.v[j], owner->name,
                        p->name);
                shown++;
            }
        }
    }
    (void)shown;
}

int report_package(FILE *out, const struct manifest *m, const char *name)
{
    const struct package *p = manifest_find(m, name);
    char sz[32];

    if (!p) {
        fprintf(out, "no package named %s\n", name);
        return -1;
    }
    human_size(p->size, sz, sizeof sz);
    fprintf(out, "%s %s (%s), %s, from %s (line %u)\n", p->name, p->version,
            p->arch, sz, p->origin ? p->origin : "-", p->line);
    if (p->summary)
        fprintf(out, "  %s\n", p->summary);
    if (p->license)
        fprintf(out, "  license: %s\n", p->license);
    for (size_t i = 0; i < p->deps.n; i++) {
        const struct dep *d = &p->deps.v[i];
        if (d->op == DEP_ANY)
            fprintf(out, "  depends %s\n", d->name);
        else
            fprintf(out, "  depends %s %s %s\n", d->name, dep_op_str(d->op),
                    d->version);
    }
    for (size_t i = 0; i < p->provides.n; i++)
        fprintf(out, "  provides %s\n", p->provides.v[i]);
    for (size_t i = 0; i < p->files.n; i++)
        fprintf(out, "  file %s\n", p->files.v[i]);
    return 0;
}
