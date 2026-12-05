#include "rdata.h"
#include "util.h"
#include "wire.h"

#include <stdio.h>
#include <string.h>

static void set_err(char *err, size_t errlen, const char *msg)
{
	if (errlen > 0)
		snprintf(err, errlen, "%s", msg);
}

static int put(struct rdata *rd, const void *p, size_t n)
{
	if ((size_t)rd->len + n > RDATA_MAX)
		return -1;
	memcpy(rd->data + rd->len, p, n);
	rd->len = (uint16_t)(rd->len + n);
	return 0;
}

/* Copy n fixed bytes of rdata. */
static int take(struct rdata *rd, const uint8_t *msg, size_t *pos, size_t end, size_t n)
{
	if (*pos + n > end || put(rd, msg + *pos, n) < 0)
		return -1;
	*pos += n;
	return 0;
}

/* Copy a (possibly compressed) name, expanded and lower-cased. */
static int take_name(struct rdata *rd, const uint8_t *msg, size_t msglen, size_t *pos,
		     size_t end, struct dname *out)
{
	struct dname d;

	if (*pos >= end || wire_name(msg, msglen, pos, &d) < 0 || *pos > end)
		return -1;
	if (out != NULL)
		*out = d;
	return put(rd, d.wire, d.len);
}

static int take_strings(struct rdata *rd, const uint8_t *msg, size_t *pos, size_t end)
{
	int n = 0;

	while (*pos < end) {
		size_t l = msg[*pos];
		if (take(rd, msg, pos, end, 1 + l) < 0)
			return -1;
		n++;
	}
	return n > 0 ? 0 : -1;
}

int rdata_decode(struct rdata *rd, const struct rrtype_info *ti, const uint8_t *msg,
		 size_t msglen, size_t off, uint16_t rdlen, char *err, size_t errlen)
{
	size_t pos = off, end = off + rdlen;
	struct dname target;
	int toff = rdata_target_offset(ti);
	int bad = 0;

	memset(rd, 0, offsetof(struct rdata, data));
	dname_root(&target);
	if (end > msglen) {
		set_err(err, errlen, "rdata runs past the message");
		return -1;
	}
	switch (ti->fmt) {
	case RDF_A:
		bad = rdlen != 4 || take(rd, msg, &pos, end, 4) < 0;
		break;
	case RDF_AAAA:
		bad = rdlen != 16 || take(rd, msg, &pos, end, 16) < 0;
		break;
	case RDF_NAME:
		bad = take_name(rd, msg, msglen, &pos, end, &target) < 0;
		break;
	case RDF_MX:
		bad = take(rd, msg, &pos, end, 2) < 0 ||
		      take_name(rd, msg, msglen, &pos, end, &target) < 0;
		break;
	case RDF_SRV:
		bad = take(rd, msg, &pos, end, 6) < 0 ||
		      take_name(rd, msg, msglen, &pos, end, &target) < 0;
		break;
	case RDF_SVCB:
		bad = take(rd, msg, &pos, end, 2) < 0 ||
		      take_name(rd, msg, msglen, &pos, end, &target) < 0 ||
		      take(rd, msg, &pos, end, end - pos) < 0;
		break;
	case RDF_SOA:
		bad = take_name(rd, msg, msglen, &pos, end, NULL) < 0 ||
		      take_name(rd, msg, msglen, &pos, end, NULL) < 0 ||
		      take(rd, msg, &pos, end, 20) < 0;
		break;
	case RDF_TXT:
		bad = take_strings(rd, msg, &pos, end) < 0;
		break;
	case RDF_CAA:
		bad = rdlen < 2 || (size_t)2 + msg[off + 1] > rdlen ||
		      take(rd, msg, &pos, end, rdlen) < 0;
		break;
	default:
		bad = take(rd, msg, &pos, end, rdlen) < 0;
		break;
	}
	if (bad || pos != end) {
		set_err(err, errlen, "malformed rdata");
		return -1;
	}
	if (toff >= 0 && !dname_is_root(&target)) {
		rd->has_target = 1;
		rd->target_off = (uint8_t)toff;
		rd->target = target;
	}
	return 0;
}

int rdata_target_offset(const struct rrtype_info *ti)
{
	if (!(ti->flags & RRF_TARGET))
		return -1;
	switch (ti->fmt) {
	case RDF_NAME:
		return 0;
	case RDF_MX:
	case RDF_SVCB:
		return 2;
	case RDF_SRV:
		return 6;
	default:
		return -1;
	}
}

int rdata_target(const struct rrtype_info *ti, const uint8_t *data, uint16_t len,
		 struct dname *out)
{
	int off = rdata_target_offset(ti);

	if (off < 0 || off >= len)
		return -1;
	return dname_from_wire(out, data + off, (size_t)(len - off));
}

unsigned rdata_pref(const struct rrtype_info *ti, const uint8_t *data, uint16_t len)
{
	if ((ti->fmt == RDF_MX || ti->fmt == RDF_SRV || ti->fmt == RDF_SVCB) && len >= 2)
		return (unsigned)data[0] << 8 | data[1];
	return 0;
}

