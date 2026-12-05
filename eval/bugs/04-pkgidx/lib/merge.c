#include "manifest.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void replace_str(char **dst, const char *src)
{
    if (!src)
        return;
    free(*dst);
    *dst = mf_strdup(src);
}

static void set_constraint(struct dep *d, enum dep_op op, const char *version)
{
    free(d->version);
    d->op = op;
    d->version = op == DEP_ANY ? NULL : mf_strdup(version);
}

/* Dependencies named by the overlay replace the constraint of an existing
   dependency of the same name; new names are added. */
static void merge_deps(struct package *dst, const struct package *src)
{
    for (size_t i = 0; i < src->deps.n; i++) {
        const struct dep *sd = &src->deps.v[i];
        struct dep *dd = package_find_dep(dst, sd->name);

        if (dd) {
            set_constraint(dd, sd->op, sd->version);
            continue;
        }
        deplist_push(&dst->deps, *sd);
    }
}

static void merge_list(struct strvec *dst, const struct strvec *src)
{
    for (size_t i = 0; i < src->n; i++)
        if (!strvec_contains(dst, src->v[i]))
            strvec_add(dst, src->v[i]);
}

static struct section *current_section(struct manifest *m)
{
    return m->nsections ? &m->sections[m->nsections - 1] : NULL;
}

int manifest_add_package(struct manifest *m, struct package *p)
{
    struct section *s = current_section(m);

    if (hindex_put(&m->by_name, p->name, p) != NULL)
        return -1;
    if (m->npkgs == m->pkgcap) {
        m->pkgcap = m->pkgcap ? m->pkgcap * 2 : 32;
        m->pkgs = mf_realloc(m->pkgs, m->pkgcap * sizeof *m->pkgs);
    }
    m->pkgs[m->npkgs++] = p;
    if (s) {
        if (!p->origin)
            p->origin = mf_strdup(s->name);
        s->added++;
    }
    return 0;
}

/* Applies one overlay record.  A record for a package that does not exist
   yet simply adds it; otherwise the existing package is updated in place
   (it keeps its position and its name-index slot) and the overlay record is
   kept in m->ovr so reports can show what changed. */
int manifest_merge(struct manifest *m, struct package *entry,
                   const char *section, char err[MF_ERRLEN])
{
    struct package *dst = hindex_get(&m->by_name, entry->name);
    struct override *o;

    if (!dst) {
        if (manifest_add_package(m, entry) != 0) {
            snprintf(err, MF_ERRLEN, "duplicate package %s", entry->name);
            return -1;
        }
        return 0;
    }
    if (entry->arch && dst->arch && strcmp(entry->arch, dst->arch) != 0) {
        snprintf(err, MF_ERRLEN, "overlay %s changes the architecture of %s",
                 section, entry->name);
        return -1;
    }

    if (m->novr == m->ovrcap) {
        m->ovrcap = m->ovrcap ? m->ovrcap * 2 : 8;
        m->ovr = mf_realloc(m->ovr, m->ovrcap * sizeof *m->ovr);
    }
    o = &m->ovr[m->novr++];
    o->section = mf_strdup(section);
    o->old_version = mf_strdup(dst->version);
    o->entry = entry;

    replace_str(&dst->version, entry->version);
    replace_str(&dst->license, entry->license);
    replace_str(&dst->summary, entry->summary);
    if (entry->size)
        dst->size = entry->size;
    merge_deps(dst, entry);
    merge_list(&dst->provides, &entry->provides);
    merge_list(&dst->files, &entry->files);
    replace_str(&dst->origin, section);

    if (current_section(m))
        current_section(m)->changed++;
    return 0;
}

void manifest_free(struct manifest *m)
{
    if (!m)
        return;
    for (size_t i = 0; i < m->novr; i++) {
        free(m->ovr[i].section);
        free(m->ovr[i].old_version);
        package_free(m->ovr[i].entry);
    }
    free(m->ovr);
    hindex_free(&m->by_name);
    hindex_free(&m->by_provide);
    hindex_free(&m->by_file);
    for (size_t i = 0; i < m->npkgs; i++)
        package_free(m->pkgs[i]);
    free(m->pkgs);
    for (size_t i = 0; i < m->nsections; i++)
        free(m->sections[i].name);
    free(m->sections);
    free(m->path);
    free(m);
}
