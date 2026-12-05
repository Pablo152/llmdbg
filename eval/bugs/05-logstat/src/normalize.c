#include "normalize.h"

#include <ctype.h>
#include <string.h>

static int hexval(int c)
{
	if (c >= '0' && c <= '9')
		return c - '0';
	c = tolower(c);
	if (c >= 'a' && c <= 'f')
		return c - 'a' + 10;
	return -1;
}

static int unreserved(int c)
{
	return isalnum(c) || c == '-' || c == '.' || c == '_' || c == '~';
}

static int all_digits(const char *s, size_t n)
{
	if (n == 0)
		return 0;
	for (size_t i = 0; i < n; i++)
		if (!isdigit((unsigned char)s[i]))
			return 0;
	return 1;
}

static int is_uuid(const char *s, size_t n)
{
	static const int dash[] = { 8, 13, 18, 23 };
	if (n != 36)
		return 0;
	for (size_t i = 0, d = 0; i < n; i++) {
		if (d < 4 && (int)i == dash[d]) {
			if (s[i] != '-')
				return 0;
			d++;
		} else if (hexval((unsigned char)s[i]) < 0) {
			return 0;
		}
	}
	return 1;
}

static int is_long_hex(const char *s, size_t n)
{
	if (n < 24)
		return 0;
	for (size_t i = 0; i < n; i++)
		if (hexval((unsigned char)s[i]) < 0)
			return 0;
	return 1;
}

/* Appends src[0..n) to out at *len, keeping room for the terminator. */
static void put(char *out, size_t cap, size_t *len, const char *src, size_t n)
{
	if (*len + 1 >= cap)
		return;
	if (n > cap - 1 - *len)
		n = cap - 1 - *len;
	memcpy(out + *len, src, n);
	*len += n;
}

size_t normalize_target(const char *target, char *out, size_t cap)
{
	char path[2048];
	size_t plen = 0;
	const char *s = target;

	if (cap == 0)
		return 0;

	/* absolute-form: skip scheme and authority */
	const char *scheme = strstr(s, "://");
	if (scheme && scheme < strchr(s, '/')) {
		s = strchr(scheme + 3, '/');
		if (!s)
			s = "/";
	}

	/* decode, stop at query or fragment, collapse slashes */
	for (; *s && *s != '?' && *s != '#' && plen + 1 < sizeof path; s++) {
		int c = (unsigned char)*s;
		if (c == '%' && hexval((unsigned char)s[1]) >= 0 &&
		    hexval((unsigned char)s[2]) >= 0) {
			int d = hexval((unsigned char)s[1]) * 16 +
				hexval((unsigned char)s[2]);
			if (unreserved(d)) {
				c = d;
				s += 2;
			}
		}
		if (c == '/' && plen > 0 && path[plen - 1] == '/')
			continue;
		path[plen++] = (char)c;
	}
	if (plen == 0 || path[0] != '/') {
		memmove(path + 1, path, plen < sizeof path - 1 ? plen : sizeof path - 2);
		path[0] = '/';
		plen = plen + 1 < sizeof path ? plen + 1 : sizeof path - 1;
	}
	if (plen > 1 && path[plen - 1] == '/')
		plen--;
	path[plen] = '\0';

	/* rewrite segment by segment */
	size_t len = 0;
	const char *p = path;
	while (*p) {
		/* p is at a '/' */
		const char *seg = p + 1;
		const char *e = strchr(seg, '/');
		size_t n = e ? (size_t)(e - seg) : strlen(seg);

		put(out, cap, &len, "/", 1);
		if (all_digits(seg, n))
			put(out, cap, &len, ":id", 3);
		else if (is_uuid(seg, n) || is_long_hex(seg, n))
			put(out, cap, &len, ":hex", 4);
		else
			put(out, cap, &len, seg, n);
		p = seg + n;
	}
	out[len] = '\0';
	return len;
}
