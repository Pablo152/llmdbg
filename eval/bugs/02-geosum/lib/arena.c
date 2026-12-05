#include "arena.h"

#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#define ARENA_ALIGN 16

struct arena_block {
    struct arena_block *next;
    size_t size;
    size_t used;
    unsigned char data[];
};

static size_t round_up(size_t n)
{
    return (n + ARENA_ALIGN - 1) & ~(size_t)(ARENA_ALIGN - 1);
}

void arena_init(struct arena *a, size_t block_size)
{
    memset(a, 0, sizeof *a);
    a->block_size = block_size ? block_size : 65536;
}

static struct arena_block *new_block(struct arena *a, size_t need)
{
    size_t size = a->block_size;
    struct arena_block *b;

    if (need > size)
        size = round_up(need);
    b = malloc(sizeof *b + size + ARENA_ALIGN);
    if (!b)
        return NULL;
    b->size = size;
    b->used = 0;
    /* keep data[] 16-byte aligned regardless of the header size */
    b->used = round_up((uintptr_t)b->data) - (uintptr_t)b->data;
    b->next = a->head;
    a->head = b;
    a->nblocks++;
    return b;
}

void *arena_alloc(struct arena *a, size_t size)
{
    struct arena_block *b = a->head;
    void *p;

    size = round_up(size ? size : 1);
    if (!b || b->size - b->used < size) {
        b = new_block(a, size);
        if (!b)
            return NULL;
    }
    p = b->data + b->used;
    b->used += size;
    a->used_total += size;
    return p;
}

void *arena_calloc(struct arena *a, size_t n, size_t size)
{
    void *p;
    if (size && n > SIZE_MAX / size)
        return NULL;
    p = arena_alloc(a, n * size);
    if (p)
        memset(p, 0, n * size);
    return p;
}

char *arena_strdup(struct arena *a, const char *s)
{
    size_t n = strlen(s) + 1;
    char *p = arena_alloc(a, n);
    if (p)
        memcpy(p, s, n);
    return p;
}

void arena_destroy(struct arena *a)
{
    struct arena_block *b = a->head, *next;
    while (b) {
        next = b->next;
        free(b);
        b = next;
    }
    memset(a, 0, sizeof *a);
}
