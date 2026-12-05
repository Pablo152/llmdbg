/*
 * Access to the plant catalogue: the tables bomcost uses, with their
 * records as C structs (schema.h).
 */
#ifndef DB_H
#define DB_H

#include "pcat.h"
#include "schema.h"

/* page buffers */
#define DB_CACHE_PAGES 20

struct db {
	pcat *st;
	const char *path;
	const pcat_table *part;
	const pcat_table *bom;
	const pcat_table *oper;
	const pcat_table *price;
	const pcat_table *wctr;
	const pcat_table *fx;
	const pcat_table *plgrp;
	const pcat_table *lotov;
	const pcat_table *ovhcl;
	const pcat_table *family;
};

typedef int (*part_fn)(const struct part_rec *p, void *arg);
typedef int (*bom_fn)(const struct bom_rec *b, void *arg);
typedef int (*oper_fn)(const struct oper_rec *o, void *arg);
typedef int (*price_fn)(const struct price_rec *pr, void *arg);

/* Opens the catalogue and checks the record layouts.  Exits on errors. */
void db_open(struct db *db, const char *path, unsigned cache_pages);
void db_close(struct db *db);

/* Copies the part record with the given part number; PCAT_ENOTFOUND if none. */
int db_part_get(struct db *db, const char *pn, struct part_rec *out);

int db_part_scan(struct db *db, part_fn fn, void *arg);
int db_bom_scan(struct db *db, bom_fn fn, void *arg);
int db_bom_lines(struct db *db, const char *parent, bom_fn fn, void *arg);
int db_operations(struct db *db, const char *pn, oper_fn fn, void *arg);
int db_price_breaks(struct db *db, const char *pn, price_fn fn, void *arg);

/* Iterates over one of the small tables (wctr, fx, plgrp, lotov, ovhcl, family). */
int db_scan(struct db *db, const pcat_table *t, pcat_visit fn, void *arg);

/* Lets callbacks keep `depth` nested iterations' records (see pcat.h). */
void db_set_pins(struct db *db, unsigned depth);

uint32_t db_count(const pcat_table *t);
void db_print_stats(const struct db *db);
int db_check(struct db *db);

#endif
