#include <stddef.h>
#include <stdio.h>
#include <string.h>

#include "db.h"
#include "util.h"

struct field_spec {
	const char *name;
	enum pcat_type type;
	size_t offset;
	size_t size;
};

#define FLD(st, member, type, name) \
	{ name, type, offsetof(struct st, member), sizeof(((struct st *)0)->member) }
#define LOT_FIELDS(st, member, prefix)                                \
	FLD(st, member.std_qty, PCAT_U32, prefix "lot_std"),          \
	FLD(st, member.min_qty, PCAT_U32, prefix "lot_min"),          \
	FLD(st, member.mult, PCAT_U32, prefix "lot_mult"),            \
	FLD(st, member.cover_days, PCAT_U32, prefix "lot_cover")

static const struct field_spec part_fields[] = {
	FLD(part_rec, pn, PCAT_CHAR, "pn"),
	FLD(part_rec, desc, PCAT_CHAR, "desc"),
	FLD(part_rec, uom, PCAT_CHAR, "uom"),
	FLD(part_rec, kind, PCAT_CHAR, "kind"),
	FLD(part_rec, family, PCAT_U8, "family"),
	FLD(part_rec, plan_group, PCAT_U8, "plan_group"),
	FLD(part_rec, ovh_class, PCAT_U8, "ovh_class"),
	LOT_FIELDS(part_rec, lot, ""),
	FLD(part_rec, yield_ppm, PCAT_U32, "yield_ppm"),
	FLD(part_rec, weight_mg, PCAT_U32, "weight_mg"),
	FLD(part_rec, lead_days, PCAT_U16, "lead_days"),
	FLD(part_rec, abc, PCAT_CHAR, "abc"),
	FLD(part_rec, status, PCAT_CHAR, "status"),
	FLD(part_rec, std_cost_e6, PCAT_I64, "std_cost_e6"),
	FLD(part_rec, rev, PCAT_CHAR, "rev"),
	FLD(part_rec, drawing, PCAT_CHAR, "drawing"),
};

static const struct field_spec bom_fields[] = {
	FLD(bom_rec, parent, PCAT_CHAR, "parent"),
	FLD(bom_rec, seq, PCAT_U16, "seq"),
	FLD(bom_rec, flags, PCAT_U16, "flags"),
	FLD(bom_rec, comp, PCAT_CHAR, "comp"),
	FLD(bom_rec, uom, PCAT_CHAR, "uom"),
	FLD(bom_rec, qty_e3, PCAT_U32, "qty_e3"),
	FLD(bom_rec, scrap_ppm, PCAT_U32, "scrap_ppm"),
};

static const struct field_spec oper_fields[] = {
	FLD(oper_rec, pn, PCAT_CHAR, "pn"),
	FLD(oper_rec, opno, PCAT_U16, "opno"),
	FLD(oper_rec, flags, PCAT_U16, "flags"),
	FLD(oper_rec, wc, PCAT_CHAR, "wc"),
	FLD(oper_rec, setup_cmin, PCAT_U32, "setup_cmin"),
	FLD(oper_rec, run_mmin, PCAT_U32, "run_mmin"),
	FLD(oper_rec, crew_e2, PCAT_U32, "crew_e2"),
	FLD(oper_rec, osp_e6, PCAT_I64, "osp_e6"),
};

static const struct field_spec price_fields[] = {
	FLD(price_rec, pn, PCAT_CHAR, "pn"),
	FLD(price_rec, brk_qty, PCAT_U32, "brk_qty"),
	FLD(price_rec, vendor, PCAT_CHAR, "vendor"),
	FLD(price_rec, cur, PCAT_CHAR, "cur"),
	FLD(price_rec, pur_uom, PCAT_CHAR, "pur_uom"),
	FLD(price_rec, conv_e3, PCAT_U32, "conv_e3"),
	FLD(price_rec, price_e6, PCAT_I64, "price_e6"),
	FLD(price_rec, valid_from, PCAT_U32, "valid_from"),
	FLD(price_rec, lead_days, PCAT_U16, "lead_days"),
	FLD(price_rec, spare, PCAT_U16, "spare"),
};

static const struct field_spec wc_fields[] = {
	FLD(wc_rec, wc, PCAT_CHAR, "wc"),
	FLD(wc_rec, desc, PCAT_CHAR, "desc"),
	FLD(wc_rec, dept, PCAT_CHAR, "dept"),
	FLD(wc_rec, labour_e2, PCAT_U32, "labour_e2"),
	FLD(wc_rec, machine_e2, PCAT_U32, "machine_e2"),
	FLD(wc_rec, ovh_bp, PCAT_U32, "ovh_bp"),
	FLD(wc_rec, eff_bp, PCAT_U32, "eff_bp"),
};

