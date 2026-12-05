/* conf.c - capture configuration file */
#include "conf.h"

#include <ctype.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "catalog.h"
#include "ring.h"
#include "util.h"

#define MAX_TOKENS	16
#define LINE_MAX_LEN	512

struct line {
	const char *path;
	int no;
	char *tok[MAX_TOKENS];
	int ntok;
};

static _Noreturn void bad(const struct line *l, const char *what, const char *arg)
{
	die("%s:%d: %s%s%s", l->path, l->no, what, arg ? ": " : "", arg ? arg : "");
}

void conf_defaults(struct conf *c)
{
	memset(c, 0, sizeof(*c));
	c->path = "(defaults)";
	strlcpy_(c->title, "capture", sizeof(c->title));
	c->ring_size = 64 * 1024;
	c->events = 100000;
}

int conf_parse_count(const char *s, int binary, uint64_t *out)
{
	uint64_t v = 0, mult = 1;
	int digits = 0;

	if (s[0] == '0' && (s[1] == 'x' || s[1] == 'X')) {
		char *end;

		errno = 0;
		v = strtoull(s + 2, &end, 16);
		if (errno != 0 || end == s + 2 || *end != '\0')
			return -1;
		*out = v;
		return 0;
	}
	for (; *s != '\0'; s++) {
		if (*s == '_' && digits > 0)
			continue;
		if (!isdigit((unsigned char)*s))
			break;
		if (v > (UINT64_MAX - 9) / 10)
			return -1;
		v = v * 10 + (uint64_t)(*s - '0');
		digits++;
	}
	if (digits == 0)
		return -1;
	switch (*s) {
	case '\0':
		break;
	case 'k':
	case 'K':
		mult = binary ? 1024 : 1000;
		s++;
		break;
	case 'm':
	case 'M':
		mult = binary ? 1024 * 1024 : 1000 * 1000;
		s++;
		break;
	default:
		return -1;
	}
	if (*s != '\0' || v > UINT64_MAX / mult)
		return -1;
	*out = v * mult;
	return 0;
}

/* Split a line into tokens in place.  "..." quotes a token; # starts a
 * comment outside quotes. */
static void tokenize(struct line *l, char *s)
{
	l->ntok = 0;
	for (;;) {
		char *start;

		while (*s == ' ' || *s == '\t' || *s == '\r' || *s == '\n')
			s++;
		if (*s == '\0' || *s == '#')
			return;
		if (l->ntok == MAX_TOKENS)
			bad(l, "too many words", NULL);
		if (*s == '"') {
			start = ++s;
			while (*s != '\0' && *s != '"')
				s++;
			if (*s != '"')
				bad(l, "unterminated string", NULL);
		} else {
			start = s;
			while (*s != '\0' && *s != ' ' && *s != '\t' &&
			       *s != '\r' && *s != '\n' && *s != '#')
				s++;
		}
		l->tok[l->ntok++] = start;
		if (*s == '\0')
			return;
		if (*s == '#') {
			*s = '\0';
			return;
		}
		*s++ = '\0';
	}
}

static uint64_t number(const struct line *l, const char *s, int binary)
{
	uint64_t v;

	if (conf_parse_count(s, binary, &v) != 0)
		bad(l, "not a number", s);
	return v;
}

static int valid_name(const char *s)
{
	size_t n = strlen(s), i;

	if (n == 0 || n >= FRAME_NAME_MAX)
		return 0;
	for (i = 0; i < n; i++)
		if (!isalnum((unsigned char)s[i]) && s[i] != '-' && s[i] != '_')
			return 0;
	return 1;
}

static void parse_source(struct conf *c, const struct line *l)
{
	struct conf_source *cs;
	int i, have_profile = 0, have_seed = 0;
	unsigned k;

	if (l->ntok < 2)
		bad(l, "source needs a name", NULL);
	if (c->nsrc == CONF_MAX_SOURCES)
		bad(l, "too many sources", NULL);
	if (!valid_name(l->tok[1]))
		bad(l, "bad source name", l->tok[1]);
	for (k = 0; k < c->nsrc; k++)
		if (strcmp(c->src[k].name, l->tok[1]) == 0)
			bad(l, "duplicate source", l->tok[1]);
	cs = &c->src[c->nsrc];
	memset(cs, 0, sizeof(*cs));
	strlcpy_(cs->name, l->tok[1], sizeof(cs->name));
	cs->line = l->no;
	for (i = 2; i < l->ntok; i++) {
		char *eq = strchr(l->tok[i], '=');
		const char *key = l->tok[i], *val;

		if (eq == NULL)
			bad(l, "expected key=value", l->tok[i]);
		*eq = '\0';
		val = eq + 1;
		if (strcmp(key, "profile") == 0) {
			if (catalog_find(val) == NULL)
				bad(l, "unknown profile", val);
			strlcpy_(cs->profile, val, sizeof(cs->profile));
			have_profile = 1;
		} else if (strcmp(key, "seed") == 0) {
			cs->seed = number(l, val, 0);
			have_seed = 1;
		} else if (strcmp(key, "events") == 0) {
			uint64_t n = number(l, val, 0);

			if (n == 0 || n > UINT32_MAX - 1)
				bad(l, "bad event count", val);
			cs->events = (uint32_t)n;
		} else {
			bad(l, "unknown source attribute", key);
		}
	}
	if (!have_profile || !have_seed)
		bad(l, "source needs profile= and seed=", NULL);
	c->nsrc++;
}

static void parse_line(struct conf *c, struct line *l)
{
	const char *kw = l->tok[0];

	if (strcmp(kw, "source") == 0) {
		parse_source(c, l);
		return;
	}
	if (l->ntok != 2)
		bad(l, "expected one value after", kw);
	if (strcmp(kw, "title") == 0) {
		if (strlen(l->tok[1]) >= sizeof(c->title))
			bad(l, "title too long", NULL);
		strlcpy_(c->title, l->tok[1], sizeof(c->title));
	} else if (strcmp(kw, "ring") == 0) {
		uint64_t n = number(l, l->tok[1], 1);

		if (!is_pow2(n) || n < RING_MIN_SIZE || n > RING_MAX_SIZE)
			bad(l, "ring size must be a power of two from 4k to 16m",
			    l->tok[1]);
		c->ring_size = (size_t)n;
	} else if (strcmp(kw, "events") == 0) {
		uint64_t n = number(l, l->tok[1], 0);

		if (n == 0 || n > UINT32_MAX - 1)
			bad(l, "bad event count", l->tok[1]);
		c->events = (uint32_t)n;
	} else {
		bad(l, "unknown keyword", kw);
	}
}

void conf_load(struct conf *c, const char *path)
{
	char buf[LINE_MAX_LEN];
	struct line l;
	FILE *f = fopen(path, "r");

	if (f == NULL)
		die("%s: %s", path, strerror(errno));
	c->path = path;
	c->nsrc = 0;
	l.path = path;
	l.no = 0;
	while (fgets(buf, sizeof(buf), f) != NULL) {
		l.no++;
		if (strchr(buf, '\n') == NULL && !feof(f))
			bad(&l, "line too long", NULL);
		tokenize(&l, buf);
		if (l.ntok > 0)
			parse_line(c, &l);
	}
	if (ferror(f))
		die("%s: read error", path);
	fclose(f);
	if (c->nsrc == 0)
		die("%s: no sources", path);
}

uint32_t conf_events(const struct conf *c, unsigned i)
{
	return c->src[i].events ? c->src[i].events : c->events;
}
