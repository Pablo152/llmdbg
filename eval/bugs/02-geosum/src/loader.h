#ifndef GEOSUM_LOADER_H
#define GEOSUM_LOADER_H

#include "geom.h"

struct load_stats {
    int lines;
    int features;
    int rings;
    int vertices;
};

int load_geo_file(const char *path, struct geodb *db, struct load_stats *st);

#endif
