#include "source.h"

#include <errno.h>
#include <stdlib.h>
#include <string.h>

static void *xrealloc(void *p, size_t n)
{
	p = realloc(p, n);
	if (!p) {
		fprintf(stderr, "tally: out of memory\n");
		exit(2);
	}
	return p;
}

/* splitmix64: the generator is reseeded per batch so that batch contents
 * do not depend on which thread asks for them or when. */
static uint64_t mix(uint64_t *s)
{
	uint64_t z = (*s += 0x9e3779b97f4a7c15ull);
	z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
	z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
	return z ^ (z >> 31);
}

static unsigned pick(uint64_t *s, unsigned n)
{
	return (unsigned)(mix(s) % n);
}

static const char *const currencies[] = { "EUR", "EUR", "EUR", "EUR", "GBP", "USD", "CHF", "SEK", "DKK", "NOK" };
static const char *const reasons[] = { "DAMAGED", "WRONG_ITEM", "NOT_NEEDED", "PRICE_MATCH", "OTHER" };

static struct batch *generate(struct source *src)
{
	if (src->gen_done >= src->gen_total)
		return NULL;
	uint64_t n = src->gen_total - src->gen_done;
	if (n > src->batch_lines)
		n = src->batch_lines;

	uint64_t state = src->seed * 1000003u + src->seq;
	struct batch *b = calloc(1, sizeof *b);
	size_t cap = (size_t)n * 64 + 64;
	b->text = xrealloc(NULL, cap);
	b->seq = src->seq++;

	/* a trading day starting 2024-03-12 08:00 UTC */
	int64_t t0 = 1710230400 + (int64_t)(src->gen_done * 43200 / src->gen_total);
	for (uint64_t i = 0; i < n; i++) {
		unsigned store = 1 + pick(&state, src->nstores);
		unsigned k = pick(&state, 100);
		const char *kind = k < 84 ? "SALE" : k < 96 ? "REFUND" : "VOID";
		int64_t amount = 99 + (int64_t)pick(&state, 25000);
		if (pick(&state, 20) == 0)
			amount *= 10;
		const char *cur = currencies[pick(&state, sizeof currencies / sizeof currencies[0])];
		unsigned rcpt = (unsigned)(src->gen_done + i) * 7u % 9999991u;
		int len;
		if (kind[0] == 'R')
			len = snprintf(b->text + b->len, cap - b->len,
				       "%lld S%02u %s %lld %s R%02u-%07u %s\n",
				       (long long)(t0 + (int64_t)i / 8), store, kind,
				       (long long)amount, cur, store, rcpt,
				       reasons[pick(&state, 5)]);
		else
			len = snprintf(b->text + b->len, cap - b->len,
				       "%lld S%02u %s %lld %s R%02u-%07u\n",
				       (long long)(t0 + (int64_t)i / 8), store, kind,
				       (long long)amount, cur, store, rcpt);
		b->len += (size_t)len;
		b->lines++;
	}
	src->gen_done += n;
	return b;
}

static struct batch *read_files(struct source *src)
{
	struct batch *b = NULL;
	size_t cap = 0;
	char *line = NULL;
	size_t lcap = 0;

	while (src->cur < src->npaths) {
		if (!src->f) {
			src->f = fopen(src->paths[src->cur], "r");
			if (!src->f) {
				fprintf(stderr, "tally: %s: %s\n", src->paths[src->cur],
					strerror(errno));
				exit(2);
			}
		}
		ssize_t len;
		while ((len = getline(&line, &lcap, src->f)) > 0) {
			if (!b) {
				b = calloc(1, sizeof *b);
				b->seq = src->seq++;
			}
			if (b->len + (size_t)len + 1 > cap) {
				cap = (b->len + (size_t)len + 1) * 2;
				b->text = xrealloc(b->text, cap);
			}
			memcpy(b->text + b->len, line, (size_t)len);
			b->len += (size_t)len;
			if (line[len - 1] != '\n')
				b->text[b->len++] = '\n';
			if (++b->lines == src->batch_lines) {
				free(line);
				return b;
			}
		}
		fclose(src->f);
		src->f = NULL;
		src->cur++;
	}
	free(line);
	return b;
}

struct batch *source_next(struct source *src)
{
	return src->npaths ? read_files(src) : generate(src);
}
