#include "pool.h"
#include "util.h"

#include <stdlib.h>
#include <string.h>

struct slab {
	struct slab *next;
	size_t nobj;
	unsigned char *mem;
};

static const size_t class_sizes[MPOOL_NCLASS] = {
	16, 32, 48, 64, 96, 128, 192, 256, 320,
};

static const char *const class_names[MPOOL_NCLASS] = {
	"16", "32", "48", "64", "96", "128", "192", "256", "320",
};

void pool_init(struct pool *p, const char *name, size_t objsize, size_t per_slab)
{
	memset(p, 0, sizeof *p);
	p->name = name;
	if (objsize < sizeof(void *))
		objsize = sizeof(void *);
	p->objsize = (objsize + POOL_ALIGN - 1) & ~(size_t)(POOL_ALIGN - 1);
	p->per_slab = per_slab ? per_slab : 256;
}

static void pool_grow(struct pool *p)
{
	struct slab *s = xmalloc(sizeof *s);

	s->nobj = p->per_slab;
	s->mem = xmalloc(p->objsize * s->nobj);
	s->next = p->slabs;
	p->slabs = s;
	p->nslabs++;
	p->bump = s->mem;
	p->bump_end = s->mem + p->objsize * s->nobj;
}

void *pool_alloc(struct pool *p)
{
	void *obj;

	if (p->free_list != NULL) {
		obj = p->free_list;
		p->free_list = *(void **)obj;
	} else {
		if (p->bump == p->bump_end)
			pool_grow(p);
		obj = p->bump;
		p->bump += p->objsize;
	}
	memset(obj, 0, p->objsize);
	p->live++;
	if (p->live > p->peak)
		p->peak = p->live;
	p->nalloc++;
	return obj;
}

void pool_free(struct pool *p, void *obj)
{
	if (obj == NULL)
		return;
	*(void **)obj = p->free_list;
	p->free_list = obj;
	p->live--;
	p->nfree++;
}

void pool_destroy(struct pool *p)
{
	struct slab *s = p->slabs;

	while (s != NULL) {
		struct slab *next = s->next;
		free(s->mem);
		free(s);
		s = next;
	}
	p->slabs = NULL;
	p->free_list = NULL;
	p->bump = p->bump_end = NULL;
	p->nslabs = 0;
	p->live = 0;
}

static int class_of(size_t n)
{
	for (int i = 0; i < MPOOL_NCLASS; i++)
		if (n <= class_sizes[i])
			return i;
	return -1;
}

size_t mpool_class_size(size_t n)
{
	int c = class_of(n);

	return c < 0 ? 0 : class_sizes[c];
}

void mpool_init(struct mpool *m, const char *name)
{
	m->name = name;
	m->bytes = 0;
	for (int i = 0; i < MPOOL_NCLASS; i++) {
		size_t per = 16384 / class_sizes[i];
		pool_init(&m->cls[i], class_names[i], class_sizes[i], per);
	}
}

void *mpool_alloc(struct mpool *m, size_t n)
{
	int c = class_of(n);

	if (c < 0)
		die("%s: block of %zu bytes exceeds the largest size class", m->name, n);
	m->bytes += class_sizes[c];
	return pool_alloc(&m->cls[c]);
}

void mpool_free(struct mpool *m, void *ptr, size_t n)
{
	int c = class_of(n);

	if (ptr == NULL)
		return;
	if (c < 0)
		die("%s: free of %zu-byte block", m->name, n);
	m->bytes -= class_sizes[c];
	pool_free(&m->cls[c], ptr);
}

size_t mpool_live(const struct mpool *m)
{
	size_t n = 0;

	for (int i = 0; i < MPOOL_NCLASS; i++)
		n += m->cls[i].live;
	return n;
}

void mpool_destroy(struct mpool *m)
{
	for (int i = 0; i < MPOOL_NCLASS; i++)
		pool_destroy(&m->cls[i]);
	m->bytes = 0;
}
