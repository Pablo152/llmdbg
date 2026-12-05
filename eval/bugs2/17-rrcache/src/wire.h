/* DNS messages in wire format (RFC 1035 section 4), including name
 * compression. */
#ifndef RRC_WIRE_H
#define RRC_WIRE_H

#include <stddef.h>
#include <stdint.h>

#include "dname.h"

#define WIRE_QR      0x8000
#define WIRE_AA      0x0400
#define WIRE_TC      0x0200
#define WIRE_RD      0x0100
#define WIRE_RA      0x0080
#define WIRE_RCODE(f) ((f) & 0x000f)

#define RCODE_NOERROR  0
#define RCODE_SERVFAIL 2
#define RCODE_NXDOMAIN 3

#define CLASS_IN 1

enum section { SEC_ANSWER, SEC_AUTHORITY, SEC_ADDITIONAL };

struct wire_msg {
	const uint8_t *buf;
	size_t len;
	uint16_t id, flags;
	uint16_t count[4];           /* question, answer, authority, additional */
	struct dname qname;
	uint16_t qtype, qclass;
	size_t pos;                  /* next resource record */
	unsigned section;            /* section of the next record */
	unsigned left;               /* records left in that section */
};

struct wire_rr {
	struct dname owner;
	uint16_t type, rclass;
	uint32_t ttl;
	uint16_t rdlen;
	size_t rdoff;                /* offset of the rdata in the message */
	unsigned section;
};

/* Header and question; 0 on success, -1 if malformed.  Messages with other
 * than exactly one question are rejected. */
int wire_open(struct wire_msg *m, const uint8_t *buf, size_t len);

/* Next resource record: 1 = *rr filled, 0 = no more, -1 = malformed. */
int wire_next(struct wire_msg *m, struct wire_rr *rr);

/* Read a possibly compressed name at *off; *off moves past it.  The result
 * is in canonical (lower-case) form. */
int wire_name(const uint8_t *buf, size_t len, size_t *off, struct dname *out);

uint16_t wire_u16(const uint8_t *p);
uint32_t wire_u32(const uint8_t *p);

#endif
