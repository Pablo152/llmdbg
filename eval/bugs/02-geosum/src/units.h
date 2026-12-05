#ifndef GEOSUM_UNITS_H
#define GEOSUM_UNITS_H

#include <stddef.h>

enum area_unit { UNIT_AUTO, UNIT_M2, UNIT_HA };

void fmt_grouped(double v, int decimals, char *buf, size_t n);
void fmt_area(double m2, enum area_unit u, char *buf, size_t n);
void fmt_length(double m, char *buf, size_t n);
int parse_area_unit(const char *s, enum area_unit *u);

#endif
