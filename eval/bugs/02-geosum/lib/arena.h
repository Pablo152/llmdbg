#ifndef GEOM_ARENA_H
#define GEOM_ARENA_H

#include <stddef.h>

/*
 * Region allocator.  Objects are carved out of large blocks and are only
 * released all at once with arena_destroy().
 */
struct arena_block;

struct arena {
    struct arena_block *head;
    size_t block_size;
    size_t used_total;
    size_t nblocks;
};

void arena_init(struct arena *a, size_t block_size);
void *arena_alloc(struct arena *a, size_t size);
void *arena_calloc(struct arena *a, size_t n, size_t size);
char *arena_strdup(struct arena *a, const char *s);
void arena_destroy(struct arena *a);

#endif
