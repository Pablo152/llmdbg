/* RR type registry (subset).  The table itself is generated: rrtype_tab.c. */
#ifndef RRC_RRTYPE_H
#define RRC_RRTYPE_H

#include <stdint.h>

enum rdfmt {
	RDF_OPAQUE,     /* RFC 3597 generic: \# <len> <hex> */
	RDF_A,
	RDF_AAAA,
	RDF_NAME,       /* a single domain name */
	RDF_MX,         /* 16-bit preference, domain name */
	RDF_TXT,        /* one or more character strings */
	RDF_SRV,        /* priority, weight, port, target */
	RDF_SOA,
	RDF_CAA,
	RDF_SVCB,       /* priority, target, opaque parameters */
};

#define RRF_TARGET   0x01   /* rdata names a host the cache links to */
#define RRF_ADDRESS  0x02   /* address record */
#define RRF_SINGLE   0x04   /* at most one record in a set */
#define RRF_INFRA    0x08   /* delegation / zone data */
#define RRF_ADDL     0x10   /* answers carry additional-section addresses */
#define RRF_NOCACHE  0x20   /* meta type, never cached */

/* Statistics slots (report columns). */
enum {
	TS_A, TS_AAAA, TS_CNAME, TS_MX, TS_NS, TS_TXT, TS_SRV, TS_PTR,
	TS_SOA, TS_HTTPS, TS_OTHER, TS_NSLOTS
};

struct rrtype_info {
	uint16_t code;
	uint8_t fmt;
	uint8_t flags;
	uint8_t slot;
	const char *name;
};

extern const struct rrtype_info rrtype_table[];
extern const unsigned rrtype_count;
extern const uint8_t rrtype_name_index[];

#define RRT_A      1
#define RRT_NS     2
#define RRT_CNAME  5
#define RRT_SOA    6
#define RRT_PTR   12
#define RRT_MX    15
#define RRT_TXT   16
#define RRT_AAAA  28
#define RRT_SRV   33
#define RRT_HTTPS 65

const struct rrtype_info *rrtype_by_code(uint16_t code);
const char *rrtype_slot_name(unsigned slot);

#endif
