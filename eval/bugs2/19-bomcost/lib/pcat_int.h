/*
 * libpcat internals.
 *
 * File layout (all integers big-endian on disk):
 *
 *   page 0          file header and table directory, CRC-32C in the last
 *                   four bytes of the page
 *   schema pages    field descriptors of all tables
 *   per table       index pages, then the data pages (contiguous, in key
 *                   order)
 *
 * Every page except page 0 starts with a 16-byte header:
 *
 *    0  u32  CRC-32C of bytes 4 .. page_size-1
 *    4  u8   page type
 *    5  u8   table id
 *    6  u16  number of records or index entries
 *    8  u32  page number
 *   12  u8   index level (0 = entries point at data pages)
 *   13  u8   flags
 *   14  u16  reserved
 *
 * Data pages hold `count` records of the table's record size back to back.
 * Index pages hold `count` entries of a u32 child page number followed by
 * the encoded key of the first record below that child.  Encoded keys are
 * the key fields in record order, integers big-endian, CHAR fields
 * NUL-padded, so that memcmp() orders them.
 *
 * In memory, a cached page is decoded: the header becomes a struct
 * page_hdr, records are in host layout, and index entries are padded to
 * a multiple of four bytes with the child number first.
 */
#ifndef PCAT_INT_H
#define PCAT_INT_H

#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include "pcat.h"

#define PCAT_MAGIC		"PCAT"
#define PCAT_FORMAT		3
#define PCAT_MIN_PAGE		1024
#define PCAT_MAX_PAGE		65536
#define PCAT_MAX_TABLES		32
#define PCAT_MAX_FIELDS		64
#define PCAT_NAME_LEN		16
#define PCAT_MAX_KEY		64
#define PCAT_MAX_DEPTH		6
#define PCAT_NOPAGE		0xffffffffu
#define PCAT_NOFRAME		0xffffffffu

#define FILE_HDR_SIZE		64
#define TABLE_DESC_SIZE		64
#define FIELD_DESC_SIZE		24
#define PAGE_HDR		16

enum page_type {
	PT_HEADER = 1,
	PT_SCHEMA = 2,
	PT_INDEX = 3,
	PT_DATA = 4,
};

#define FIELD_KEY 0x01

struct page_hdr {
	uint32_t crc;
	uint8_t type;
	uint8_t table;
	uint16_t count;
	uint32_t page_no;
	uint8_t level;
	uint8_t flags;
	uint16_t spare;
};

struct field_desc {
	char name[PCAT_NAME_LEN + 1];
	uint8_t type;
	uint8_t flags;
	uint16_t offset;
	uint16_t size;
};

/* one step of decoding a record: a field, or padding (type 0) */
struct dec_op {
	uint16_t offset;
	uint16_t size;
	uint8_t type;
};

struct pcat_table {
	char name[PCAT_NAME_LEN + 1];
	unsigned id;
	unsigned nfields;
	unsigned key_fields;
	size_t rec_size;
	size_t key_size;
	uint32_t nrecs;
	uint32_t first_data;
	uint32_t data_pages;
	uint32_t index_root;
	unsigned index_depth;
	unsigned per_page;		/* records per data page */
	unsigned ent_disk;		/* index entry size on disk */
	unsigned ent_mem;		/* index entry size in a cached page */
	unsigned ents_per_page;
	struct field_desc *fields;
	struct dec_op *plan;
	unsigned nplan;
	struct pcat *owner;
};

struct frame {
	uint32_t page_no;
	uint32_t chain;			/* next frame in the hash bucket */
	uint8_t used;
	uint8_t ref;			/* referenced since the hand last passed */
	uint16_t pins;			/* callbacks running on this page that hold a pin */
	uint8_t *data;
};

/* one entry per running callback, innermost last */
struct pin_slot {
	uint32_t frame;
	uint8_t held;
};

struct cache {
	struct frame *frames;
	unsigned nframes;
	unsigned hand;
	uint32_t *buckets;
	unsigned nbuckets;		/* power of two */
	uint8_t *arena;
};

struct pcat {
	int fd;
	char *path;
	uint32_t page_size;
	uint32_t page_count;
	uint32_t serial;
	unsigned format;
	unsigned flags;
	unsigned opt_flags;
	char label[41];
	unsigned ntables;
	struct pcat_table tables[PCAT_MAX_TABLES];
	struct cache cache;
	uint8_t *iobuf;
	struct pcat_stats stats;
	unsigned pin_limit;
	unsigned pins_held;
	unsigned pin_depth;		/* callbacks running */
	unsigned pin_cap;
	struct pin_slot *pin_stack;
};

/* byte order helpers */
static inline uint16_t get_be16(const uint8_t *p)
{
	return (uint16_t)(p[0] << 8 | p[1]);
}

static inline uint32_t get_be32(const uint8_t *p)
{
	return (uint32_t)p[0] << 24 | (uint32_t)p[1] << 16 | (uint32_t)p[2] << 8 | p[3];
}

static inline uint64_t get_be64(const uint8_t *p)
{
	return (uint64_t)get_be32(p) << 32 | get_be32(p + 4);
}

static inline const struct page_hdr *page_header(const uint8_t *page)
{
	return (const struct page_hdr *)(const void *)page;
}

static inline const uint8_t *page_record(const struct pcat_table *t, const uint8_t *page, unsigned slot)
{
	return page + PAGE_HDR + (size_t)slot * t->rec_size;
}

static inline uint32_t index_child(const struct pcat_table *t, const uint8_t *page, unsigned i)
{
	uint32_t v;
	const uint8_t *e = page + PAGE_HDR + (size_t)i * t->ent_mem;
	memcpy(&v, e, 4);
	return v;
}

static inline const uint8_t *index_key(const struct pcat_table *t, const uint8_t *page, unsigned i)
{
	return page + PAGE_HDR + (size_t)i * t->ent_mem + 4;
}

/* crc32c.c */
uint32_t pcat__crc32c(uint32_t crc, const void *buf, size_t len);
extern const uint32_t pcat__crc32c_table[4][256];

/* pager.c */
int pcat__read_page(struct pcat *st, uint32_t pno, uint8_t *buf);
int pcat__check_page(const struct pcat *st, const uint8_t *raw, uint32_t pno);

/* codec.c */
void pcat__decode_page(const struct pcat *st, const uint8_t *raw, uint8_t *out);
size_t pcat__encode_key(const struct pcat_table *t, const void *rec, size_t len, uint8_t *out);
int pcat__key_cmp(const struct pcat_table *t, const uint8_t *rec, const uint8_t *ekey, size_t len);

/* cache.c */
int pcat__cache_init(struct pcat *st, unsigned nframes);
void pcat__cache_free(struct pcat *st);
int pcat__fetch(struct pcat *st, uint32_t pno, int type, unsigned table, const uint8_t **out);

/* pin.c */
int pcat__pin(struct pcat *st, const uint8_t *page, unsigned *slot);
void pcat__unpin(struct pcat *st, unsigned slot);

/* btree.c */
int pcat__descend(struct pcat *st, const struct pcat_table *t, const uint8_t *ekey, size_t len,
                  uint32_t *data_page);
unsigned pcat__lower_bound(const struct pcat_table *t, const uint8_t *page, const uint8_t *ekey,
                           size_t len);

/* schema.c */
int pcat__parse_schema(struct pcat *st, struct pcat_table *t, const uint8_t *page, unsigned off);

#endif
