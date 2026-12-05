/* arena.h - bump allocator for the memory of one source
 *
 * Everything a source needs for its whole life (its ring, encoder and slot
 * tables, totals) is carved from one block, so it stays together in memory
 * and is released in one go.  Allocations are ARENA_ALIGN aligned and
 * zeroed; there is no individual free.
 */
#ifndef ARENA_H
#define ARENA_H

#include <stddef.h>

#define ARENA_ALIGN	16u

struct arena {
	const char *name;
	unsigned char *base;
	size_t size;
	size_t used;
	unsigned allocs;
};

void arena_init(struct arena *a, const char *name, size_t size);
void *arena_alloc(struct arena *a, size_t n);
void *arena_calloc(struct arena *a, size_t count, size_t size);
size_t arena_left(const struct arena *a);
void arena_free(struct arena *a);

#endif
