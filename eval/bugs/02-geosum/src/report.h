#ifndef GEOSUM_REPORT_H
#define GEOSUM_REPORT_H

#include <stdio.h>

#include "geom.h"
#include "units.h"

enum sort_key { SORT_AREA, SORT_ID };

struct report_opts {
    enum area_unit unit;
    enum sort_key sort;
    int containment;
    const char *only_layer;
    const char *container_layer;
    const char *contained_layer;
};

int report_layers(FILE *out, const struct geodb *db, const struct report_opts *o);
int report_containment(FILE *out, const struct geodb *db, const struct report_opts *o);

#endif
