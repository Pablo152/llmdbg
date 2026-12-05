#ifndef LOGSTAT_STRTAB_H
#define LOGSTAT_STRTAB_H

#include <stdint.h>

/*
 * An append-only string table.  Each distinct string gets a dense id,
 * starting at 0, in order of first appearance.
 */
struct strtab {
	char **names;
	uint32_t count;
	uint32_t cap;
	uint32_t *slots;   /* open addressing; holds id + 1, 0 when empty */
	uint32_t nslots;   /* power of two */
};

void strtab_init(struct strtab *t);
void strtab_free(struct strtab *t);

/* Returns the id of s, adding it if needed.  Aborts on allocation failure. */
uint32_t strtab_intern(struct strtab *t, const char *s);

/* Returns the id of s, or -1 if it has not been seen. */
int64_t strtab_find(const struct strtab *t, const char *s);

static inline const char *strtab_name(const struct strtab *t, uint32_t id)
{
	return id < t->count ? t->names[id] : "?";
}

#endif
