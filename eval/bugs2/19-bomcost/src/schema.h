/*
 * Record layouts of the catalogue tables used by bomcost.  They must match
 * the schemas in the catalogue file; db_open() checks every field.
 *
 * Money amounts are integers in millionths of the currency unit (_e6),
 * quantities in thousandths of their unit (_e3) unless noted otherwise.
 */
#ifndef SCHEMA_H
#define SCHEMA_H

#include <stdint.h>

#define PN_LEN 16
#define WC_LEN 8
#define UOM_LEN 4
#define CUR_LEN 4

/* part kinds */
#define KIND_PURCHASED 'P'
#define KIND_MADE 'M'
#define KIND_KIT 'K'		/* phantom: exploded into its parent */
#define KIND_FINISHED 'F'

struct lot_policy {
	uint32_t std_qty;	/* standard lot, stock units; 0 = none */
	uint32_t min_qty;	/* minimum lot */
	uint32_t mult;		/* lots are multiples of this; 0 or 1 = any */
	uint32_t cover_days;	/* planning only */
};

/* table "part" */
struct part_rec {
	char pn[PN_LEN];
	char desc[36];
	char uom[UOM_LEN];	/* stock unit */
	char kind;
	uint8_t family;
	uint8_t plan_group;
	uint8_t ovh_class;
	struct lot_policy lot;
	uint32_t yield_ppm;	/* good output per input, 0 = 100% */
	uint32_t weight_mg;	/* mass of one piece, 0 = unknown */
	uint16_t lead_days;
	char abc;
	char status;		/* 'A' active, 'N' new, 'O' obsolete */
	int64_t std_cost_e6;	/* frozen standard, base currency per stock unit */
	char rev[4];
	char drawing[12];
};

/* table "bom", key parent + seq */
struct bom_rec {
	char parent[PN_LEN];
	uint16_t seq;
	uint16_t flags;
	char comp[PN_LEN];
	char uom[UOM_LEN];	/* unit of qty_e3 */
	uint32_t qty_e3;	/* per one parent stock unit */
	uint32_t scrap_ppm;
};

#define BOMF_REFERENCE 0x0001	/* drawing reference only, not costed */

/* table "oper", key pn + opno */
struct oper_rec {
	char pn[PN_LEN];
	uint16_t opno;
	uint16_t flags;
	char wc[WC_LEN];
	uint32_t setup_cmin;	/* per lot, hundredths of a minute */
	uint32_t run_mmin;	/* per piece, thousandths of a minute */
	uint32_t crew_e2;	/* people, hundredths */
	int64_t osp_e6;		/* outside processing, base currency per piece */
};

#define OPF_INACTIVE 0x0001

/* table "price", key pn + brk_qty */
struct price_rec {
	char pn[PN_LEN];
	uint32_t brk_qty;	/* from this many purchase units */
	char vendor[8];
	char cur[CUR_LEN];
	char pur_uom[UOM_LEN];
	uint32_t conv_e3;	/* stock units per purchase unit */
	int64_t price_e6;	/* per purchase unit, in cur */
	uint32_t valid_from;	/* yyyymmdd */
	uint16_t lead_days;
	uint16_t spare;
};

/* table "wctr" */
struct wc_rec {
	char wc[WC_LEN];
	char desc[28];
	char dept[4];
	uint32_t labour_e2;	/* per person-hour, base currency, hundredths */
	uint32_t machine_e2;	/* per machine hour */
	uint32_t ovh_bp;	/* overhead on labour, basis points */
	uint32_t eff_bp;	/* efficiency, 10000 = 100% */
};

/* table "fx" */
struct fx_rec {
	char cur[CUR_LEN];
	uint32_t decimals;
	int64_t rate_e9;	/* base currency per unit, billionths */
	uint32_t valid_from;
	uint32_t spare;
};

/* table "plgrp" */
struct plgrp_rec {
	uint8_t id;
	uint8_t spare1;
	uint16_t spare2;
	char name[28];
	struct lot_policy lot;
};

/* table "lotov": plant lot size overrides */
struct lotov_rec {
	char pn[PN_LEN];
	struct lot_policy lot;
	char reason[12];
	uint32_t valid_from;
};

/* table "ovhcl" */
struct ovhcl_rec {
	uint8_t id;
	uint8_t spare1;
	uint16_t spare2;
	char name[20];
	uint32_t mat_bp;	/* on purchased material */
	uint32_t lab_bp;	/* on own labour */
};

/* table "family" */
struct family_rec {
	uint8_t id;
	uint8_t spare1;
	uint16_t spare2;
	char code[4];
	char name[24];
};

#endif
