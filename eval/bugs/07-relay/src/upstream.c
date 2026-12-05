#include "upstream.h"
#include "clock.h"

#include <stdatomic.h>
#include <stdlib.h>

struct upstream {
	int64_t latency_us;
	atomic_uint_fast64_t fetches;
};

struct upstream *upstream_new(int64_t latency_us)
{
	struct upstream *u = calloc(1, sizeof *u);
	if (u) {
		u->latency_us = latency_us;
		atomic_init(&u->fetches, 0);
	}
	return u;
}

void upstream_free(struct upstream *u)
{
	free(u);
}

static uint64_t fnv64(const char *s)
{
	uint64_t h = 1469598103934665603ull;
	while (*s) {
		h ^= (unsigned char)*s++;
		h *= 1099511628211ull;
	}
	return h;
}

size_t upstream_fetch(struct upstream *u, const char *path, void *buf,
		      size_t cap)
{
	uint64_t h = fnv64(path);
	size_t len = 512 + (size_t)(h % 12288);
	unsigned char *p = buf;
	uint64_t x = h | 1;

	sleep_us(u->latency_us);
	for (size_t i = 0; i < len && i < cap; i++) {
		x ^= x << 13;
		x ^= x >> 7;
		x ^= x << 17;
		p[i] = (unsigned char)x;
	}
	atomic_fetch_add(&u->fetches, 1);
	return len;
}

uint64_t upstream_fetches(struct upstream *u)
{
	return atomic_load(&u->fetches);
}
