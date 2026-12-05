#include "logline.h"
#include "timeutil.h"

#include <ctype.h>
#include <stdlib.h>
#include <string.h>

static const struct {
	const char *name;
	enum method m;
} method_table[] = {
	{ "GET", M_GET },
	{ "HEAD", M_HEAD },
	{ "POST", M_POST },
	{ "PUT", M_PUT },
	{ "DELETE", M_DELETE },
	{ "PATCH", M_PATCH },
	{ "OPTIONS", M_OPTIONS },
};

const char *method_name(enum method m)
{
	for (size_t i = 0; i < sizeof method_table / sizeof method_table[0]; i++)
		if (method_table[i].m == m)
			return method_table[i].name;
	return "OTHER";
}

static enum method lookup_method(const char *s)
{
	for (size_t i = 0; i < sizeof method_table / sizeof method_table[0]; i++)
		if (strcmp(method_table[i].name, s) == 0)
			return method_table[i].m;
	return M_OTHER;
}

/* Cuts the next space-delimited token out of *p. */
static char *next_token(char **p)
{
	char *s = *p;
	while (*s == ' ')
		s++;
	if (*s == '\0')
		return NULL;
	char *t = s;
	while (*s && *s != ' ')
		s++;
	if (*s)
		*s++ = '\0';
	*p = s;
	return t;
}

/*
 * Cuts a double-quoted field out of *p.  nginx escapes '"' inside quoted
 * fields as \x22, so a plain scan for the closing quote is enough; a
 * backslash is still allowed to escape the next character for logs written
 * by other servers.
 */
static char *next_quoted(char **p)
{
	char *s = *p;
	while (*s == ' ')
		s++;
	if (*s != '"')
		return NULL;
	char *start = ++s;
	char *w = s;
	while (*s && *s != '"') {
		if (*s == '\\' && s[1])
			s++;
		*w++ = *s++;
	}
	if (*s != '"')
		return NULL;
	*w = '\0';
	*p = s + 1;
	return start;
}

static int parse_uint(const char *s, uint64_t *out)
{
	if (!isdigit((unsigned char)*s))
		return -1;
	char *end;
	unsigned long long v = strtoull(s, &end, 10);
	if (*end != '\0')
		return -1;
	*out = v;
	return 0;
}

/* "0.042" -> 42.  Anything past three decimals is rounded. */
static int parse_seconds_ms(const char *s, uint32_t *out)
{
	uint64_t whole = 0, frac = 0;
	int fd = 0;

	if (!isdigit((unsigned char)*s))
		return -1;
	while (isdigit((unsigned char)*s))
		whole = whole * 10 + (uint64_t)(*s++ - '0');
	if (*s == '.') {
		s++;
		while (isdigit((unsigned char)*s)) {
			if (fd < 4) {
				frac = frac * 10 + (uint64_t)(*s - '0');
				fd++;
			}
			s++;
		}
	}
	if (*s != '\0' && *s != '\n' && *s != '\r')
		return -1;
	while (fd < 4) {
		frac *= 10;
		fd++;
	}
	uint64_t ms = whole * 1000 + (frac + 5) / 10;
	if (ms > UINT32_MAX)
		ms = UINT32_MAX;
	*out = (uint32_t)ms;
	return 0;
}

int logline_parse(char *buf, struct logline *out, const char **why)
{
	char *p = buf;
	char *tok;

	size_t n = strlen(buf);
	while (n > 0 && (buf[n - 1] == '\n' || buf[n - 1] == '\r'))
		buf[--n] = '\0';

	memset(out, 0, sizeof *out);

	if (!(tok = next_token(&p))) {
		*why = "empty line";
		return -1;
	}
	out->client = tok;

	/* ident and authuser, both normally "-" */
	if (!next_token(&p) || !next_token(&p)) {
		*why = "truncated before timestamp";
		return -1;
	}

	while (*p == ' ')
		p++;
	if (*p != '[') {
		*why = "missing timestamp";
		return -1;
	}
	const char *end;
	out->when = parse_clf_time(p + 1, &end);
	if (out->when < 0 || *end != ']') {
		*why = "bad timestamp";
		return -1;
	}
	p = (char *)end + 1;

	char *req = next_quoted(&p);
	if (!req) {
		*why = "bad request field";
		return -1;
	}
	char *rp = req;
	char *m = next_token(&rp);
	char *target = next_token(&rp);
	char *proto = next_token(&rp);
	if (!m || !target) {
		*why = "bad request line";
		return -1;
	}
	out->method = lookup_method(m);
	out->target = target;
	out->proto = proto ? proto : "HTTP/0.9";

	uint64_t v;
	if (!(tok = next_token(&p)) || parse_uint(tok, &v) || v < 100 || v > 599) {
		*why = "bad status";
		return -1;
	}
	out->status = (int)v;

	if (!(tok = next_token(&p))) {
		*why = "missing size";
		return -1;
	}
	if (strcmp(tok, "-") == 0)
		out->bytes = 0;
	else if (parse_uint(tok, &out->bytes)) {
		*why = "bad size";
		return -1;
	}

	out->referer = next_quoted(&p);
	out->agent = next_quoted(&p);
	if (!out->referer || !out->agent) {
		*why = "bad referer or user agent";
		return -1;
	}

	tok = next_token(&p);
	if (!tok) {
		out->ms = 0;
	} else if (parse_seconds_ms(tok, &out->ms)) {
		*why = "bad request time";
		return -1;
	}
	return 0;
}
