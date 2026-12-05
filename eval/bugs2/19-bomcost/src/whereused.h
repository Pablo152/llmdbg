/*
 * Where-used: the finished goods that contain a part, directly or through
 * subassemblies and kits.
 */
#ifndef WHEREUSED_H
#define WHEREUSED_H

#include <stdio.h>

#include "levels.h"
#include "partidx.h"
#include "plan.h"

/* Prints the where-used list of `pn`; returns the number of finished goods found, -1 if no such part. */
int whereused_print(FILE *out, const struct bom_graph *g, const struct pidx *ix, const struct plan *pl,
                    const char *pn);

#endif
