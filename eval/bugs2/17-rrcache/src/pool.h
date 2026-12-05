/* Slab allocators.
 *
 * struct pool hands out fixed-size objects carved from large slabs.  Freed
 * objects go on a LIFO free list (the link lives in the first word of the
 * object) and are handed out again before the slab is extended, so the
 * allocation sequence is a pure function of the alloc/free sequence.
 * Objects returned by pool_alloc are zero-filled.
 *
 * struct mpool is a set of pools for variable-size data (records, names),
 * one per size class.  The caller passes the size again when freeing.
 */
#ifndef RRC_POOL_H
#define RRC_POOL_H

#include <stddef.h>
#include <stdint.h>

struct slab;

struct pool {
	const char *name;
	size_t objsize;            /* rounded up to POOL_ALIGN */
	size_t per_slab;
	void *free_list;
	unsigned char *bump, *bump_end;
	struct slab *slabs;
	size_t nslabs;
	size_t live, peak;
	unsigned long nalloc, nfree;
};

#define POOL_ALIGN 8

void pool_init(struct pool *p, const char *name, size_t objsize, size_t per_slab);
void *pool_alloc(struct pool *p);
void pool_free(struct pool *p, void *obj);
void pool_destroy(struct pool *p);

#define MPOOL_NCLASS 9

struct mpool {
	const char *name;
	struct pool cls[MPOOL_NCLASS];
	size_t bytes;              /* sum of class sizes of live blocks */
};

void mpool_init(struct mpool *m, const char *name);
void *mpool_alloc(struct mpool *m, size_t n);
void mpool_free(struct mpool *m, void *ptr, size_t n);
void mpool_destroy(struct mpool *m);
size_t mpool_class_size(size_t n);     /* 0 if n is too large */
size_t mpool_live(const struct mpool *m);

#endif
