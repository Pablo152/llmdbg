/* catalog.c - source profiles and their channels */
#include "catalog.h"

#include <string.h>

#include "msgfmt.h"
#include "util.h"

const struct profile *catalog_find(const char *name)
{
	unsigned i;

	for (i = 0; i < profiles_len; i++)
		if (strcmp(profiles[i].name, name) == 0)
			return &profiles[i];
	return NULL;
}

static void check_chan(const struct profile *p, const struct chan_def *d)
{
	const char *why = NULL;

	if (d->weight == 0)
		why = "weight is zero";
	else if (d->burst == 0)
		why = "burst length is zero";
	else if (strlen(d->name) >= 32)
		why = "name is too long";
	switch (d->vmodel) {
	case VM_LATENCY:
		if (d->a < 0 || d->b <= 0 || d->c < 0 || d->c > 1000)
			why = "bad latency parameters";
		break;
	case VM_GAUGE:
	case VM_SIZE:
	case VM_RATIO:
		if (d->a < 0 || d->b <= d->a)
			why = "bad range";
		break;
	case VM_COUNT:
		if (d->a <= 0)
			why = "bad increment";
		break;
	case VM_CODE:
		if (d->a < 0 || (unsigned)d->a >= code_sets_len)
			why = "unknown code set";
		break;
	default:
		why = "unknown value model";
	}
	switch (d->pmodel) {
	case PM_NONE:
		break;
	case PM_TEXT:
	case PM_TAGS:
		if (d->parg >= tmpl_groups_len)
			why = "unknown template group";
		break;
	case PM_SAMPLES:
		if (d->parg == 0 || d->parg > CATALOG_MAX_SAMPLES)
			why = "bad sample count";
		break;
	case PM_BLOB:
		if (d->parg < 2 || d->parg > CATALOG_MAX_BLOB_KIB)
			why = "bad blob size";
		break;
	default:
		why = "unknown payload model";
	}
	if (why != NULL)
		die("catalog: %s/%s: %s", p->name, d->name, why);
}

void catalog_validate(void)
{
	unsigned i, j, k;

	for (i = 0; i < profiles_len; i++) {
		const struct profile *p = &profiles[i];

		if (p->nchan == 0 || p->nchan > 64)
			die("catalog: profile %s has %u channels", p->name, p->nchan);
		for (j = 0; j < p->nchan; j++) {
			check_chan(p, &p->chans[j]);
			for (k = 0; k < j; k++)
				if (strcmp(p->chans[k].name, p->chans[j].name) == 0)
					die("catalog: %s: channel %s twice",
					    p->name, p->chans[j].name);
		}
	}
	for (i = 0; i < code_sets_len; i++)
		if (code_sets[i].n == 0)
			die("catalog: code set %s is empty", code_sets[i].name);
}

const char *vmodel_name(unsigned m)
{
	static const char *const names[] = {
		"latency", "gauge", "count", "size", "ratio", "code",
	};

	return m < ARRAY_LEN(names) ? names[m] : "?";
}

const char *pmodel_name(unsigned m)
{
	static const char *const names[] = {
		"none", "text", "tags", "samples", "blob",
	};

	return m < ARRAY_LEN(names) ? names[m] : "?";
}

unsigned catalog_name_width(const struct profile *p)
{
	unsigned i, w = 0;

	for (i = 0; i < p->nchan; i++) {
		unsigned n = (unsigned)strlen(p->chans[i].name);

		if (n > w)
			w = n;
	}
	return w;
}
