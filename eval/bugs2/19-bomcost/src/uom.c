#include <string.h>

#include "money.h"
#include "uom.h"

const struct uom *uom_find(const char *code, size_t n)
{
	char key[sizeof uom_table[0].code];
	size_t len = 0;
	unsigned lo = 0, hi = uom_count;

	while (len < n && code[len] != 0 && code[len] != ' ')
		len++;
	if (len == 0 || len >= sizeof key)
		return NULL;
	memcpy(key, code, len);
	key[len] = 0;
	while (lo < hi) {
		unsigned mid = lo + (hi - lo) / 2;
		int c = strcmp(uom_table[mid].code, key);

		if (c == 0)
			return &uom_table[mid];
		if (c < 0)
			lo = mid + 1;
		else
			hi = mid;
	}
	return NULL;
}

static int piece_mass(const struct piece_mass_source *masses, const char *pn, uint32_t *mg)
{
	if (masses == NULL || masses->lookup(masses->arg, pn, mg) != 0)
		return -1;
	return *mg != 0 ? 0 : -1;
}

int uom_convert(int64_t qty_e3, const struct uom *from, const struct uom *to, const char *pn,
                const struct piece_mass_source *masses, int64_t *out_e6)
{
	uint32_t mg;
	wide_t n, d;

	if (from == NULL || to == NULL)
		return -1;
	if (from == to) {
		*out_e6 = qty_e3 * 1000;
		return 0;
	}
	if (from->dim == DIM_PACK || to->dim == DIM_PACK)
		return -1;
	if (from->dim == to->dim) {
		n = (wide_t)qty_e3 * 1000 * from->num * to->den;
		d = (wide_t)from->den * to->num;
	} else if (from->dim == DIM_COUNT && to->dim == DIM_MASS) {
		if (piece_mass(masses, pn, &mg) != 0)
			return -1;
		n = (wide_t)qty_e3 * 1000 * from->num * mg * to->den;
		d = (wide_t)from->den * to->num;
	} else if (from->dim == DIM_MASS && to->dim == DIM_COUNT) {
		if (piece_mass(masses, pn, &mg) != 0)
			return -1;
		n = (wide_t)qty_e3 * 1000 * from->num * to->den;
		d = (wide_t)from->den * mg * to->num;
	} else {
		return -1;
	}
	*out_e6 = div_round(n, d);
	return 0;
}

const char *uom_dim_name(enum uom_dim dim)
{
	static const char *const names[] = { "count", "mass", "length", "area", "volume", "time", "pack" };

	if ((unsigned)dim < sizeof names / sizeof names[0])
		return names[dim];
	return "?";
}
