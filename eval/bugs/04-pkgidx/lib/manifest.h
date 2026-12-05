#ifndef MANIFEST_H
#define MANIFEST_H

/* libmanifest: reads fleet package manifests, applies overlay sections and
   indexes the result by package name, capability and file path. */

#include <stddef.h>
#include <stdint.h>

enum dep_op { DEP_ANY, DEP_EQ, DEP_LT, DEP_LE, DEP_GT, DEP_GE };

struct dep {
    char *name;
    enum dep_op op;
    char *version;            /* NULL for DEP_ANY */
};

struct deplist {
    struct dep *v;
    size_t n, cap;
};

struct strvec {
    char **v;
    size_t n, cap;
};

struct package {
    char *name;
    char *version;
    char *arch;
    char *license;
    char *summary;
    char *origin;             /* section that last defined or changed it */
    uint64_t size;            /* installed bytes */
    unsigned line;            /* where it was first defined */
    struct deplist deps;
    struct strvec provides;
    struct strvec files;
};

/* One overlay entry that changed an existing package. */
struct override {
    char *section;
    char *old_version;
    struct package *entry;    /* the overlay's own record, as parsed */
};

struct section {
    char *name;
    int overlay;
    size_t added;             /* packages introduced by this section */
    size_t changed;           /* existing packages changed by it */
};

struct hslot {
    const char *key;
    struct package *pkg;
};

struct hindex {
    struct hslot *slots;
    size_t cap;               /* power of two */
    size_t count;
};

struct manifest {
    char *path;
    struct package **pkgs;
    size_t npkgs, pkgcap;
    struct override *ovr;
    size_t novr, ovrcap;
    struct section *sections;
    size_t nsections, seccap;
    struct hindex by_name;
    struct hindex by_provide;
    struct hindex by_file;
    size_t file_conflicts;
};

#define MF_ERRLEN 256

/* Loads and indexes a manifest.  Returns NULL and fills err on failure. */
struct manifest *manifest_load(const char *path, char err[MF_ERRLEN]);
void manifest_free(struct manifest *m);

struct package *manifest_find(const struct manifest *m, const char *name);
struct package *manifest_provider(const struct manifest *m, const char *cap);
struct package *manifest_file_owner(const struct manifest *m, const char *path);

/* Compares two version strings segment by segment (digits numerically,
   letters lexically).  Returns <0, 0 or >0. */
int version_cmp(const char *a, const char *b);

/* 1 if the installed version of the provider satisfies d. */
int dep_satisfied(const struct dep *d, const char *version);
const char *dep_op_str(enum dep_op op);

/* internal, shared between the library's files */
struct package *package_new(const char *name, unsigned line);
void package_free(struct package *p);
struct dep *package_find_dep(struct package *p, const char *name);
void deplist_push(struct deplist *l, struct dep d);
void strvec_add(struct strvec *v, const char *s);
int strvec_contains(const struct strvec *v, const char *s);
void strvec_free(struct strvec *v);

void hindex_init(struct hindex *h, size_t cap);
void hindex_free(struct hindex *h);
struct package *hindex_get(const struct hindex *h, const char *key);
struct package *hindex_put(struct hindex *h, const char *key, struct package *p);

int manifest_add_package(struct manifest *m, struct package *p);
int manifest_merge(struct manifest *m, struct package *entry,
                   const char *section, char err[MF_ERRLEN]);
void manifest_build_indexes(struct manifest *m);

char *mf_strdup(const char *s);
void *mf_alloc(size_t n);
void *mf_realloc(void *p, size_t n);

#endif
