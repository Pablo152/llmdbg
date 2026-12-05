#include <stdlib.h>
#include <string.h>

#include "report.h"
#include "util.h"

void report_init(struct report *r, const struct plan *pl, int summary_only)
{
	memset(r, 0, sizeof *r);
	r->plan = pl;
	r->summary_only = summary_only;
}

void report_set_currency(struct report *r, const char *cur, int64_t rate_e9)
{
	field_str(r->currency, cur, CUR_LEN);
	r->rate_e9 = rate_e9;
}

/* an amount in base currency, in the report currency */
static int64_t shown(const struct report *r, int64_t e6)
{
	if (r->rate_e9 == 0 || r->rate_e9 == 1000000000LL)
		return e6;
	return mul_div(e6, 1000000000LL, r->rate_e9);
}

void report_add(struct report *r, const struct cost_result *res)
{
	if (r->n == r->cap) {
		r->cap = r->cap ? r->cap * 2 : 256;
		r->v = xrealloc(r->v, r->cap * sizeof *r->v);
	}
	r->v[r->n++] = *res;
}

void report_free(struct report *r)
{
	free(r->v);
	memset(r, 0, sizeof *r);
}

static int by_family_then_pn(const void *a, const void *b)
{
	const struct cost_result *x = a, *y = b;

	if (x->family != y->family)
		return x->family < y->family ? -1 : 1;
	return strcmp(x->pn, y->pn);
}

static void print_header(FILE *out)
{
	fprintf(out, "%-12s  %-36s %11s %11s %11s %11s %12s\n", "item", "description", "material",
	        "labour", "machine", "overhead", "unit cost");
}

static void print_row(const struct report *r, FILE *out, const struct cost_result *res)
{
	char m[32], l[32], k[32], o[32], t[32];

	if (!res->complete) {
		fprintf(out, "%-12s  %-36s %11s %11s %11s %11s %12s  incomplete\n", res->pn, res->desc, "-", "-",
		        "-", "-", "-");
		return;
	}
	fprintf(out, "%-12s  %-36s %11s %11s %11s %11s %12s%s\n", res->pn, res->desc,
	        money_str(m, sizeof m, shown(r, res->unit.material), 2),
	        money_str(l, sizeof l, shown(r, res->unit.labour), 2),
	        money_str(k, sizeof k, shown(r, res->unit.machine), 2),
	        money_str(o, sizeof o, shown(r, res->unit.overhead), 2),
	        money_str(t, sizeof t, shown(r, elems_total(&res->unit)), 2), res->status == 'N' ? "  new" : "");
}

struct family_sum {
	size_t items, incomplete;
	struct cost_elems sum;
	int64_t max_total;
	const char *max_pn;
};

static void print_family_footer(const struct report *r, FILE *out, const struct family_sum *fs)
{
	char avg[32], max[32], cnt[32];
	size_t n = fs->items - fs->incomplete;

	if (n == 0) {
		fprintf(out, "   %s items, none complete\n", group_digits(cnt, sizeof cnt, (long long)fs->items));
		return;
	}
	fprintf(out, "   %s items, average unit cost %s, highest %s (%s)%s\n",
	        group_digits(cnt, sizeof cnt, (long long)fs->items),
	        money_str(avg, sizeof avg, shown(r, div_round(elems_total(&fs->sum), (wide_t)n)), 2),
	        money_str(max, sizeof max, shown(r, fs->max_total), 2), fs->max_pn,
	        fs->incomplete ? ", some incomplete" : "");
}

void report_print(struct report *r, FILE *out)
{
	size_t i = 0, total_incomplete = 0;
	char cnt[32];

	qsort(r->v, r->n, sizeof *r->v, by_family_then_pn);
	if (r->currency[0])
		fprintf(out, "\namounts in %s per stock unit\n", r->currency);
	while (i < r->n) {
		unsigned fam = r->v[i].family;
		const struct family *f = family_get(r->plan, fam);
		struct family_sum fs;

		memset(&fs, 0, sizeof fs);
		fprintf(out, "\n== %s  %s\n", f ? f->code : "??", f ? f->name : "(unknown family)");
		if (!r->summary_only)
			print_header(out);
		for (; i < r->n && r->v[i].family == fam; i++) {
			const struct cost_result *res = &r->v[i];

			if (!r->summary_only)
				print_row(r, out, res);
			fs.items++;
			if (!res->complete) {
				fs.incomplete++;
				continue;
			}
			elems_add(&fs.sum, &res->unit);
			if (fs.max_pn == NULL || elems_total(&res->unit) > fs.max_total) {
				fs.max_total = elems_total(&res->unit);
				fs.max_pn = res->pn;
			}
		}
		print_family_footer(r, out, &fs);
		total_incomplete += fs.incomplete;
	}
	fprintf(out, "\n%s finished goods costed", group_digits(cnt, sizeof cnt, (long long)r->n));
	if (total_incomplete)
		fprintf(out, ", %s incomplete", group_digits(cnt, sizeof cnt, (long long)total_incomplete));
	fputc('\n', out);
}

/* writes a CSV field, quoted if it needs to be */
static void csv_field(FILE *out, const char *s)
{
	if (strpbrk(s, ",\"\n") == NULL) {
		fputs(s, out);
		return;
	}
	fputc('"', out);
	for (; *s; s++) {
		if (*s == '"')
			fputc('"', out);
		fputc(*s, out);
	}
	fputc('"', out);
}

static void csv_amount(FILE *out, int64_t e6)
{
	long long cents = (long long)div_round(e6, 10000);

	fprintf(out, ",%s%lld.%02lld", cents < 0 ? "-" : "", (cents < 0 ? -cents : cents) / 100,
	        (cents < 0 ? -cents : cents) % 100);
}

int report_write_csv(struct report *r, FILE *out)
{
	qsort(r->v, r->n, sizeof *r->v, by_family_then_pn);
	fprintf(out, "family,item,description,status,material,labour,machine,overhead,unit_cost,currency\n");
	for (size_t i = 0; i < r->n; i++) {
		const struct cost_result *res = &r->v[i];
		const struct family *f = family_get(r->plan, res->family);

		csv_field(out, f ? f->code : "");
		fputc(',', out);
		csv_field(out, res->pn);
		fputc(',', out);
		csv_field(out, res->desc);
		fprintf(out, ",%c", res->complete ? (res->status ? res->status : 'A') : 'E');
		if (res->complete) {
			csv_amount(out, shown(r, res->unit.material));
			csv_amount(out, shown(r, res->unit.labour));
			csv_amount(out, shown(r, res->unit.machine));
			csv_amount(out, shown(r, res->unit.overhead));
			csv_amount(out, shown(r, elems_total(&res->unit)));
		} else {
			fputs(",,,,,", out);
		}
		fprintf(out, ",%s\n", r->currency[0] ? r->currency : "");
	}
	return ferror(out) ? -1 : 0;
}
