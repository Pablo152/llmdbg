#include <stdio.h>

#include "money.h"
#include "util.h"

int64_t div_round(wide_t n, wide_t d)
{
	wide_t q, r;

	if (d < 0) {
		n = -n;
		d = -d;
	}
	q = n / d;
	r = n % d;
	if (r < 0)
		r = -r;
	if (2 * r >= d)
		q += n < 0 ? -1 : 1;
	return (int64_t)q;
}

int64_t mul_div(int64_t a, int64_t b, int64_t d)
{
	return div_round((wide_t)a * b, d);
}

void elems_zero(struct cost_elems *e)
{
	e->material = 0;
	e->labour = 0;
	e->machine = 0;
	e->overhead = 0;
}

void elems_add(struct cost_elems *acc, const struct cost_elems *e)
{
	acc->material += e->material;
	acc->labour += e->labour;
	acc->machine += e->machine;
	acc->overhead += e->overhead;
}

/* acc += e * qty, each element rounded on its own */
void elems_add_scaled(struct cost_elems *acc, const struct cost_elems *e, int64_t qty_e6)
{
	acc->material += mul_div(e->material, qty_e6, E6);
	acc->labour += mul_div(e->labour, qty_e6, E6);
	acc->machine += mul_div(e->machine, qty_e6, E6);
	acc->overhead += mul_div(e->overhead, qty_e6, E6);
}

/* spreads the cost of scrapped output over the good pieces */
void elems_divide_yield(struct cost_elems *e, uint32_t yield_ppm)
{
	if (yield_ppm == 0 || yield_ppm == E6)
		return;
	e->material = mul_div(e->material, E6, yield_ppm);
	e->labour = mul_div(e->labour, E6, yield_ppm);
	e->machine = mul_div(e->machine, E6, yield_ppm);
	e->overhead = mul_div(e->overhead, E6, yield_ppm);
}

int64_t elems_total(const struct cost_elems *e)
{
	return e->material + e->labour + e->machine + e->overhead;
}

const char *money_str(char *buf, size_t n, int64_t e6, int decimals)
{
	static const int64_t pow10[] = { 1, 10, 100, 1000, 10000, 100000, 1000000 };
	char whole[32];
	int64_t scale, v, units, frac;

	if (decimals < 0)
		decimals = 0;
	if (decimals > 6)
		decimals = 6;
	scale = pow10[6 - decimals];
	v = div_round(e6, scale);
	units = v / pow10[decimals];
	frac = v % pow10[decimals];
	if (frac < 0)
		frac = -frac;
	group_digits(whole, sizeof whole, units < 0 ? -units : units);
	if (decimals == 0)
		snprintf(buf, n, "%s%s", v < 0 ? "-" : "", whole);
	else
		snprintf(buf, n, "%s%s.%0*lld", v < 0 ? "-" : "", whole, decimals, (long long)frac);
	return buf;
}
