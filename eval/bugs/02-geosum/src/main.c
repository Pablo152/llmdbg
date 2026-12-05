#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "geom.h"
#include "loader.h"
#include "report.h"
#include "units.h"

static void usage(void)
{
    fprintf(stderr,
            "usage: geosum [-u auto|m2|ha] [-s area|id] [-l layer] [-c outer:inner] file.geo\n"
            "  -u unit    area unit (default auto)\n"
            "  -s key     feature order within a layer (default area)\n"
            "  -l layer   only report this layer\n"
            "  -c o:i     list features of layer i by the feature of layer o containing them\n");
    exit(2);
}

int main(int argc, char **argv)
{
    struct report_opts ro;
    struct load_stats st;
    struct geodb db;
    struct layer *l;
    char area[64];
    double total = 0.0;
    int opt, rc;

    memset(&ro, 0, sizeof ro);
    ro.unit = UNIT_AUTO;
    ro.sort = SORT_AREA;
    while ((opt = getopt(argc, argv, "u:s:l:c:")) != -1) {
        switch (opt) {
        case 'u':
            if (parse_area_unit(optarg, &ro.unit) < 0)
                usage();
            break;
        case 's':
            if (strcmp(optarg, "area") == 0)
                ro.sort = SORT_AREA;
            else if (strcmp(optarg, "id") == 0)
                ro.sort = SORT_ID;
            else
                usage();
            break;
        case 'l':
            ro.only_layer = optarg;
            break;
        case 'c': {
            char *colon = strchr(optarg, ':');
            if (!colon || colon == optarg || !colon[1])
                usage();
            *colon = '\0';
            ro.containment = 1;
            ro.container_layer = optarg;
            ro.contained_layer = colon + 1;
            break;
        }
        default:
            usage();
        }
    }
    if (optind != argc - 1)
        usage();

    geodb_init(&db);
    if (load_geo_file(argv[optind], &db, &st) < 0) {
        geodb_destroy(&db);
        return 1;
    }
    for (l = db.layers; l; l = l->next) {
        layer_update_totals(l);
        total += l->total_area;
    }

    fmt_area(total, ro.unit, area, sizeof area);
    printf("geosum (libgeom %s) %s\n", geom_version(), argv[optind]);
    printf("%d layers, %d features, %d rings, %d vertices, %s\n\n", db.nlayers, st.features,
           st.rings, st.vertices, area);

    rc = report_layers(stdout, &db, &ro);
    if (rc == 0 && ro.containment)
        rc = report_containment(stdout, &db, &ro);

    geodb_destroy(&db);
    return rc == 0 ? 0 : 1;
}
