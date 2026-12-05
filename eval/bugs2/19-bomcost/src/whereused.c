#include <stdlib.h>
#include <string.h>

#include "util.h"
#include "whereused.h"

struct hit {
	uint32_t part;
	unsigned depth;		/* levels between the finished good and the part */
	unsigned paths;
};

static const struct pidx *cmp_ix;

static int by_pn(const void *a, const void *b)
{
	const struct hit *x = a, *y = b;

	return strcmp(cmp_ix->v[x->part].pn, cmp_ix->v[y->part].pn);
}

int whereused_print(FILE *out, const struct bom_graph *g, const struct pidx *ix, const struct plan *pl,
                    const char *pn)
{
	const struct pidx_entry *e = pidx_find(ix, pn);
	unsigned *depth, *paths;
	uint32_t *queue;
	size_t head = 0, tail = 0, nhits = 0;
	struct hit *hits;

	if (e == NULL)
		return -1;
	depth = xcalloc(g->nparts, sizeof *depth);
	paths = xcalloc(g->nparts, sizeof *paths);
	queue = xmalloc(g->nparts * sizeof *queue);
	hits = xmalloc(g->nparts * sizeof *hits);

	/*
	 * Breadth first through the parents: every part above this one, queued
	 * once, at its smallest distance.  The number of distinct paths is
	 * counted afterwards, parents after children (by low-level code).
	 */
	queue[tail++] = (uint32_t)(e - ix->v);
	depth[queue[0]] = 1;
	while (head < tail) {
		uint32_t c = queue[head++];

		for (uint32_t k = g->parent_start[c]; k < g->parent_start[c + 1]; k++) {
			uint32_t p = g->parent[k];

			if (depth[p] == 0) {
				depth[p] = depth[c] + 1;
				queue[tail++] = p;
			}
		}
	}
	paths[queue[0]] = 1;
	for (unsigned lvl = g->llc[queue[0]]; lvl-- > 0;) {
		for (size_t i = 0; i < tail; i++) {
			uint32_t p = queue[i];

			if (g->llc[p] != lvl)
				continue;
			for (uint32_t k = g->child_start[p]; k < g->child_start[p + 1]; k++)
				if (depth[g->child[k]] != 0)
					paths[p] += paths[g->child[k]];
		}
	}
	for (size_t i = 1; i < tail; i++) {
		uint32_t p = queue[i];

		if (ix->v[p].kind == KIND_FINISHED && ix->v[p].status != 'O') {
			hits[nhits].part = p;
			hits[nhits].depth = depth[p] - 1;
			hits[nhits].paths = paths[p];
			nhits++;
		}
	}
	cmp_ix = ix;
	qsort(hits, nhits, sizeof *hits, by_pn);

	fprintf(out, "where used: %s  %s  (kind %c, level %u)\n", e->pn, e->desc, e->kind,
	        (unsigned)g->llc[e - ix->v]);
	for (size_t i = 0; i < nhits; i++) {
		const struct pidx_entry *f = &ix->v[hits[i].part];
		const struct family *fam = family_get(pl, f->family);

		fprintf(out, "  %-12s  %-4s %-36s  %u level%s down, %u path%s\n", f->pn, fam ? fam->code : "??",
		        f->desc, hits[i].depth, hits[i].depth == 1 ? "" : "s", hits[i].paths,
		        hits[i].paths == 1 ? "" : "s");
	}
	fprintf(out, "%zu finished good%s\n", nhits, nhits == 1 ? "" : "s");
	free(depth);
	free(paths);
	free(queue);
	free(hits);
	return (int)nhits;
}
