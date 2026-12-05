/* alias.c - Walker's alias method for weighted choice
 *
 * Column i of the table is chosen uniformly; it yields i itself with
 * probability cut[i] / total and other[i] otherwise.  Built in O(n) with
 * Vose's small/large work lists, using integer arithmetic only so that the
 * table, and therefore every draw, is the same on every machine.
 */
#include "alias.h"

#include <stdlib.h>

#include "util.h"

void alias_build(struct alias *a, const uint32_t *weight, unsigned n)
{
	uint64_t *scaled;
	unsigned *small, *large;
	unsigned ns = 0, nl = 0;
	uint64_t total = 0;
	unsigned i;

	if (n == 0 || n > 0xffff)
		die("alias: bad table size %u", n);
	for (i = 0; i < n; i++) {
		if (weight[i] == 0)
			die("alias: weight %u is zero", i);
		total += weight[i];
	}
	if (total >= (1u << 31))
		die("alias: weights too large");

	a->n = n;
	a->total = (uint32_t)total;
	a->cut = xcalloc(n, sizeof(*a->cut));
	a->other = xcalloc(n, sizeof(*a->other));
	scaled = xcalloc(n, sizeof(*scaled));
	small = xcalloc(n, sizeof(*small));
	large = xcalloc(n, sizeof(*large));

	/* Column i holds weight[i] * n in units where a full column is total. */
	for (i = 0; i < n; i++) {
		scaled[i] = (uint64_t)weight[i] * n;
		if (scaled[i] < total)
			small[ns++] = i;
		else
			large[nl++] = i;
	}
	while (ns > 0 && nl > 0) {
		unsigned s = small[--ns];
		unsigned l = large[--nl];

		a->cut[s] = (uint32_t)scaled[s];
		a->other[s] = (uint16_t)l;
		/* Column l gives away what column s lacks. */
		scaled[l] -= total - scaled[s];
		if (scaled[l] < total)
			small[ns++] = l;
		else
			large[nl++] = l;
	}
	while (nl > 0) {
		unsigned l = large[--nl];

		a->cut[l] = a->total;
		a->other[l] = (uint16_t)l;
	}
	while (ns > 0) {
		unsigned s = small[--ns];

		a->cut[s] = a->total;
		a->other[s] = (uint16_t)s;
	}
	free(scaled);
	free(small);
	free(large);
}

unsigned alias_pick(const struct alias *a, struct rng *r)
{
	unsigned col = rng_below(r, a->n);

	if (rng_below(r, a->total) < a->cut[col])
		return col;
	return a->other[col];
}

void alias_free(struct alias *a)
{
	free(a->cut);
	free(a->other);
	a->cut = NULL;
	a->other = NULL;
	a->n = 0;
}
