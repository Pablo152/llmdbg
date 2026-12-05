/* End-of-run consistency audit of the cache structures. */
#ifndef RRC_AUDIT_H
#define RRC_AUDIT_H

#include <stdio.h>

#include "cache.h"

/* Checks every invariant the cache relies on and prints one line per
 * problem (at most AUDIT_MAX_REPORT) followed by a summary line.
 * Returns the number of problems found. */
unsigned long cache_audit(struct cache *c, FILE *out);

#define AUDIT_MAX_REPORT 20

#endif
