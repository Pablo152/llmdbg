#include <stdlib.h>
#include <string.h>

#include "levels.h"
#include "util.h"

struct edge {
	uint32_t parent;
	uint32_t child;
};

struct edge_walk {
	const struct pidx *ix;
	struct edge *v;
	size_t n, cap;
	size_t reference;
	const struct pidx_entry *last_parent;
	char last_parent_pn[PN_LEN + 1];
};

static int add_edge(const struct bom_rec *b, void *arg)
{
	struct edge_walk *w = arg;
	char pn[PN_LEN + 1];
	const struct pidx_entry *c;

	if (b->flags & BOMF_REFERENCE) {
		w->reference++;
		return PCAT_NEXT;
	}
	/* lines of one parent are consecutive */
	field_str(pn, b->parent, sizeof b->parent);
	if (w->last_parent == NULL || strcmp(pn, w->last_parent_pn) != 0) {
		w->last_parent = pidx_find(w->ix, pn);
		if (w->last_parent == NULL)
			die("bill of materials for unknown part %s", pn);
		strcpy(w->last_parent_pn, pn);
	}
	field_str(pn, b->comp, sizeof b->comp);
	c = pidx_find(w->ix, pn);
	if (c == NULL)
		die("%s: line %u: unknown component %s", w->last_parent_pn, b->seq, pn);
	if (w->n == w->cap) {
		w->cap = w->cap ? w->cap * 2 : 4096;
		w->v = xrealloc(w->v, w->cap * sizeof *w->v);
	}
	w->v[w->n].parent = (uint32_t)(w->last_parent - w->ix->v);
	w->v[w->n].child = (uint32_t)(c - w->ix->v);
	w->n++;
	return PCAT_NEXT;
}

/* compressed adjacency lists, one direction */
static void build_lists(const struct edge *e, size_t ne, size_t nparts, int by_parent, uint32_t **start,
                        uint32_t **list)
{
	uint32_t *s = xcalloc(nparts + 1, sizeof *s);
	uint32_t *l = xmalloc((ne ? ne : 1) * sizeof *l);
	uint32_t *fill = xcalloc(nparts + 1, sizeof *fill);

	for (size_t i = 0; i < ne; i++)
		s[(by_parent ? e[i].parent : e[i].child) + 1]++;
	for (size_t i = 0; i < nparts; i++)
		s[i + 1] += s[i];
	for (size_t i = 0; i < ne; i++) {
		uint32_t from = by_parent ? e[i].parent : e[i].child;
		uint32_t to = by_parent ? e[i].child : e[i].parent;

		l[s[from] + fill[from]++] = to;
	}
	free(fill);
	*start = s;
	*list = l;
}

/*
 * Low-level codes by Kahn's algorithm: a part is placed once all its
 * parents are, one level below the deepest of them.
 */
static void compute_llc(struct bom_graph *g, const struct pidx *ix)
{
	uint32_t *pending = xcalloc(g->nparts ? g->nparts : 1, sizeof *pending);
	uint32_t *queue = xmalloc((g->nparts ? g->nparts : 1) * sizeof *queue);
	size_t head = 0, tail = 0;

	for (size_t i = 0; i < g->nparts; i++) {
		pending[i] = g->parent_start[i + 1] - g->parent_start[i];
		if (pending[i] == 0)
			queue[tail++] = (uint32_t)i;
	}
	while (head < tail) {
		uint32_t p = queue[head++];

		for (uint32_t k = g->child_start[p]; k < g->child_start[p + 1]; k++) {
			uint32_t c = g->child[k];

			if (g->llc[c] < g->llc[p] + 1)
				g->llc[c] = (uint16_t)(g->llc[p] + 1);
			if (g->llc[c] > g->max_llc)
				g->max_llc = g->llc[c];
			if (--pending[c] == 0)
				queue[tail++] = c;
		}
	}
	if (tail != g->nparts) {
		for (size_t i = 0; i < g->nparts; i++)
			if (pending[i] != 0)
				die("bill of materials cycle through %s", ix->v[i].pn);
	}
	free(pending);
	free(queue);
}

void graph_build(struct bom_graph *g, struct db *db, const struct pidx *ix)
{
	struct edge_walk w;
	int rc;

	memset(g, 0, sizeof *g);
	memset(&w, 0, sizeof w);
	w.ix = ix;
	rc = db_bom_scan(db, add_edge, &w);
	if (rc != 0)
		die("%s: reading bills of materials: %s", db->path, pcat_strerror(rc));
	g->nparts = ix->n;
	g->edges = w.n;
	g->reference_lines = w.reference;
	build_lists(w.v, w.n, ix->n, 1, &g->child_start, &g->child);
	build_lists(w.v, w.n, ix->n, 0, &g->parent_start, &g->parent);
	free(w.v);
	g->llc = xcalloc(ix->n ? ix->n : 1, sizeof *g->llc);
	compute_llc(g, ix);
	for (size_t i = 0; i < ix->n; i++)
		if (ix->v[i].kind == KIND_KIT && g->llc[i] > g->max_kit_llc)
			g->max_kit_llc = g->llc[i];
}

/*
 * The pass over the part table, the bills of materials down to the deepest
 * kit (kits are exploded in place; everything else has been costed by the
 * time the finished goods are), and the price list of a component priced
 * there.
 */
unsigned graph_nesting(const struct bom_graph *g)
{
	return 1 + g->max_kit_llc + 1;
}

void graph_free(struct bom_graph *g)
{
	free(g->child_start);
	free(g->child);
	free(g->parent_start);
	free(g->parent);
	free(g->llc);
	memset(g, 0, sizeof *g);
}
