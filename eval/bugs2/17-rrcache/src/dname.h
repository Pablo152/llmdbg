/* Domain names in canonical (lower-case) uncompressed wire form. */
#ifndef RRC_DNAME_H
#define RRC_DNAME_H

#include <stddef.h>
#include <stdint.h>

#define DNAME_MAXLEN   255
#define DNAME_MAXLABEL 63
#define DNAME_TEXTMAX  1024    /* enough for the escaped text of any name */

struct dname {
	uint8_t len;                /* wire length including the root label */
	uint8_t nlabels;            /* labels, not counting the root */
	uint8_t wire[DNAME_MAXLEN];
};

int dname_from_text(struct dname *d, const char *text);
int dname_from_wire(struct dname *d, const uint8_t *wire, size_t avail);
size_t dname_to_text(char *buf, size_t n, const uint8_t *wire);
const char *dname_str(const struct dname *d, char *buf, size_t n);

void dname_root(struct dname *d);
int dname_is_root(const struct dname *d);
void dname_parent(struct dname *out, const struct dname *in);
void dname_suffix(struct dname *out, const struct dname *in, unsigned nlabels);

int dname_equal(const struct dname *a, const struct dname *b);
int dname_canon_cmp(const struct dname *a, const struct dname *b);

uint32_t dname_hash(const uint8_t *wire, size_t len);
size_t dname_wire_len(const uint8_t *wire);

/* Label idx counted from the left (0 = leftmost); returns its bytes. */
const uint8_t *dname_label(const struct dname *d, unsigned idx, unsigned *len);

#endif
