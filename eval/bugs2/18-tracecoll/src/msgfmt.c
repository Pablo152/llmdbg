/* msgfmt.c - expand message templates into payload text */
#include "msgfmt.h"

#include <string.h>

#include "util.h"

struct out {
	char *p;
	size_t len;
	size_t cap;
};

static void put_char(struct out *o, char c)
{
	if (o->len < o->cap)
		o->p[o->len++] = c;
}

static void put_str(struct out *o, const char *s)
{
	while (*s != '\0')
		put_char(o, *s++);
}

static void put_uint(struct out *o, uint32_t v)
{
	char tmp[10];
	int n = 0;

	do {
		tmp[n++] = (char)('0' + v % 10);
		v /= 10;
	} while (v != 0);
	while (n > 0)
		put_char(o, tmp[--n]);
}

static void put_hex(struct out *o, uint32_t v)
{
	static const char digits[] = "0123456789abcdef";
	int shift;

	for (shift = 28; shift >= 0; shift -= 4)
		put_char(o, digits[(v >> shift) & 0xf]);
}

static const struct word_list *find_list(char tag)
{
	unsigned i;

	for (i = 0; i < word_lists_len; i++)
		if (word_lists[i].tag == tag)
			return &word_lists[i];
	die("msgfmt: no word list '%c'", tag);
}

static void put_word(struct out *o, char tag, struct rng *r)
{
	const struct word_list *wl = find_list(tag);

	put_str(o, wl->words[rng_below(r, wl->n)]);
}

/* Durations are mostly short with an occasional slow one. */
static uint32_t duration_ms(struct rng *r)
{
	uint32_t d = 1 + rng_below(r, 40);

	if (rng_chance(r, 50))
		d += rng_below(r, 2000);
	return d;
}

size_t msg_expand(char *buf, size_t cap, const char *tmpl, struct rng *r)
{
	struct out o = { buf, 0, cap };
	const char *s;

	for (s = tmpl; *s != '\0'; s++) {
		if (*s != '%' || s[1] == '\0') {
			put_char(&o, *s);
			continue;
		}
		switch (*++s) {
		case 'u':
			put_uint(&o, rng_below(r, 10000));
			break;
		case 'n':
			put_uint(&o, 1 + rng_below(r, 99));
			break;
		case 'x':
			put_hex(&o, rng_next(r));
			break;
		case 'w':
		case 'p':
		case 't':
			put_word(&o, *s, r);
			break;
		case 'k':
			put_word(&o, 'k', r);
			break;
		case 'i':
			put_str(&o, "10.");
			put_uint(&o, rng_below(r, 4));
			put_char(&o, '.');
			put_uint(&o, rng_below(r, 256));
			put_char(&o, '.');
			put_uint(&o, 1 + rng_below(r, 254));
			break;
		case 'd':
			put_uint(&o, duration_ms(r));
			break;
		case '%':
			put_char(&o, '%');
			break;
		default:
			put_char(&o, '%');
			put_char(&o, *s);
			break;
		}
	}
	return o.len;
}

unsigned msg_group(const char *name)
{
	unsigned i;

	for (i = 0; i < tmpl_groups_len; i++)
		if (strcmp(tmpl_groups[i].name, name) == 0)
			return i;
	die("msgfmt: no template group %s", name);
}

size_t msg_pick(char *buf, size_t cap, unsigned group, struct rng *r)
{
	const struct tmpl_group *g;

	if (group >= tmpl_groups_len)
		die("msgfmt: no template group %u", group);
	g = &tmpl_groups[group];
	return msg_expand(buf, cap, g->tmpl[rng_below(r, g->n)], r);
}
