#include "metrics.h"

#include <pthread.h>
#include <stdlib.h>
#include <string.h>

struct metric {
	char name[48];
	int kind;
	int64_t value;
	/* histogram */
	int64_t *samples;
	unsigned window;
	unsigned next;
	uint64_t seen;
	/* gauge */
	gauge_fn fn;
	void *arg;
};

struct metrics {
	pthread_mutex_t lock;
	struct metric items[METRICS_MAX];
	unsigned n;
};

struct metrics *metrics_new(void)
{
	struct metrics *m = calloc(1, sizeof *m);
	if (m)
		pthread_mutex_init(&m->lock, NULL);
	return m;
}

void metrics_free(struct metrics *m)
{
	if (!m)
		return;
	for (unsigned i = 0; i < m->n; i++)
		free(m->items[i].samples);
	pthread_mutex_destroy(&m->lock);
	free(m);
}

static int add_metric(struct metrics *m, const char *name, int kind)
{
	int id = -1;
	pthread_mutex_lock(&m->lock);
	if (m->n < METRICS_MAX && strlen(name) < sizeof m->items[0].name) {
		id = (int)m->n++;
		struct metric *x = &m->items[id];
		memset(x, 0, sizeof *x);
		strcpy(x->name, name);
		x->kind = kind;
	}
	pthread_mutex_unlock(&m->lock);
	return id;
}

int metrics_counter(struct metrics *m, const char *name)
{
	return add_metric(m, name, 'c');
}

int metrics_histogram(struct metrics *m, const char *name, unsigned window)
{
	int64_t *samples = calloc(window ? window : 1, sizeof *samples);
	if (!samples)
		return -1;
	int id = add_metric(m, name, 'h');
	if (id < 0) {
		free(samples);
		return -1;
	}
	pthread_mutex_lock(&m->lock);
	m->items[id].samples = samples;
	m->items[id].window = window ? window : 1;
	pthread_mutex_unlock(&m->lock);
	return id;
}

int metrics_gauge(struct metrics *m, const char *name, gauge_fn fn, void *arg)
{
	int id = add_metric(m, name, 'g');
	if (id < 0)
		return -1;
	pthread_mutex_lock(&m->lock);
	m->items[id].fn = fn;
	m->items[id].arg = arg;
	pthread_mutex_unlock(&m->lock);
	return id;
}

void metrics_add(struct metrics *m, int id, int64_t delta)
{
	if (id < 0)
		return;
	pthread_mutex_lock(&m->lock);
	m->items[id].value += delta;
	pthread_mutex_unlock(&m->lock);
}

void metrics_observe(struct metrics *m, int id, int64_t sample)
{
	if (id < 0)
		return;
	pthread_mutex_lock(&m->lock);
	struct metric *x = &m->items[id];
	x->samples[x->next] = sample;
	x->next = (x->next + 1) % x->window;
	x->seen++;
	x->value++;
	pthread_mutex_unlock(&m->lock);
}

static int cmp_i64(const void *a, const void *b)
{
	int64_t x = *(const int64_t *)a, y = *(const int64_t *)b;
	return x < y ? -1 : x > y;
}

static void percentiles(const struct metric *x, struct metric_value *v)
{
	unsigned n = x->seen < x->window ? (unsigned)x->seen : x->window;
	if (n == 0)
		return;
	int64_t *tmp = malloc(n * sizeof *tmp);
	if (!tmp)
		return;
	memcpy(tmp, x->samples, n * sizeof *tmp);
	qsort(tmp, n, sizeof *tmp, cmp_i64);
	v->p50 = tmp[(n - 1) * 50 / 100];
	v->p90 = tmp[(n - 1) * 90 / 100];
	v->p99 = tmp[(n - 1) * 99 / 100];
	v->max = tmp[n - 1];
	free(tmp);
}

void metrics_snapshot(struct metrics *m, struct metrics_snapshot *out)
{
	memset(out, 0, sizeof *out);
	pthread_mutex_lock(&m->lock);
	for (unsigned i = 0; i < m->n; i++) {
		const struct metric *x = &m->items[i];
		struct metric_value *v = &out->v[out->n++];
		v->name = x->name;
		v->kind = x->kind;
		switch (x->kind) {
		case 'c':
			v->value = x->value;
			break;
		case 'h':
			v->value = x->value;
			percentiles(x, v);
			break;
		case 'g':
			v->value = x->fn ? x->fn(x->arg) : 0;
			break;
		}
	}
	pthread_mutex_unlock(&m->lock);
}

const struct metric_value *snapshot_find(const struct metrics_snapshot *s,
					 const char *name)
{
	for (unsigned i = 0; i < s->n; i++)
		if (strcmp(s->v[i].name, name) == 0)
			return &s->v[i];
	return NULL;
}

int64_t snapshot_get(const struct metrics_snapshot *s, const char *name)
{
	const struct metric_value *v = snapshot_find(s, name);
	return v ? v->value : 0;
}
