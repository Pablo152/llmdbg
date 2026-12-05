#ifndef BILLRUN_MDF_H
#define BILLRUN_MDF_H

#include <stddef.h>
#include <stdint.h>

/*
 * Meter data files (".mdf") from the meter data agent, format version 2:
 *
 *   "BRMD", format version (u8)
 *   file header
 *   for each meter, in ascending order of meter number:
 *       meter header
 *       for each of its registers: register header, then the register's reads
 *   CRC-32 (u32) of everything before it
 *
 * The file header and the register headers are records: a length (varint)
 * and that many bytes.  A meter header starts with its length in bytes
 * (u8), followed by the header fields.
 *
 * The agent extends a header by adding fields at its end, so headers come
 * in more than one length.  A reader takes the fields it knows from the
 * front, skips whatever follows them, and uses defaults for the fields a
 * header is too short to carry (see MDF_HAS).
 *
 * A read is the day as a varint delta from the previous read of the register
 * (the first from the base day), the read type (u8), and the value in units
 * of 10^-decimals kWh as a zig-zag varint delta from the previous value.
 * Integers are little-endian, varints LEB128.  The structures below have the
 * layout of the fields in the file.
 */

#define MDF_MAGIC "BRMD"
#define MDF_VERSION 2

struct mdf_file {
    uint32_t base_day;          /* day numbers of reads count from here */
    uint32_t nmeters;
    uint32_t created;           /* day the agent wrote the file */
    uint16_t agent;             /* participant number of the meter data agent */
    uint16_t flags;
};

struct mdf_meter {
    uint8_t kind;               /* 'M' basic meter, 'S' interval meter */
    uint8_t nregs;              /* register headers that follow */
    uint16_t provider;          /* participant number of the meter provider */
    uint32_t serial;            /* meter number without the kind letter */
    uint16_t model;
    /* version 2 */
    uint8_t profile;            /* load profile class (profile_tab.c) */
    uint8_t comms;              /* 'R' read remotely, 'M' read on site */
    uint32_t installed;         /* day the meter was installed */
};

struct mdf_register {
    uint8_t code;               /* enum reg */
    uint8_t decimals;           /* read values are in 10^-decimals kWh */
    uint16_t nreads;
    /* version 2 */
    uint8_t digits;             /* the register rolls over to 0 after this many digits */
    uint8_t flags;
};

/* The fields every meter header carries. */
#define MDF_METER_MIN offsetof(struct mdf_meter, profile)

/* Whether a header of len bytes is long enough to carry the field. */
#define MDF_HAS(len, type, field) \
    ((size_t)(len) >= offsetof(type, field) + sizeof(((type *)0)->field))

struct mdf_cursor {
    const unsigned char *p;
    const unsigned char *end;
    int bad;                    /* set once anything ran past the end or was malformed */
};

unsigned mdf_u8(struct mdf_cursor *c);
uint32_t mdf_u32(struct mdf_cursor *c);
uint64_t mdf_varint(struct mdf_cursor *c);
int64_t mdf_svarint(struct mdf_cursor *c);
long mdf_record(struct mdf_cursor *c, void *rec, size_t size);
int mdf_meter_header(struct mdf_cursor *c, struct mdf_meter *h);

#endif
