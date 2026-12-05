#include "strtab.h"
#include "util.h"

#include <stdlib.h>
#include <string.h>

/* FNV-1a */
static uint32_t hash_str(const char *s)
{
	uint32_t h = 2166136261u;
	for (; *s; s++) {
		h ^= (unsigned char)*s;
		h *= 16777619u;
	}
	return h;
}

void strtab_init(struct strtab *t)
{
	memset(t, 0, sizeof *t);
	t->nslots = 64;
	t->slots = xcalloc(t->nslots, sizeof *t->slots);
}

void strtab_free(struct strtab *t)
{
	for (uint32_t i = 0; i < t->count; i++)
		free(t->names[i]);
	free(t->names);
	free(t->slots);
	memset(t, 0, sizeof *t);
}

static void rehash(struct strtab *t)
{
	uint32_t n = t->nslots * 2;
	uint32_t *slots = xcalloc(n, sizeof *slots);
	for (uint32_t id = 0; id < t->count; id++) {
		uint32_t i = hash_str(t->names[id]) & (n - 1);
		while (slots[i])
			i = (i + 1) & (n - 1);
		slots[i] = id + 1;
	}
	free(t->slots);
	t->slots = slots;
	t->nslots = n;
}

int64_t strtab_find(const struct strtab *t, const char *s)
{
	uint32_t i = hash_str(s) & (t->nslots - 1);
	while (t->slots[i]) {
		uint32_t id = t->slots[i] - 1;
		if (strcmp(t->names[id], s) == 0)
			return id;
		i = (i + 1) & (t->nslots - 1);
	}
	return -1;
}

uint32_t strtab_intern(struct strtab *t, const char *s)
{
	int64_t found = strtab_find(t, s);
	if (found >= 0)
		return (uint32_t)found;

	if ((t->count + 1) * 4 > t->nslots * 3)
		rehash(t);
	if (t->count == t->cap) {
		t->cap = t->cap ? t->cap * 2 : 32;
		t->names = xrealloc(t->names, t->cap * sizeof *t->names);
	}
	uint32_t id = t->count++;
	t->names[id] = xstrdup(s);

	uint32_t i = hash_str(s) & (t->nslots - 1);
	while (t->slots[i])
		i = (i + 1) & (t->nslots - 1);
	t->slots[i] = id + 1;
	return id;
}
