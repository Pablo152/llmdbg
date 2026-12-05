#include "polygon.h"

#include <float.h>
#include <math.h>
#include <stddef.h>

void bbox_empty(struct bbox *b)
{
    b->minx = b->miny = DBL_MAX;
    b->maxx = b->maxy = -DBL_MAX;
}

void bbox_add(struct bbox *b, double x, double y)
{
    if (x < b->minx)
        b->minx = x;
    if (x > b->maxx)
        b->maxx = x;
    if (y < b->miny)
        b->miny = y;
    if (y > b->maxy)
        b->maxy = y;
}

void bbox_merge(struct bbox *b, const struct bbox *o)
{
    if (o->minx > o->maxx)
        return;
    bbox_add(b, o->minx, o->miny);
    bbox_add(b, o->maxx, o->maxy);
}

struct polygon *polygon_begin(struct arena *a, int nrings, int nverts)
{
    struct polygon *p;

    if (nrings < 1 || nverts < 3 * nrings)
        return NULL;
    p = arena_calloc(a, 1, sizeof *p);
    if (!p)
        return NULL;
    p->nrings = nrings;
    p->cur_ring = -1;
    p->cap = nverts + 1;
    p->ring_start = arena_calloc(a, (size_t)nrings + 1, sizeof *p->ring_start);
    p->pts = arena_alloc(a, (size_t)p->cap * sizeof *p->pts);
    if (!p->ring_start || !p->pts)
        return NULL;
    bbox_empty(&p->box);
    return p;
}

int polygon_ring_begin(struct polygon *p)
{
    if (p->cur_ring + 1 >= p->nrings)
        return GEOM_ERR_RINGS;
    if (p->cur_ring >= 0 && p->ring_start[p->cur_ring + 1] != p->npts)
        return GEOM_ERR_STATE;
    p->cur_ring++;
    p->ring_start[p->cur_ring] = p->npts;
    return GEOM_OK;
}

int polygon_add(struct polygon *p, double x, double y)
{
    if (p->cur_ring < 0)
        return GEOM_ERR_STATE;
    if (p->npts >= p->cap)
        return GEOM_ERR_TOO_MANY;
    p->pts[p->npts].x = x;
    p->pts[p->npts].y = y;
    p->npts++;
    return GEOM_OK;
}

static int same_point(const struct vec2 *a, const struct vec2 *b)
{
    return a->x == b->x && a->y == b->y;
}

int polygon_ring_end(struct polygon *p)
{
    int start, n;

    if (p->cur_ring < 0)
        return GEOM_ERR_STATE;
    start = p->ring_start[p->cur_ring];
    n = p->npts - start;
    if (n < 3)
        return GEOM_ERR_DEGENERATE;
    if (!same_point(&p->pts[start], &p->pts[p->npts - 1])) {
        p->pts[p->npts] = p->pts[start];
        p->npts++;
    }
    p->ring_start[p->cur_ring + 1] = p->npts;
    return GEOM_OK;
}

int polygon_ring_count(const struct polygon *p, int k)
{
    if (k < 0 || k >= p->nrings)
        return 0;
    return p->ring_start[k + 1] - p->ring_start[k];
}

const struct vec2 *polygon_ring(const struct polygon *p, int k)
{
    return p->pts + p->ring_start[k];
}

/* Shoelace formula over a closed ring; positive when counter-clockwise. */
double ring_signed_area(const struct vec2 *v, int n)
{
    double s = 0.0;
    int i;
    for (i = 0; i + 1 < n; i++)
        s += v[i].x * v[i + 1].y - v[i + 1].x * v[i].y;
    return s / 2.0;
}

double ring_length(const struct vec2 *v, int n)
{
    double len = 0.0;
    int i;
    for (i = 0; i + 1 < n; i++)
        len += hypot(v[i + 1].x - v[i].x, v[i + 1].y - v[i].y);
    return len;
}

static void ring_centroid(const struct vec2 *v, int n, struct vec2 *c)
{
    double a = 0.0, cx = 0.0, cy = 0.0;
    int i;
    for (i = 0; i + 1 < n; i++) {
        double cross = v[i].x * v[i + 1].y - v[i + 1].x * v[i].y;
        a += cross;
        cx += (v[i].x + v[i + 1].x) * cross;
        cy += (v[i].y + v[i + 1].y) * cross;
    }
    if (fabs(a) < 1e-12) {
        c->x = v[0].x;
        c->y = v[0].y;
        return;
    }
    c->x = cx / (3.0 * a);
    c->y = cy / (3.0 * a);
}

int polygon_finish(struct polygon *p)
{
    double outer = 0.0, holes = 0.0;
    int k, i;

    if (p->cur_ring != p->nrings - 1)
        return GEOM_ERR_RINGS;
    if (p->ring_start[p->nrings] != p->npts)
        return GEOM_ERR_STATE;

    bbox_empty(&p->box);
    p->perimeter = 0.0;
    for (k = 0; k < p->nrings; k++) {
        const struct vec2 *r = polygon_ring(p, k);
        int n = polygon_ring_count(p, k);
        double a = fabs(ring_signed_area(r, n));
        if (k == 0)
            outer = a;
        else
            holes += a;
        p->perimeter += ring_length(r, n);
        if (k == 0)
            for (i = 0; i < n; i++)
                bbox_add(&p->box, r[i].x, r[i].y);
    }
    p->area = outer - holes;
    if (p->area < 0.0)
        p->area = 0.0;
    ring_centroid(polygon_ring(p, 0), polygon_ring_count(p, 0), &p->centroid);
    return GEOM_OK;
}

static int ring_contains(const struct vec2 *v, int n, double x, double y)
{
    int i, inside = 0;
    for (i = 0; i + 1 < n; i++) {
        const struct vec2 *a = &v[i], *b = &v[i + 1];
        if ((a->y > y) != (b->y > y)) {
            double xi = a->x + (y - a->y) * (b->x - a->x) / (b->y - a->y);
            if (x < xi)
                inside = !inside;
        }
    }
    return inside;
}

int polygon_contains(const struct polygon *p, double x, double y)
{
    int k;
    if (x < p->box.minx || x > p->box.maxx || y < p->box.miny || y > p->box.maxy)
        return 0;
    if (!ring_contains(polygon_ring(p, 0), polygon_ring_count(p, 0), x, y))
        return 0;
    for (k = 1; k < p->nrings; k++)
        if (ring_contains(polygon_ring(p, k), polygon_ring_count(p, k), x, y))
            return 0;
    return 1;
}

const char *geom_strerror(int err)
{
    switch (err) {
    case GEOM_OK:
        return "ok";
    case GEOM_ERR_NOMEM:
        return "out of memory";
    case GEOM_ERR_STATE:
        return "vertex outside of a ring";
    case GEOM_ERR_TOO_MANY:
        return "more vertices than declared";
    case GEOM_ERR_DEGENERATE:
        return "ring has fewer than 3 vertices";
    case GEOM_ERR_RINGS:
        return "ring count does not match declaration";
    }
    return "unknown error";
}
