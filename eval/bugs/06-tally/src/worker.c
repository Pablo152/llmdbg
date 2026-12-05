#include "worker.h"
#include "txn.h"

#include <string.h>

static void account(struct worker *w, const struct txn *t)
{
	int64_t cents;

	if (fx_to_cents(w->fx, t->currency, t->amount, &cents) < 0) {
		w->unknown_currency++;
		return;
	}
	struct store *s = stores_get(w->stores, t->store);
	if (!s) {
		w->malformed++;
		return;
	}

	w->count++;
	switch (t->kind) {
	case TX_SALE:
		store_add_sale(s, cents);
		w->sales++;
		w->net += cents;
		break;
	case TX_REFUND:
		returns_apply(w->returns, s, t, cents);
		w->refunds++;
		w->net -= cents;
		break;
	case TX_VOID:
		store_add_void(s);
		w->voids++;
		break;
	}
}

static void process_batch(struct worker *w, const struct batch *b)
{
	const char *p = b->text;
	const char *end = b->text + b->len;
	char line[256];

	while (p < end) {
		const char *nl = memchr(p, '\n', (size_t)(end - p));
		size_t n = nl ? (size_t)(nl - p) : (size_t)(end - p);
		w->lines++;
		if (n == 0 || p[0] == '#') {
			/* blank line or comment */
		} else if (n >= sizeof line) {
			w->malformed++;
		} else {
			struct txn t;
			memcpy(line, p, n);
			line[n] = '\0';
			if (txn_parse(line, &t) == 0)
				account(w, &t);
			else
				w->malformed++;
		}
		p += n + 1;
	}
	w->batches++;
}

static void *worker_main(void *arg)
{
	struct worker *w = arg;
	struct batch *b;

	/* everyone starts together once the queue has been primed */
	pthread_barrier_wait(w->start);

	while ((b = queue_pop(w->q)) != NULL) {
		process_batch(w, b);
		batch_free(b);
	}
	return NULL;
}

int worker_start(struct worker *w)
{
	return pthread_create(&w->thread, NULL, worker_main, w);
}

int worker_join(struct worker *w)
{
	return pthread_join(w->thread, NULL);
}
