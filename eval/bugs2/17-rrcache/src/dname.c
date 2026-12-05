#include "dname.h"
#include "util.h"

#include <stdio.h>
#include <string.h>

void dname_root(struct dname *d)
{
	d->len = 1;
	d->nlabels = 0;
	d->wire[0] = 0;
}

int dname_is_root(const struct dname *d)
{
	return d->nlabels == 0;
}

/* Text to canonical wire form.  Accepts an optional trailing dot, "\."
 * and "\DDD" escapes; folds ASCII upper case to lower case. */
int dname_from_text(struct dname *d, const char *text)
{
	uint8_t label[DNAME_MAXLABEL];
	unsigned llen = 0, pos = 0, nlabels = 0;
	const char *s = text;

	if (s[0] == '.' && s[1] == '\0') {
		dname_root(d);
		return 0;
	}
	if (*s == '\0' || *s == '.')
		return -1;
	for (;;) {
		int c = (unsigned char)*s;
		if (c == '\0' || c == '.') {
			if (llen == 0) {
				if (c == '\0' && s > text && s[-1] == '.')
					break;
				return -1;
			}
			if (pos + 1 + llen + 1 > DNAME_MAXLEN)
				return -1;
			d->wire[pos++] = (uint8_t)llen;
			memcpy(d->wire + pos, label, llen);
			pos += llen;
			nlabels++;
			llen = 0;
			if (c == '\0')
				break;
			s++;
			continue;
		}
		if (c == '\\') {
			s++;
			if (ascii_isdigit(s[0]) && ascii_isdigit(s[1]) && ascii_isdigit(s[2])) {
				c = (s[0] - '0') * 100 + (s[1] - '0') * 10 + (s[2] - '0');
				if (c > 255)
					return -1;
				s += 3;
			} else if (*s != '\0') {
				c = (unsigned char)*s++;
			} else {
				return -1;
			}
		} else {
			if (c <= ' ' || c >= 0x7f)
				return -1;
			s++;
		}
		if (llen == DNAME_MAXLABEL)
			return -1;
		label[llen++] = (uint8_t)ascii_lower(c);
	}
	d->wire[pos++] = 0;
	d->len = (uint8_t)pos;
	d->nlabels = (uint8_t)nlabels;
	return 0;
}

int dname_from_wire(struct dname *d, const uint8_t *wire, size_t avail)
{
	size_t pos = 0;
	unsigned nlabels = 0;

	for (;;) {
		if (pos >= avail || pos >= DNAME_MAXLEN)
			return -1;
		unsigned l = wire[pos];
		if (l == 0)
			break;
		if (l > DNAME_MAXLABEL || pos + 1 + l >= avail || pos + 1 + l >= DNAME_MAXLEN)
			return -1;
		d->wire[pos] = (uint8_t)l;
		for (unsigned i = 1; i <= l; i++)
			d->wire[pos + i] = (uint8_t)ascii_lower(wire[pos + i]);
		pos += 1 + l;
		nlabels++;
	}
	d->wire[pos++] = 0;
	d->len = (uint8_t)pos;
	d->nlabels = (uint8_t)nlabels;
	return 0;
}

size_t dname_wire_len(const uint8_t *wire)
{
	size_t pos = 0;

	while (wire[pos] != 0)
		pos += 1 + wire[pos];
	return pos + 1;
}

size_t dname_to_text(char *buf, size_t n, const uint8_t *wire)
{
	size_t o = 0, pos = 0;

	if (n == 0)
		return 0;
	if (wire[0] == 0) {
		if (n > 1)
			buf[o++] = '.';
		buf[o] = '\0';
		return o;
	}
	while (wire[pos] != 0) {
		unsigned l = wire[pos++];
		if (o > 0 && o + 1 < n)
			buf[o++] = '.';
		for (unsigned i = 0; i < l; i++, pos++) {
			int c = wire[pos];
			char esc[5];
			const char *out = esc;
			if (c == '.' || c == '\\') {
				esc[0] = '\\';
				esc[1] = (char)c;
				esc[2] = '\0';
			} else if (c <= ' ' || c >= 0x7f) {
				snprintf(esc, sizeof esc, "\\%03d", c);
			} else {
				esc[0] = (char)c;
				esc[1] = '\0';
			}
			for (; *out && o + 1 < n; out++)
				buf[o++] = *out;
		}
	}
	buf[o] = '\0';
	return o;
}

const char *dname_str(const struct dname *d, char *buf, size_t n)
{
	dname_to_text(buf, n, d->wire);
	return buf;
}

void dname_parent(struct dname *out, const struct dname *in)
{
	if (in->nlabels == 0) {
		dname_root(out);
		return;
	}
	unsigned skip = 1u + in->wire[0];
	memmove(out->wire, in->wire + skip, in->len - skip);
	out->len = (uint8_t)(in->len - skip);
	out->nlabels = (uint8_t)(in->nlabels - 1);
}

void dname_suffix(struct dname *out, const struct dname *in, unsigned nlabels)
{
	struct dname tmp = *in;

	while (tmp.nlabels > nlabels)
		dname_parent(&tmp, &tmp);
	*out = tmp;
}

int dname_equal(const struct dname *a, const struct dname *b)
{
	return a->len == b->len && memcmp(a->wire, b->wire, a->len) == 0;
}

const uint8_t *dname_label(const struct dname *d, unsigned idx, unsigned *len)
{
	size_t pos = 0;

	for (unsigned i = 0; i < idx && d->wire[pos] != 0; i++)
		pos += 1 + d->wire[pos];
	*len = d->wire[pos];
	return d->wire + pos + 1;
}

/* RFC 4034 section 6.1: compare from the rightmost label. */
int dname_canon_cmp(const struct dname *a, const struct dname *b)
{
	unsigned ia = a->nlabels, ib = b->nlabels;

	while (ia > 0 && ib > 0) {
		unsigned la, lb;
		const uint8_t *pa = dname_label(a, ia - 1, &la);
		const uint8_t *pb = dname_label(b, ib - 1, &lb);
		unsigned m = la < lb ? la : lb;
		int r = memcmp(pa, pb, m);
		if (r != 0)
			return r < 0 ? -1 : 1;
		if (la != lb)
			return la < lb ? -1 : 1;
		ia--;
		ib--;
	}
	if (ia == ib)
		return 0;
	return ia < ib ? -1 : 1;
}

uint32_t dname_hash(const uint8_t *wire, size_t len)
{
	return crc32c(0x9e3779b9u, wire, len);
}