static const struct field_spec fx_fields[] = {
	FLD(fx_rec, cur, PCAT_CHAR, "cur"),
	FLD(fx_rec, decimals, PCAT_U32, "decimals"),
	FLD(fx_rec, rate_e9, PCAT_I64, "rate_e9"),
	FLD(fx_rec, valid_from, PCAT_U32, "valid_from"),
	FLD(fx_rec, spare, PCAT_U32, "spare"),
};

static const struct field_spec plgrp_fields[] = {
	FLD(plgrp_rec, id, PCAT_U8, "id"),
	FLD(plgrp_rec, spare1, PCAT_U8, "spare1"),
	FLD(plgrp_rec, spare2, PCAT_U16, "spare2"),
	FLD(plgrp_rec, name, PCAT_CHAR, "name"),
	LOT_FIELDS(plgrp_rec, lot, ""),
};

static const struct field_spec lotov_fields[] = {
	FLD(lotov_rec, pn, PCAT_CHAR, "pn"),
	LOT_FIELDS(lotov_rec, lot, ""),
	FLD(lotov_rec, reason, PCAT_CHAR, "reason"),
	FLD(lotov_rec, valid_from, PCAT_U32, "valid_from"),
};

static const struct field_spec ovhcl_fields[] = {
	FLD(ovhcl_rec, id, PCAT_U8, "id"),
	FLD(ovhcl_rec, spare1, PCAT_U8, "spare1"),
	FLD(ovhcl_rec, spare2, PCAT_U16, "spare2"),
	FLD(ovhcl_rec, name, PCAT_CHAR, "name"),
	FLD(ovhcl_rec, mat_bp, PCAT_U32, "mat_bp"),
	FLD(ovhcl_rec, lab_bp, PCAT_U32, "lab_bp"),
};

static const struct field_spec family_fields[] = {
	FLD(family_rec, id, PCAT_U8, "id"),
	FLD(family_rec, spare1, PCAT_U8, "spare1"),
	FLD(family_rec, spare2, PCAT_U16, "spare2"),
	FLD(family_rec, code, PCAT_CHAR, "code"),
	FLD(family_rec, name, PCAT_CHAR, "name"),
};

struct table_spec {
	const char *name;
	size_t offset;		/* of the table pointer in struct db */
	size_t rec_size;
	size_t key_size;
	const struct field_spec *fields;
	unsigned nfields;
};

#define TABLE(name, member, st, keysize, fields) \
	{ name, offsetof(struct db, member), sizeof(struct st), keysize, fields, \
	  sizeof fields / sizeof fields[0] }

static const struct table_spec tables[] = {
	TABLE("part", part, part_rec, PN_LEN, part_fields),
	TABLE("bom", bom, bom_rec, PN_LEN + 2, bom_fields),
	TABLE("oper", oper, oper_rec, PN_LEN + 2, oper_fields),
	TABLE("price", price, price_rec, PN_LEN + 4, price_fields),
	TABLE("wctr", wctr, wc_rec, WC_LEN, wc_fields),
	TABLE("fx", fx, fx_rec, CUR_LEN, fx_fields),
	TABLE("plgrp", plgrp, plgrp_rec, 1, plgrp_fields),
	TABLE("lotov", lotov, lotov_rec, PN_LEN, lotov_fields),
	TABLE("ovhcl", ovhcl, ovhcl_rec, 1, ovhcl_fields),
	TABLE("family", family, family_rec, 1, family_fields),
};

static void check_layout(const struct db *db, const struct table_spec *ts, const pcat_table *t)
{
	struct pcat_field f;

	if (pcat_record_size(t) != ts->rec_size)
		die("%s: table %s: records of %zu bytes, expected %zu", db->path, ts->name,
		    pcat_record_size(t), ts->rec_size);
	if (pcat_key_size(t) != ts->key_size)
		die("%s: table %s: key of %zu bytes, expected %zu", db->path, ts->name, pcat_key_size(t),
		    ts->key_size);
	for (unsigned i = 0; i < ts->nfields; i++) {
		const struct field_spec *fs = &ts->fields[i];

		if (pcat_field_find(t, fs->name, &f) != 0)
			die("%s: table %s has no field %s", db->path, ts->name, fs->name);
		if (f.type != fs->type || f.offset != fs->offset || f.size != fs->size)
			die("%s: table %s: field %s is %s at %zu size %zu, expected %s at %zu size %zu",
			    db->path, ts->name, fs->name, pcat_type_name(f.type), f.offset, f.size,
			    pcat_type_name(fs->type), fs->offset, fs->size);
	}
}

