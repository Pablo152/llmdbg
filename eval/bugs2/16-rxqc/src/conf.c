/*
 * conf.c - network configuration file.
 *
 *   # comment
 *   network NAME
 *   limits
 *       completeness 99.5
 *       mp 0.65
 *   station HOLM
 *       receiver XR-3
 *       antenna XRA-110 NONE
 *
 * Keys belong to the last section header.  Unknown keys are errors, so
 * that a misspelt limit is not silently ignored.
 */
#include <ctype.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "conf.h"
#include "util.h"

#define MAX_LINE 256
#define MAX_TOKENS 4

enum section {
	SEC_NONE,
	SEC_LIMITS,
	SEC_STATION,
};

void conf_init(struct conf *c)
{
	memset(c, 0, sizeof *c);
	snprintf(c->name, sizeof c->name, "%s", "unnamed network");
	c->lim.completeness = 99.0;
	c->lim.mp = 0.80;
	c->lim.slips = 5.0;
	c->lim.cn0 = 35.0;
	c->lim.offset = 1.0;
	c->lim.interruptions = 10;
}

void conf_free(struct conf *c)
{
	free(c->st);
	free(c->path);
	c->st = NULL;
	c->path = NULL;
	c->nst = c->cap = 0;
}

const struct conf_station *conf_find(const struct conf *c, const char *code)
{
	size_t i;

	for (i = 0; i < c->nst; i++)
		if (strcmp(c->st[i].code, code) == 0)
			return &c->st[i];
	return NULL;
}

static int split_line(char *s, char **tok, int max)
{
	int n = 0;

	for (;;) {
		while (isspace((unsigned char)*s))
			s++;
		if (*s == '\0' || *s == '#')
			break;
		if (n == max)
			return -1;
		tok[n++] = s;
		while (*s && !isspace((unsigned char)*s) && *s != '#')
			s++;
		if (*s == '#') {
			*s = '\0';
			break;
		}
		if (*s)
			*s++ = '\0';
	}
	return n;
}

static int parse_double(const char *s, double lo, double hi, double *out)
{
	char *end;
	double v;

	errno = 0;
	v = strtod(s, &end);
	if (errno || end == s || *end != '\0' || v < lo || v > hi)
		return -1;
	*out = v;
	return 0;
}

static int set_str(char *dst, size_t n, const char *val)
{
	if (strlen(val) >= n)
		return -1;
	memcpy(dst, val, strlen(val) + 1);
	return 0;
}

static int limit_key(struct conf_limits *l, char **tok, int ntok)
{
	double v;

	if (ntok != 2)
		return -1;
	if (strcmp(tok[0], "completeness") == 0)
		return parse_double(tok[1], 0.0, 100.0, &l->completeness);
	if (strcmp(tok[0], "mp") == 0)
		return parse_double(tok[1], 0.0, 100.0, &l->mp);
	if (strcmp(tok[0], "slips") == 0)
		return parse_double(tok[1], 0.0, 1000.0, &l->slips);
	if (strcmp(tok[0], "cn0") == 0)
		return parse_double(tok[1], 0.0, 70.0, &l->cn0);
	if (strcmp(tok[0], "offset") == 0)
		return parse_double(tok[1], 0.0, 1e4, &l->offset);
	if (strcmp(tok[0], "interruptions") == 0) {
		if (parse_double(tok[1], 0.0, 1e6, &v) < 0 || v != (double)(u32)v)
			return -1;
		l->interruptions = (u32)v;
		return 0;
	}
	return -1;
}

static int station_key(struct conf_station *s, char **tok, int ntok)
{
	if (strcmp(tok[0], "antenna") == 0) {
		if (ntok < 2 || ntok > 3)
			return -1;
		if (set_str(s->antenna, sizeof s->antenna, tok[1]) < 0)
			return -1;
		return set_str(s->radome, sizeof s->radome, ntok == 3 ? tok[2] : "NONE");
	}
	if (ntok != 2)
		return -1;
	if (strcmp(tok[0], "receiver") == 0)
		return set_str(s->receiver, sizeof s->receiver, tok[1]);
	if (strcmp(tok[0], "number") == 0)
		return set_str(s->number, sizeof s->number, tok[1]);
	if (strcmp(tok[0], "firmware") == 0)
		return set_str(s->firmware, sizeof s->firmware, tok[1]);
	return -1;
}

static struct conf_station *new_station(struct conf *c, const char *code, int line)
{
	struct conf_station *s;

	if (c->nst == c->cap) {
		c->cap = c->cap ? 2 * c->cap : 8;
		c->st = xrealloc(c->st, c->cap * sizeof *c->st);
	}
	s = &c->st[c->nst++];
	memset(s, 0, sizeof *s);
	snprintf(s->code, sizeof s->code, "%s", code);
	s->line = line;
	return s;
}

int conf_load(struct conf *c, const char *path)
{
	char line[MAX_LINE], *tok[MAX_TOKENS];
	enum section sec = SEC_NONE;
	struct conf_station *cur = NULL;
	FILE *fp;
	int lineno = 0, ntok, err = 0;

	fp = fopen(path, "r");
	if (!fp) {
		warnx("%s: %s", path, strerror(errno));
		return -1;
	}
	c->path = xstrdup(path);
	while (fgets(line, sizeof line, fp)) {
		lineno++;
		if (!strchr(line, '\n') && !feof(fp)) {
			warnx("%s:%d: line too long", path, lineno);
			err = 1;
			break;
		}
		ntok = split_line(line, tok, MAX_TOKENS);
		if (ntok == 0)
			continue;
		if (ntok < 0) {
			warnx("%s:%d: too many words", path, lineno);
			err = 1;
			continue;
		}
		if (strcmp(tok[0], "network") == 0 && ntok == 2) {
			snprintf(c->name, sizeof c->name, "%s", tok[1]);
			sec = SEC_NONE;
		} else if (strcmp(tok[0], "limits") == 0 && ntok == 1) {
			sec = SEC_LIMITS;
		} else if (strcmp(tok[0], "station") == 0 && ntok == 2) {
			if (strlen(tok[1]) != 4 || conf_find(c, tok[1])) {
				warnx("%s:%d: bad or repeated station code '%s'", path, lineno,
				      tok[1]);
				err = 1;
				sec = SEC_NONE;
				continue;
			}
			cur = new_station(c, tok[1], lineno);
			sec = SEC_STATION;
		} else if (sec == SEC_LIMITS) {
			if (limit_key(&c->lim, tok, ntok) < 0) {
				warnx("%s:%d: bad limit '%s'", path, lineno, tok[0]);
				err = 1;
			}
		} else if (sec == SEC_STATION) {
			if (station_key(cur, tok, ntok) < 0) {
				warnx("%s:%d: bad station entry '%s'", path, lineno, tok[0]);
				err = 1;
			}
		} else {
			warnx("%s:%d: '%s' outside a section", path, lineno, tok[0]);
			err = 1;
		}
	}
	if (ferror(fp)) {
		warnx("%s: read error", path);
		err = 1;
	}
	fclose(fp);
	return err ? -1 : 0;
}
