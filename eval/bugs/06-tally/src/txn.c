#include "txn.h"

#include <ctype.h>
#include <stdlib.h>
#include <string.h>

static const char *const reason_names[RR_COUNT] = {
	[RR_NONE] = "-",
	[RR_DAMAGED] = "DAMAGED",
	[RR_WRONG_ITEM] = "WRONG_ITEM",
	[RR_NOT_NEEDED] = "NOT_NEEDED",
	[RR_PRICE_MATCH] = "PRICE_MATCH",
	[RR_OTHER] = "OTHER",
};

const char *txn_reason_name(enum refund_reason r)
{
	return r < RR_COUNT ? reason_names[r] : "?";
}

/* Copies the next field into buf; returns a pointer past it or NULL. */
static const char *field(const char *s, char *buf, size_t cap)
{
	while (*s == ' ' || *s == '\t')
		s++;
	size_t n = 0;
	while (*s && *s != ' ' && *s != '\t' && *s != '\n' && *s != '\r') {
		if (n + 1 >= cap)
			return NULL;
		buf[n++] = *s++;
	}
	buf[n] = '\0';
	return n ? s : NULL;
}

static int parse_int(const char *s, int64_t *out)
{
	char *end;
	if (!isdigit((unsigned char)*s) && *s != '-')
		return -1;
	long long v = strtoll(s, &end, 10);
	if (*end)
		return -1;
	*out = v;
	return 0;
}

int txn_parse(const char *line, struct txn *t)
{
	char f[32];
	const char *p = line;

	memset(t, 0, sizeof *t);

	if (!(p = field(p, f, sizeof f)) || parse_int(f, &t->when))
		return -1;

	if (!(p = field(p, f, sizeof f)) || f[0] != 'S' || !isdigit((unsigned char)f[1]))
		return -1;
	t->store = (unsigned)strtoul(f + 1, NULL, 10);
	if (t->store == 0 || t->store > 999)
		return -1;

	if (!(p = field(p, f, sizeof f)))
		return -1;
	if (strcmp(f, "SALE") == 0)
		t->kind = TX_SALE;
	else if (strcmp(f, "REFUND") == 0)
		t->kind = TX_REFUND;
	else if (strcmp(f, "VOID") == 0)
		t->kind = TX_VOID;
	else
		return -1;

	if (!(p = field(p, f, sizeof f)) || parse_int(f, &t->amount) || t->amount < 0)
		return -1;

	if (!(p = field(p, t->currency, sizeof t->currency)) || strlen(t->currency) != 3)
		return -1;

	if (!(p = field(p, t->receipt, sizeof t->receipt)))
		return -1;

	t->reason = RR_NONE;
	if (t->kind == TX_REFUND) {
		if (!field(p, f, sizeof f))
			return -1;
		t->reason = RR_OTHER;
		for (int r = RR_DAMAGED; r < RR_COUNT; r++)
			if (strcmp(f, reason_names[r]) == 0)
				t->reason = (enum refund_reason)r;
	}
	return 0;
}
