#include "rrtype.h"
#include "util.h"

#include <stdio.h>
#include <string.h>

const struct rrtype_info *rrtype_by_code(uint16_t code)
{
	unsigned lo = 0, hi = rrtype_count;

	while (lo < hi) {
		unsigned mid = (lo + hi) / 2;
		if (rrtype_table[mid].code == code)
			return &rrtype_table[mid];
		if (rrtype_table[mid].code < code)
			lo = mid + 1;
		else
			hi = mid;
	}
	return NULL;
}

const char *rrtype_slot_name(unsigned slot)
{
	static const char *const names[TS_NSLOTS] = {
		"A", "AAAA", "CNAME", "MX", "NS", "TXT", "SRV", "PTR",
		"SOA", "HTTPS", "other",
	};

	return slot < TS_NSLOTS ? names[slot] : "?";
}
