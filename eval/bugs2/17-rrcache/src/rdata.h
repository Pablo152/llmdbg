/* Record data: presentation format <-> the binary form kept in the cache. */
#ifndef RRC_RDATA_H
#define RRC_RDATA_H

#include <stddef.h>
#include <stdint.h>

#include "dname.h"
#include "rrtype.h"

#define RDATA_MAX 288

struct rdata {
	uint16_t len;
	uint8_t has_target;
	uint8_t target_off;          /* offset of the target name in data */
	uint8_t data[RDATA_MAX];
	struct dname target;         /* valid if has_target */
};

/* Decode the rdata of one record of a wire-format message (off, rdlen
 * locate it in msg).  Names are expanded and lower-cased.  On error returns
 * -1 and writes a short reason into err. */
int rdata_decode(struct rdata *rd, const struct rrtype_info *ti, const uint8_t *msg,
		 size_t msglen, size_t off, uint16_t rdlen, char *err, size_t errlen);

/* Byte-wise equality of stored rdata. */
int rdata_equal(const uint8_t *a, uint16_t alen, const uint8_t *b, uint16_t blen);

/* Text form of binary rdata (as stored in the cache). */
size_t rdata_format(char *buf, size_t n, const struct rrtype_info *ti,
		    const uint8_t *data, uint16_t len);

/* Offset of the linked target name inside rdata of this type, or -1 if the
 * type has none. */
int rdata_target_offset(const struct rrtype_info *ti);

/* Decode the linked target name of stored rdata.  0 on success. */
int rdata_target(const struct rrtype_info *ti, const uint8_t *data, uint16_t len,
		 struct dname *out);

/* Sort key used when listing records (MX/SRV preference, else 0). */
unsigned rdata_pref(const struct rrtype_info *ti, const uint8_t *data, uint16_t len);

#endif
