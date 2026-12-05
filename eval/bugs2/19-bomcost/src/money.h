/*
 * Fixed-point amounts.  Money and quantities are int64_t scaled by 10^6
 * (_e6); products are formed in 128 bits and rounded half away from zero.
 */
#ifndef MONEY_H
#define MONEY_H

#include <stddef.h>
#include <stdint.h>

#define E6 1000000LL

typedef __int128 wide_t;

int64_t div_round(wide_t n, wide_t d);
int64_t mul_div(int64_t a, int64_t b, int64_t d);

/* cost elements of one unit */
struct cost_elems {
	int64_t material;
	int64_t labour;
	int64_t machine;
	int64_t overhead;
};

void elems_zero(struct cost_elems *e);
void elems_add(struct cost_elems *acc, const struct cost_elems *e);
void elems_add_scaled(struct cost_elems *acc, const struct cost_elems *e, int64_t qty_e6);
void elems_divide_yield(struct cost_elems *e, uint32_t yield_ppm);
int64_t elems_total(const struct cost_elems *e);

/* "1,234.57" (rounded to `decimals`, at most 6) */
const char *money_str(char *buf, size_t n, int64_t e6, int decimals);

#endif
