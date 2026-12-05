#ifndef RELAY_TIER2_H
#define RELAY_TIER2_H

#include <stddef.h>
#include <stdint.h>

/*
 * Second-tier store (in production: the local SSD cache).  Simulated here
 * as an in-memory map whose operations take a configurable time.
 */
struct tier2;

struct tier2 *tier2_new(int64_t write_us, int64_t read_us);
void tier2_free(struct tier2 *t);

void tier2_put(struct tier2 *t, const char *key, const void *data, size_t len);

/* Returns 1 and copies up to cap bytes if present, 0 otherwise. */
int tier2_get(struct tier2 *t, const char *key, void *buf, size_t cap,
	      size_t *len);

uint64_t tier2_objects(struct tier2 *t);

#endif
