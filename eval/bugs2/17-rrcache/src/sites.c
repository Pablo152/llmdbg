#include "sites.h"
#include "util.h"

#include <stdlib.h>
#include <string.h>

void sites_init(struct sites *s)
{
	s->nbuckets = 256;
	s->buckets = xcalloc(s->nbuckets, sizeof *s->buckets);
	s->count = 0;
	s->other = xcalloc(1, sizeof *s->other);
	dname_root(&s->other->name);
}

void sites_free(struct sites *s)
{
	for (size_t i = 0; i < s->nbuckets; i++) {
		struct site *e = s->buckets[i];
		while (e != NULL) {
			struct site *next = e->hnext;
			free(e);
			e = next;
		}
	}
	free(s->buckets);
	free(s->other);
	s->buckets = NULL;
	s->other = NULL;
	s->count = 0;
}

static int suffix_known(const struct dname *suffix)
{
	uint32_t h = dname_hash(suffix->wire, suffix->len);
	char text[DNAME_TEXTMAX];

	dname_to_text(text, sizeof text, suffix->wire);
	for (unsigned i = h % suffix_slots, n = 0; n < suffix_slots;
	     i = (i + 1) % suffix_slots, n++) {
		const struct suffix_entry *e = &suffix_table[i];
		if (e->name == NULL)
			return 0;
		if (e->hash == h && e->nlabels == suffix->nlabels && strcmp(e->name, text) == 0)
			return 1;
	}
	return 0;
}

/* Number of labels of the longest public suffix that is a proper suffix
 * of name, or 0 if there is none. */
unsigned suffix_labels(const struct dname *name)
{
	struct dname cand;

	for (unsigned k = name->nlabels > 0 ? name->nlabels - 1u : 0; k >= 1; k--) {
		dname_suffix(&cand, name, k);
		if (suffix_known(&cand))
			return k;
	}
	return 0;
}

static void sites_grow(struct sites *s)
{
	size_t nb = s->nbuckets * 2;
	struct site **b = xcalloc(nb, sizeof *b);

	for (size_t i = 0; i < s->nbuckets; i++) {
		struct site *e = s->buckets[i];
		while (e != NULL) {
			struct site *next = e->hnext;
			size_t j = e->hash & (nb - 1);
			e->hnext = b[j];
			b[j] = e;
			e = next;
		}
	}
	free(s->buckets);
	s->buckets = b;
	s->nbuckets = nb;
}

struct site *site_for(struct sites *s, const struct dname *name)
{
	unsigned k = suffix_labels(name);
	struct dname reg;

	if (k == 0)
		return s->other;
	dname_suffix(&reg, name, k + 1);
	uint32_t h = dname_hash(reg.wire, reg.len);
	for (struct site *e = s->buckets[h & (s->nbuckets - 1)]; e != NULL; e = e->hnext)
		if (e->hash == h && dname_equal(&e->name, &reg))
			return e;
	if (s->count + 1 > s->nbuckets)
		sites_grow(s);
	struct site *e = xcalloc(1, sizeof *e);
	e->name = reg;
	e->hash = h;
	size_t j = h & (s->nbuckets - 1);
	e->hnext = s->buckets[j];
	s->buckets[j] = e;
	s->count++;
	return e;
}

struct site **sites_list(const struct sites *s, size_t *n)
{
	struct site **v = xmalloc((s->count + 1) * sizeof *v);
	size_t k = 0;

	for (size_t i = 0; i < s->nbuckets; i++)
		for (struct site *e = s->buckets[i]; e != NULL; e = e->hnext)
			v[k++] = e;
	v[k++] = s->other;
	*n = k;
	return v;
}
