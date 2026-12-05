/* Resolver capture files ("qlog" format, version 1).
 *
 * All integers are big-endian.  A 12-byte header ("RQLG", u16 version,
 * u16 flags, u32 capture start in seconds since the epoch) is followed by
 * records:
 *
 *   u32 length of the rest of the record
 *   u32 milliseconds since the capture start (never decreasing)
 *   u8  kind, u8 reserved
 *   kind 1, client transaction: u16 n, the client's query (n bytes),
 *           u16 m, the response the resolver sent back (m bytes)
 *   kind 2, upstream response:  u16 n, the response as received (n bytes)
 *   kind 3, operator command:   u16 n, ASCII text ("flush NAME",
 *           "flushtree NAME")
 *
 * Messages are DNS wire format, with name compression.
 */
#ifndef RRC_CAPTURE_H
#define RRC_CAPTURE_H

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

#include "dname.h"
#include "rdata.h"
#include "rrtype.h"

enum crec_kind {
	CREC_CLIENT = 1,
	CREC_UPSTREAM = 2,
	CREC_COMMAND = 3,
};

struct crecord {
	int kind;
	uint64_t ms;
	unsigned long index;          /* 1-based record number */
	const uint8_t *msg1;
	size_t len1;
	const uint8_t *msg2;
	size_t len2;
};

struct capture {
	FILE *fp;
	const char *path;
	uint8_t *buf;
	size_t cap;
	uint32_t start;
	uint64_t last_ms;
	unsigned long records;
	unsigned long malformed;
	unsigned long reported;
};

int capture_open(struct capture *cp, const char *path);
/* 1: *rec filled (pointers valid until the next call); 0: end of file;
 * -1: the file is truncated or corrupt beyond this point. */
int capture_next(struct capture *cp, struct crecord *rec);
void capture_close(struct capture *cp);
void capture_bad(struct capture *cp, const struct crecord *rec, const char *why);

/* One RRset taken from a message, ready to be cached. */
#define ANSWER_MAXRR 16

enum rank {
	RANK_NONE,
	RANK_GLUE,
	RANK_REFERRAL,
	RANK_ANSWER,
	RANK_AUTH,
};

enum negkind {
	NEG_NXDOMAIN = 1,
	NEG_NODATA = 2,
};

struct answer {
	struct dname owner;
	const struct rrtype_info *type;
	uint32_t ttl;
	uint8_t rank;
	uint8_t nrd;
	struct rdata rd[ANSWER_MAXRR];
};


#endif
