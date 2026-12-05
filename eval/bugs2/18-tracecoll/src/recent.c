/* recent.c - the last few events of a channel */
#include "recent.h"

#include <string.h>

#include "util.h"

void recent_init(struct recent *r)
{
	memset(r, 0, sizeof(*r));
}

void recent_push(struct recent *r, uint64_t t, uint32_t seq, int32_t value)
{
	struct recent_ent *e = &r->e[r->pos & (RECENT_LEN - 1)];

	e->t = t;
	e->seq = seq;
	e->value = value;
	r->pos++;
}

unsigned recent_count(const struct recent *r)
{
	return r->pos < RECENT_LEN ? r->pos : RECENT_LEN;
}

const struct recent_ent *recent_get(const struct recent *r, unsigned age)
{
	if (age >= recent_count(r))
		die("recent: age %u out of range", age);
	return &r->e[(r->pos - 1 - age) & (RECENT_LEN - 1)];
}

int64_t recent_mean_x100(const struct recent *r)
{
	unsigned n = recent_count(r), i;
	int64_t sum = 0;

	if (n == 0)
		return 0;
	for (i = 0; i < n; i++)
		sum += recent_get(r, i)->value;
	sum *= 100;
	if (sum >= 0)
		return (sum + n / 2) / n;
	return -((-sum + n / 2) / n);
}
