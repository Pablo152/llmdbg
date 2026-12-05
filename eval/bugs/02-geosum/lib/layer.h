#ifndef GEOM_LAYER_H
#define GEOM_LAYER_H

#include "arena.h"
#include "polygon.h"

struct feature {
    const char *name;
    const char *kind;
    struct polygon *geom;
    int id;
    int layer_index;
    struct feature *next;
};

struct layer {
    const char *name;
    int index;
    int count;
    double total_area;
    double total_perimeter;
    struct bbox box;
    struct feature *first;
    struct feature *last;
    struct layer *next;
};

struct geodb {
    struct arena arena;
    struct layer *layers;
    struct layer *last_layer;
    int nlayers;
    int nfeatures;
};

void geodb_init(struct geodb *db);
void geodb_destroy(struct geodb *db);
struct layer *geodb_layer(struct geodb *db, const char *name);
struct layer *geodb_find_layer(const struct geodb *db, const char *name);
struct feature *layer_new_feature(struct geodb *db, struct layer *l, const char *name,
                                  const char *kind, struct polygon *geom);
void layer_update_totals(struct layer *l);
struct feature **layer_sorted(const struct layer *l, int (*cmp)(const void *, const void *));
int feature_cmp_area_desc(const void *a, const void *b);
int feature_cmp_id(const void *a, const void *b);
size_t geodb_memory(const struct geodb *db);

#endif
