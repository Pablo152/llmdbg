/* msgfmt.h - expand message templates into payload text */
#ifndef MSGFMT_H
#define MSGFMT_H

#include <stddef.h>

#include "rng.h"

struct tmpl_group {
	const char *name;
	const char *const *tmpl;
	unsigned n;
};

struct word_list {
	char tag;
	const char *const *words;
	unsigned n;
};

extern const struct tmpl_group tmpl_groups[];
extern const unsigned tmpl_groups_len;
extern const struct word_list word_lists[];
extern const unsigned word_lists_len;

/* Expand tmpl into out (at most cap bytes, not terminated); returns the
 * length.  Placeholders take their values from r. */
size_t msg_expand(char *out, size_t cap, const char *tmpl, struct rng *r);

/* Index of the template group with this name; dies if there is none. */
unsigned msg_group(const char *name);

/* Expand a random template of the group. */
size_t msg_pick(char *out, size_t cap, unsigned group, struct rng *r);

#endif
