/* Per-site accounting.  A site is the registrable domain of a name: the
 * longest matching public suffix plus one label ("shop.example.co.uk" ->
 * "example.co.uk").  Sites live until the end of the run. */
#ifndef RRC_SITES_H
#define RRC_SITES_H

#include <stddef.h>
#include <stdint.h>

#include "dname.h"
#include "nref.h"

struct suffix_entry {
	const char *name;
	uint8_t nlabels;
	uint32_t hash;
};

extern const unsigned suffix_slots;
extern const struct suffix_entry suffix_table[];

struct site {
	struct site *hnext;
	struct dname name;
	uint32_t hash;
	unsigned long queries;
	unsigned long hits;
	unsigned long negs;
	unsigned long stored;
	unsigned long evicted;
	unsigned long names;       /* cached names currently attributed to the site */
	unsigned long sets;        /* cached rrsets currently owned under the site */
	unsigned long bytes;
	struct nref hot;           /* the site's most queried cached name */
	uint32_t hot_hits;
};

struct sites {
	struct site **buckets;
	size_t nbuckets;
	size_t count;
	struct site *other;        /* names with no recognised suffix */
};

void sites_init(struct sites *s);
void sites_free(struct sites *s);
unsigned suffix_labels(const struct dname *name);
struct site *site_for(struct sites *s, const struct dname *name);
/* All sites in a newly allocated array, unsorted; *n receives the count. */
struct site **sites_list(const struct sites *s, size_t *n);

#endif