void db_open(struct db *db, const char *path, unsigned cache_pages)
{
	struct pcat_options opt = { cache_pages, 0 };
	int rc;

	memset(db, 0, sizeof *db);
	db->path = path;
	rc = pcat_open(path, &opt, &db->st);
	if (rc != 0)
		die("%s: %s", path, pcat_strerror(rc));
	for (unsigned i = 0; i < sizeof tables / sizeof tables[0]; i++) {
		const struct table_spec *ts = &tables[i];
		const pcat_table **slot = (const pcat_table **)(void *)((char *)db + ts->offset);

		rc = pcat_table_find(db->st, ts->name, slot);
		if (rc != 0)
			die("%s: table %s: %s", path, ts->name, pcat_strerror(rc));
		check_layout(db, ts, *slot);
	}
}

void db_close(struct db *db)
{
	pcat_close(db->st);
	db->st = NULL;
}

int db_part_get(struct db *db, const char *pn, struct part_rec *out)
{
	struct part_rec key;

	memset(&key, 0, sizeof key);
	field_set(key.pn, sizeof key.pn, pn);
	return pcat_copy(db->st, db->part, &key, out);
}

/* The library calls back with untyped records; these pass them on typed. */
struct typed_cb {
	union {
		part_fn part;
		bom_fn bom;
		oper_fn oper;
		price_fn price;
	} fn;
	void *arg;
};

static int part_cb(const void *rec, void *arg)
{
	const struct typed_cb *cb = arg;

	return cb->fn.part(rec, cb->arg);
}

static int bom_cb(const void *rec, void *arg)
{
	const struct typed_cb *cb = arg;

	return cb->fn.bom(rec, cb->arg);
}

static int oper_cb(const void *rec, void *arg)
{
	const struct typed_cb *cb = arg;

	return cb->fn.oper(rec, cb->arg);
}

static int price_cb(const void *rec, void *arg)
{
	const struct typed_cb *cb = arg;

	return cb->fn.price(rec, cb->arg);
}

int db_part_scan(struct db *db, part_fn fn, void *arg)
{
	struct typed_cb cb = { .fn.part = fn, .arg = arg };

	return pcat_scan(db->st, db->part, part_cb, &cb);
}

int db_bom_scan(struct db *db, bom_fn fn, void *arg)
{
	struct typed_cb cb = { .fn.bom = fn, .arg = arg };

	return pcat_scan(db->st, db->bom, bom_cb, &cb);
}

int db_bom_lines(struct db *db, const char *parent, bom_fn fn, void *arg)
{
	struct typed_cb cb = { .fn.bom = fn, .arg = arg };
	struct bom_rec key;

	memset(&key, 0, sizeof key);
	field_set(key.parent, sizeof key.parent, parent);
	return pcat_range(db->st, db->bom, &key, PN_LEN, bom_cb, &cb);
}

int db_operations(struct db *db, const char *pn, oper_fn fn, void *arg)
{
	struct typed_cb cb = { .fn.oper = fn, .arg = arg };
	struct oper_rec key;

	memset(&key, 0, sizeof key);
	field_set(key.pn, sizeof key.pn, pn);
	return pcat_range(db->st, db->oper, &key, PN_LEN, oper_cb, &cb);
}

int db_price_breaks(struct db *db, const char *pn, price_fn fn, void *arg)
{
	struct typed_cb cb = { .fn.price = fn, .arg = arg };
	struct price_rec key;

	memset(&key, 0, sizeof key);
	field_set(key.pn, sizeof key.pn, pn);
	return pcat_range(db->st, db->price, &key, PN_LEN, price_cb, &cb);
}

int db_scan(struct db *db, const pcat_table *t, pcat_visit fn, void *arg)
{
	return pcat_scan(db->st, t, fn, arg);
}

void db_set_pins(struct db *db, unsigned depth)
{
	int rc = pcat_set_pins(db->st, depth);

	if (rc != 0)
		die("%s: cannot pin %u pages: %s", db->path, depth, pcat_strerror(rc));
}

uint32_t db_count(const pcat_table *t)
{
	return pcat_record_count(t);
}

void db_print_stats(const struct db *db)
{
	struct pcat_stats s;

	pcat_get_stats(db->st, &s);
	fprintf(stderr, "%s: %u page buffers of %u bytes: %llu requests, %llu hits, %llu reads, %llu replaced\n",
	        progname, s.cache_pages, s.page_size, (unsigned long long)s.fetches,
	        (unsigned long long)s.hits, (unsigned long long)s.reads, (unsigned long long)s.evictions);
	fprintf(stderr, "%s: up to %u pins: %llu taken, %llu given up\n", progname, s.pin_limit,
	        (unsigned long long)s.pins, (unsigned long long)s.pins_given_up);
}

static void report_problem(const char *msg, void *arg)
{
	const struct db *db = arg;

	printf("%s: %s\n", db->path, msg);
}

int db_check(struct db *db)
{
	int rc = pcat_verify(db->st, report_problem, db);

	if (rc < 0)
		die("%s: %s", db->path, pcat_strerror(rc));
	return rc;
}
