#ifndef RELAY_UPSTREAM_H
#define RELAY_UPSTREAM_H

#include <stddef.h>
#include <stdint.h>

/*
 * The origin servers behind the relay.  Simulated: an object's size and
 * bytes are a pure function of its path, and every fetch takes
 * `latency_us`.
 */
struct upstream;

struct upstream *upstream_new(int64_t latency_us);
void upstream_free(struct upstream *u);

/* Fetches path into buf (up to cap bytes); returns the object's length. */
size_t upstream_fetch(struct upstream *u, const char *path, void *buf,
		      size_t cap);

uint64_t upstream_fetches(struct upstream *u);

#endif
