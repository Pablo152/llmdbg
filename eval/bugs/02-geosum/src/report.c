#include "report.h"

#include <stdlib.h>
#include <string.h>

static void layer_header(FILE *out, const struct layer *l, const struct report_opts *o)
{
    char area[64], perim[64];

    fmt_area(l->total_area, o->unit, area, sizeof area);
    fmt_length(l->total_perimeter, perim, sizeof perim);
    fprintf(out, "== %s (%d feature%s)\n", l->name, l->count, l->count == 1 ? "" : "s");
    fprintf(out, "   total area  %s   perimeter %s\n", area, perim);
    if (l->count > 0)
        fprintf(out, "   extent      [%.1f, %.1f] - [%.1f, %.1f]\n", l->box.minx, l->box.miny,
                l->box.maxx, l->box.maxy);
}

static void feature_row(FILE *out, const struct feature *f, const struct report_opts *o)
{
    char area[64], perim[64];
    const struct polygon *p = f->geom;

    fmt_area(p->area, o->unit, area, sizeof area);
    fmt_length(p->perimeter, perim, sizeof perim);
    fprintf(out, "  %4d  %-26s %-13s %16s %14s %5d\n", f->id, f->name,
            f->kind[0] ? f->kind : "-", area, perim, p->nrings);
}

int report_layers(FILE *out, const struct geodb *db, const struct report_opts *o)
{
    const struct layer *l;
    int shown = 0;

    for (l = db->layers; l; l = l->next) {
        struct feature **v;
        int i;

        if (o->only_layer && strcmp(o->only_layer, l->name) != 0)
            continue;
        v = layer_sorted(l, o->sort == SORT_AREA ? feature_cmp_area_desc : feature_cmp_id);
        if (!v)
            return -1;
        if (shown++)
            fputc('\n', out);
        layer_header(out, l, o);
        fprintf(out, "  %4s  %-26s %-13s %16s %14s %5s\n", "id", "name", "kind", "area",
                "perimeter", "rings");
        for (i = 0; v[i]; i++)
            feature_row(out, v[i], o);
        free(v);
    }
    if (o->only_layer && !shown) {
        fprintf(stderr, "no layer named '%s'\n", o->only_layer);
        return -1;
    }
    return 0;
}

int report_containment(FILE *out, const struct geodb *db, const struct report_opts *o)
{
    const struct layer *outer = geodb_find_layer(db, o->container_layer);
    const struct layer *inner = geodb_find_layer(db, o->contained_layer);
    struct feature **vo, **vi;
    int i, j, orphans = 0;

    if (!outer || !inner) {
        fprintf(stderr, "containment needs layers '%s' and '%s'\n", o->container_layer,
                o->contained_layer);
        return -1;
    }
    vo = layer_sorted(outer, feature_cmp_id);
    vi = layer_sorted(inner, feature_cmp_id);
    if (!vo || !vi) {
        free(vo);
        free(vi);
        return -1;
    }
    fprintf(out, "\n== %s by %s\n", inner->name, outer->name);
    for (i = 0; vo[i]; i++) {
        int n = 0;
        double covered = 0.0;
        for (j = 0; vi[j]; j++) {
            const struct vec2 *c = &vi[j]->geom->centroid;
            if (polygon_contains(vo[i]->geom, c->x, c->y)) {
                fprintf(out, "  %-26s %s\n", n ? "" : vo[i]->name, vi[j]->name);
                covered += vi[j]->geom->area;
                n++;
            }
        }
        if (n > 0 && vo[i]->geom->area > 0.0)
            fprintf(out, "  %-26s coverage %.1f%%\n", "", 100.0 * covered / vo[i]->geom->area);
    }
    for (j = 0; vi[j]; j++) {
        const struct vec2 *c = &vi[j]->geom->centroid;
        int found = 0;
        for (i = 0; vo[i] && !found; i++)
            found = polygon_contains(vo[i]->geom, c->x, c->y);
        if (!found) {
            if (!orphans++)
                fprintf(out, "  not inside any %s:\n", outer->name);
            fprintf(out, "    %s\n", vi[j]->name);
        }
    }
    free(vo);
    free(vi);
    return 0;
}
