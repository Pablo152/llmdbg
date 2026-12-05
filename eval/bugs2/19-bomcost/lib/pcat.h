/*
 * libpcat - read access to paged catalogue files
 *
 * A catalogue file holds a small number of tables.  Every table has
 * fixed-size records, sorted by a key made of the leading fields of the
 * record.  Records are stored in fixed-size pages; a static B+-tree index
 * per table finds the data page for a key.  Files are written by the
 * catalogue export tools and are never modified in place, so this library
 * only reads them.
 *
 * Record layout
 *
 *   The layout of a table's records is described by its schema (see
 *   pcat_field_at()).  Fields are naturally aligned at the offsets given
 *   there, in host byte order; CHAR fields are NUL-padded and are not
 *   NUL-terminated when they fill the whole field.  Callers usually declare
 *   a C struct with the same layout and check it against the schema once,
 *   after opening the file.
 *
 * Keys
 *
 *   Functions that take a key take a pointer to a record-shaped buffer:
 *   only the key fields are read.  pcat_range() takes a prefix length in
 *   bytes, which must end on a key field boundary.
 *
 * Record pointers
 *
 *   pcat_get() gives access to a record through a pointer into the handle's
 *   page cache.  That pointer, and every pointer into the record, is valid
 *   only until the next call into the library on the same handle: any such
 *   call may evict the page and reuse its buffer for another page.
 *   pcat_copy() copies the record instead.
 *
 *   The callbacks of pcat_scan() and pcat_range() may call the library
 *   again, also on the same handle, and may start further iterations.
 *   While a callback runs, the page that holds its record is pinned: it
 *   stays in the cache, so the record pointer and every pointer into the
 *   record stay valid until the callback returns, whatever the callback
 *   calls meanwhile.  An iteration in progress is not disturbed by nested
 *   calls; it re-reads its page after every callback.
 *
 *   Every running callback holds one pin, and a handle holds at most as
 *   many pins as its pin limit (pcat_set_pins(), PCAT_DEFAULT_PINS by
 *   default).  When a callback is about to start and all pins are held,
 *   the pin that was taken first is given up: from then on, the record of
 *   the callback that held it is valid only until the next call into the
 *   library on the handle, as for pcat_get().  Set the pin limit to the
 *   deepest nesting of iterations the program uses.  pcat_get_stats()
 *   counts the pins given up.
 *
 * Errors
 *
 *   Functions returning int return 0 on success and a negative PCAT_E*
 *   code on failure; pcat_strerror() describes the code.  Callbacks return
 *   PCAT_NEXT to continue, PCAT_STOP to end the iteration early (the
 *   iterating function then returns 0) or a negative value, which ends the
 *   iteration and is returned unchanged.
 *
 * Threads
 *
 *   A handle must not be used by two threads at the same time.  Separate
 *   handles on the same file are independent.
 */
#ifndef PCAT_H
#define PCAT_H

#include <stddef.h>
#include <stdint.h>

#define PCAT_VERSION "3.2.1"

typedef struct pcat pcat;
typedef struct pcat_table pcat_table;

enum pcat_error {
	PCAT_OK = 0,
	PCAT_ENOTFOUND = -1,	/* no record with this key */
	PCAT_EIO = -2,		/* read error, see errno */
	PCAT_EFORMAT = -3,	/* not a catalogue file, or unsupported format */
	PCAT_ECORRUPT = -4,	/* checksum mismatch or inconsistent structure */
	PCAT_ENOMEM = -5,
	PCAT_EINVAL = -6,	/* bad argument */
	PCAT_ENOTABLE = -7,	/* no table of that name */
	PCAT_ENOFIELD = -8,	/* no field of that name */
	PCAT_ESHORT = -9,	/* file shorter than its header says */
	PCAT_EBUSY = -10,	/* every page buffer is pinned */
};

enum pcat_type {
	PCAT_CHAR = 1,
	PCAT_U8 = 2,
	PCAT_U16 = 3,
	PCAT_U32 = 4,
	PCAT_I32 = 5,
	PCAT_U64 = 6,
	PCAT_I64 = 7,
};