static size_t fmt_ipv6(char *buf, size_t n, const uint8_t *a)
{
	unsigned g[8];
	int best = -1, bestlen = 0;
	size_t o = 0;

	for (int i = 0; i < 8; i++)
		g[i] = (unsigned)a[2 * i] << 8 | a[2 * i + 1];
	for (int i = 0; i < 8;) {
		int j = i;
		while (j < 8 && g[j] == 0)
			j++;
		if (j - i > bestlen && j - i >= 2) {
			best = i;
			bestlen = j - i;
		}
		i = (j == i) ? i + 1 : j;
	}
	for (int i = 0; i < 8 && o < n; i++) {
		if (i == best) {
			o += (size_t)snprintf(buf + o, n - o, "::");
			i += bestlen - 1;
			continue;
		}
		if (i > 0 && i != best + bestlen)
			o += (size_t)snprintf(buf + o, n - o, ":");
		if (o < n)
			o += (size_t)snprintf(buf + o, n - o, "%x", g[i]);
	}
	return o;
}

static size_t fmt_strings(char *buf, size_t n, const uint8_t *d, uint16_t len)
{
	size_t o = 0;
	uint16_t pos = 0;

	while (pos < len && o + 1 < n) {
		unsigned l = d[pos++];
		if (o > 0 && o + 1 < n)
			buf[o++] = ' ';
		if (o + 1 < n)
			buf[o++] = '"';
		for (unsigned i = 0; i < l && pos < len && o + 2 < n; i++, pos++) {
			if (d[pos] == '"' || d[pos] == '\\')
				buf[o++] = '\\';
			buf[o++] = (char)d[pos];
		}
		if (o + 1 < n)
			buf[o++] = '"';
	}
	buf[o < n ? o : n - 1] = '\0';
	return o;
}

size_t rdata_format(char *buf, size_t n, const struct rrtype_info *ti,
		    const uint8_t *d, uint16_t len)
{
	char name[DNAME_TEXTMAX], name2[DNAME_TEXTMAX];
	size_t o = 0;

	if (n == 0)
		return 0;
	buf[0] = '\0';
	switch (ti->fmt) {
	case RDF_A:
		if (len == 4)
			return (size_t)snprintf(buf, n, "%u.%u.%u.%u", d[0], d[1], d[2], d[3]);
		break;
	case RDF_AAAA:
		if (len == 16)
			return fmt_ipv6(buf, n, d);
		break;
	case RDF_NAME:
		dname_to_text(buf, n, d);
		return strlen(buf);
	case RDF_MX:
		dname_to_text(name, sizeof name, d + 2);
		return (size_t)snprintf(buf, n, "%u %s", rdata_pref(ti, d, len), name);
	case RDF_SRV:
		dname_to_text(name, sizeof name, d + 6);
		return (size_t)snprintf(buf, n, "%u %u %u %s", rdata_pref(ti, d, len),
					(unsigned)d[2] << 8 | d[3], (unsigned)d[4] << 8 | d[5], name);
	case RDF_SVCB: {
		size_t nl = dname_wire_len(d + 2);
		dname_to_text(name, sizeof name, d + 2);
		o = (size_t)snprintf(buf, n, "%u %s", rdata_pref(ti, d, len), name);
		if (2 + nl < len && o + 1 < n)
			o += (size_t)snprintf(buf + o, n - o, " %.*s", (int)(len - 2 - nl),
					      (const char *)d + 2 + nl);
		return o;
	}
	case RDF_TXT:
		return fmt_strings(buf, n, d, len);
	case RDF_SOA: {
		size_t l1 = dname_wire_len(d), l2 = dname_wire_len(d + l1);
		const uint8_t *p = d + l1 + l2;
		dname_to_text(name, sizeof name, d);
		dname_to_text(name2, sizeof name2, d + l1);
		uint32_t v[5];
		for (int i = 0; i < 5; i++)
			v[i] = (uint32_t)p[4 * i] << 24 | (uint32_t)p[4 * i + 1] << 16 |
			       (uint32_t)p[4 * i + 2] << 8 | p[4 * i + 3];
		return (size_t)snprintf(buf, n, "%s %s %u %u %u %u %u", name, name2,
					v[0], v[1], v[2], v[3], v[4]);
	}
	case RDF_CAA:
		if (len >= 2 && 2u + d[1] <= len)
			return (size_t)snprintf(buf, n, "%u %.*s \"%.*s\"", d[0], d[1],
						(const char *)d + 2, (int)(len - 2 - d[1]),
						(const char *)d + 2 + d[1]);
		break;
	default:
		break;
	}
	o = (size_t)snprintf(buf, n, "\\# %u", (unsigned)len);
	for (uint16_t i = 0; i < len && o + 3 < n; i++)
		o += (size_t)snprintf(buf + o, n - o, i == 0 ? " %02x" : "%02x", d[i]);
	return o;
}

int rdata_equal(const uint8_t *a, uint16_t alen, const uint8_t *b, uint16_t blen)
{
	return alen == blen && memcmp(a, b, alen) == 0;
}
