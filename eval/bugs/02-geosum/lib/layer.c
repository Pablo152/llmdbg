#include "layer.h"

#include <stdlib.h>
#include <string.h>

void geodb_init(struct geodb *db)
{
    memset(db, 0, sizeof *db);
    arena_init(&db->arena, 1 << 16);
}

void geodb_destroy(struct geodb *db)
{
    arena_destroy(&db->arena);
    memset(db, 0, sizeof *db);
}

struct layer *geodb_find_layer(const struct geodb *db, const char *name)
{
    struct layer *l;
    for (l = db->layers; l; l = l->next)
        if (strcmp(l->name, name) == 0)
            return l;
    return NULL;
}

struct layer *geodb_layer(struct geodb *db, const char *name)
{
    struct layer *l = geodb_find_layer(db, name);
    if (l)
        return l;
    l = arena_calloc(&db->arena, 1, sizeof *l);
    if (!l)
        return NULL;
    l->name = arena_strdup(&db->arena, name);
    if (!l->name)
        return NULL;
    l->index = db->nlayers++;
    bbox_empty(&l->box);
    if (db->last_layer)
        db->last_layer->next = l;
    else
        db->layers = l;
    db->last_layer = l;
    return l;
}

struct feature *layer_new_feature(struct geodb *db, struct layer *l, const char *name,
                                  const char *kind, struct polygon *geom)
{
    struct feature *f = arena_calloc(&db->arena, 1, sizeof *f);
    if (!f)
        return NULL;
    f->name = arena_strdup(&db->arena, name);
    f->kind = arena_strdup(&db->arena, kind ? kind : "");
    if (!f->name || !f->kind)
        return NULL;
    f->geom = geom;
    f->id = ++db->nfeatures;
    f->layer_index = l->index;
    if (l->last)
        l->last->next = f;
    else
        l->first = f;
    l->last = f;
    l->count++;
    return f;
}

void layer_update_totals(struct layer *l)
{
    struct feature *f;
    l->total_area = 0.0;
    l->total_perimeter = 0.0;
    bbox_empty(&l->box);
    for (f = l->first; f; f = f->next) {
        l->total_area += f->geom->area;
        l->total_perimeter += f->geom->perimeter;
        bbox_merge(&l->box, &f->geom->box);
    }
}

struct feature **layer_sorted(const struct layer *l, int (*cmp)(const void *, const void *))
{
    struct feature **v = malloc(((size_t)l->count + 1) * sizeof *v);
    struct feature *f;
    int i = 0;

    if (!v)
        return NULL;
    for (f = l->first; f; f = f->next)
        v[i++] = f;
    v[i] = NULL;
    if (cmp)
        qsort(v, (size_t)i, sizeof *v, cmp);
    return v;
}

int feature_cmp_area_desc(const void *pa, const void *pb)
{
    const struct feature *a = *(const struct feature *const *)pa;
    const struct feature *b = *(const struct feature *const *)pb;
    if (a->geom->area != b->geom->area)
        return a->geom->area < b->geom->area ? 1 : -1;
    return a->id - b->id;
}

int feature_cmp_id(const void *pa, const void *pb)
{
    const struct feature *a = *(const struct feature *const *)pa;
    const struct feature *b = *(const struct feature *const *)pb;
    return a->id - b->id;
}

size_t geodb_memory(const struct geodb *db)
{
    return db->arena.used_total;
}
