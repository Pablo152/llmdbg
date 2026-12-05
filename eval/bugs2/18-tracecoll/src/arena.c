/* arena.c - bump allocator for the memory of one source */
#include "arena.h"

#include <stdlib.h>
#include <string.h>

#include "util.h"

void arena_init(struct arena *a, const char *name, size_t size)
{
	size = (size + 63) & ~(size_t)63;
	a->name = name;
	a->base = xaligned(64, size);
	a->size = size;
	a->used = 0;
	a->allocs = 0;
}

void *arena_alloc(struct arena *a, size_t n)
{
	size_t take = (n + ARENA_ALIGN - 1) & ~(size_t)(ARENA_ALIGN - 1);
	void *p;

	if (n == 0 || take > a->size - a->used)
		die("arena %s: cannot allocate %zu bytes (%zu of %zu used)",
		    a->name, n, a->used, a->size);
	p = a->base + a->used;
	a->used += take;
	a->allocs++;
	memset(p, 0, take);
	return p;
}

void *arena_calloc(struct arena *a, size_t count, size_t size)
{
	if (size != 0 && count > (size_t)-1 / size)
		die("arena %s: allocation too large", a->name);
	return arena_alloc(a, count * size);
}

size_t arena_left(const struct arena *a)
{
	return a->size - a->used;
}

void arena_free(struct arena *a)
{
	free(a->base);
	a->base = NULL;
	a->size = 0;
	a->used = 0;
}
