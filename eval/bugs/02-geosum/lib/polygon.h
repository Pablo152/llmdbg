#ifndef GEOM_POLYGON_H
#define GEOM_POLYGON_H

#include "arena.h"

struct vec2 {
    double x;
    double y;
};

struct bbox {
    double minx, miny;
    double maxx, maxy;
};

/*
 * A polygon is an outer ring followed by zero or more hole rings.  All
 * rings share one vertex buffer; ring k occupies
 * pts[ring_start[k] .. ring_start[k + 1]).  Rings are stored closed (the
 * last vertex repeats the first).
 */
struct polygon {
    int nrings;
    int cur_ring;
    int npts;
    int cap;
    int *ring_start;
    struct vec2 *pts;
    double area;
    double perimeter;
    struct bbox box;
    struct vec2 centroid;
};

enum {
    GEOM_OK = 0,
    GEOM_ERR_NOMEM = -1,
    GEOM_ERR_STATE = -2,
    GEOM_ERR_TOO_MANY = -3,
    GEOM_ERR_DEGENERATE = -4,
    GEOM_ERR_RINGS = -5,
};

struct polygon *polygon_begin(struct arena *a, int nrings, int nverts);
int polygon_ring_begin(struct polygon *p);
int polygon_add(struct polygon *p, double x, double y);
int polygon_ring_end(struct polygon *p);
int polygon_finish(struct polygon *p);

int polygon_ring_count(const struct polygon *p, int k);
const struct vec2 *polygon_ring(const struct polygon *p, int k);
double ring_signed_area(const struct vec2 *v, int n);
double ring_length(const struct vec2 *v, int n);
int polygon_contains(const struct polygon *p, double x, double y);
const char *geom_strerror(int err);

void bbox_empty(struct bbox *b);
void bbox_add(struct bbox *b, double x, double y);
void bbox_merge(struct bbox *b, const struct bbox *o);

#endif
