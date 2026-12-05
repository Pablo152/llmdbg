/*
 * Units of measure and quantity conversion.
 */
#ifndef UOM_H
#define UOM_H

#include <stddef.h>
#include <stdint.h>

enum uom_dim {
	DIM_COUNT,
	DIM_MASS,
	DIM_LENGTH,
	DIM_AREA,
	DIM_VOLUME,
	DIM_TIME,
	DIM_PACK,
};

struct uom {
	char code[6];
	enum uom_dim dim;
	long long num;		/* factor to the dimension's base unit: num / den */
	long long den;
	const char *name;
};

extern const struct uom uom_table[];
extern const unsigned uom_count;

/* Looks up a unit by its code in a fixed-width field of n bytes. */
const struct uom *uom_find(const char *code, size_t n);

/* Where the mass of one piece of a part comes from. */
struct piece_mass_source {
	int (*lookup)(void *arg, const char *pn, uint32_t *mg);
	void *arg;
};

/*
 * Converts qty_e3 of `from` into millionths of `to`, for part `pn`.  Counts
 * and masses convert into each other through the mass of one piece of the
 * part, which is asked from `masses`.  Returns 0, or -1 if the units cannot
 * be converted.
 */
int uom_convert(int64_t qty_e3, const struct uom *from, const struct uom *to, const char *pn,
                const struct piece_mass_source *masses, int64_t *out_e6);

const char *uom_dim_name(enum uom_dim dim);

#endif
