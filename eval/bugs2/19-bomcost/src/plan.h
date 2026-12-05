/*
 * Planning master data: product families, planning groups with their
 * default lot policies, overhead classes, and the plant's lot size
 * overrides.
 */
#ifndef PLAN_H
#define PLAN_H

#include <stddef.h>
#include <stdint.h>

#include "db.h"

struct family {
	int defined;
	char code[5];
	char name[25];
};

struct plan_group {
	int defined;
	char name[29];
	struct lot_policy lot;
};

struct ovh_class {
	int defined;
	char name[21];
	uint32_t mat_bp;
	uint32_t lab_bp;
};

struct lot_override {
	char pn[PN_LEN + 1];
	char reason[13];
	struct lot_policy lot;
};

struct plan {
	struct family fam[256];
	struct plan_group grp[256];
	struct ovh_class ovh[256];
	struct lot_override *ov;
	size_t nov;
	struct lot_policy no_policy;
};

void plan_load(struct plan *pl, struct db *db);
void plan_free(struct plan *pl);

const struct family *family_get(const struct plan *pl, unsigned id);
int family_by_code(const struct plan *pl, const char *code);
const struct lot_policy *plan_group_lot(const struct plan *pl, unsigned id);
const struct ovh_class *ovh_class_get(const struct plan *pl, unsigned id);
const struct lot_override *lot_override_find(const struct plan *pl, const char *pn);

#endif