enum {
	PCAT_NEXT = 0,
	PCAT_STOP = 1,
};

/* pcat_options.flags */
#define PCAT_NOCRC	0x1u	/* do not verify page checksums when reading */

struct pcat_options {
	unsigned cache_pages;	/* page buffers; 0 = PCAT_DEFAULT_PAGES */
	unsigned flags;
};

#define PCAT_DEFAULT_PAGES 32
#define PCAT_MIN_PAGES 4
#define PCAT_DEFAULT_PINS 4
#define PCAT_MIN_FREE 4		/* page buffers that are never pinned */

struct pcat_field {
	const char *name;
	enum pcat_type type;
	size_t offset;
	size_t size;
	int key;		/* nonzero for key fields */
};

struct pcat_stats {
	uint64_t fetches;	/* page requests */
	uint64_t hits;		/* requests served from the cache */
	uint64_t reads;		/* pages read from the file */
	uint64_t evictions;	/* cached pages replaced */
	uint64_t pins;		/* pins taken for callbacks */
	uint64_t pins_given_up;	/* pins given up because the limit was reached */
	unsigned cache_pages;
	unsigned page_size;
	unsigned pin_limit;
};

/*
 * Called with a pointer to a record; see "Record pointers" above for how
 * long the pointer stays valid.
 */
typedef int (*pcat_visit)(const void *rec, void *arg);

/* Opening and closing */
int pcat_open(const char *path, const struct pcat_options *opt, pcat **out);
void pcat_close(pcat *st);

/*
 * Sets the pin limit of the handle (see "Record pointers").  At least
 * PCAT_MIN_FREE page buffers must remain that are never pinned.  Not
 * allowed while a callback runs.
 */
int pcat_set_pins(pcat *st, unsigned pins);
const char *pcat_label(const pcat *st);
uint32_t pcat_serial(const pcat *st);

/* Tables and schemas */
unsigned pcat_table_count(const pcat *st);
const pcat_table *pcat_table_at(const pcat *st, unsigned i);
int pcat_table_find(const pcat *st, const char *name, const pcat_table **out);
const char *pcat_table_name(const pcat_table *t);
size_t pcat_record_size(const pcat_table *t);
size_t pcat_key_size(const pcat_table *t);
uint32_t pcat_record_count(const pcat_table *t);
unsigned pcat_field_count(const pcat_table *t);
int pcat_field_at(const pcat_table *t, unsigned i, struct pcat_field *out);
int pcat_field_find(const pcat_table *t, const char *name, struct pcat_field *out);
const char *pcat_type_name(enum pcat_type type);

/*
 * Lookups.  pcat_get() stores a pointer to the record with the given key in
 * *rec; pcat_copy() copies the record into buf (pcat_record_size() bytes).
 * Both return PCAT_ENOTFOUND if there is no such record.
 */
int pcat_get(pcat *st, const pcat_table *t, const void *key, const void **rec);
int pcat_copy(pcat *st, const pcat_table *t, const void *key, void *buf);

/*
 * Iteration in key order.  pcat_scan() visits every record of the table;
 * pcat_range() visits the records whose first `prefix` key bytes equal
 * those of `key`.
 */
int pcat_scan(pcat *st, const pcat_table *t, pcat_visit fn, void *arg);
int pcat_range(pcat *st, const pcat_table *t, const void *key, size_t prefix,
               pcat_visit fn, void *arg);

/*
 * Checks every page of the file: checksums, page headers, key order and the
 * index.  Problems are passed to `report` (if not NULL) one by one; returns
 * the number of problems found, or a negative error code if the check could
 * not be carried out.  Does not use or change the page cache.
 */
int pcat_verify(pcat *st, void (*report)(const char *msg, void *arg), void *arg);

/* Miscellaneous */
void pcat_get_stats(const pcat *st, struct pcat_stats *out);
const char *pcat_strerror(int err);
const char *pcat_version(void);

#endif
