/* catalog.h - source profiles and their channels (tables in catalog_tab.c) */
#ifndef CATALOG_H
#define CATALOG_H

#include <stdint.h>

#define CATALOG_MAX_SAMPLES 64
#define CATALOG_MAX_BLOB_KIB 7

enum vmodel {
	VM_LATENCY,	/* a base, b spread, c tail events per mille */
	VM_GAUGE,	/* a low, b high, c largest step */
	VM_COUNT,	/* a largest increment */
	VM_SIZE,	/* a smallest, b largest, log uniform */
	VM_RATIO,	/* a low, b high, uniform */
	VM_CODE,	/* a code set */
};

enum pmodel {
	PM_NONE,
	PM_TEXT,	/* parg: template group */
	PM_TAGS,	/* parg: template group */
	PM_SAMPLES,	/* parg: largest number of 16-bit samples */
	PM_BLOB,	/* parg: largest size in KiB, lines of the "dump" group */
};

struct chan_def {
	const char *name;
	const char *unit;
	uint16_t weight;	/* relative frequency of bursts */
	uint8_t burst;		/* mean events per burst */
	uint8_t vmodel;
	int32_t a, b, c;
	uint8_t pmodel;
	uint8_t parg;
};

struct profile {
	const char *name;
	const char *desc;
	const struct chan_def *chans;
	unsigned nchan;
};

struct code_set {
	const char *name;
	const int32_t *codes;
	const uint16_t *weights;
	unsigned n;
};

extern const struct profile profiles[];
extern const unsigned profiles_len;
extern const struct code_set code_sets[];
extern const unsigned code_sets_len;

const struct profile *catalog_find(const char *name);

/* Check every table entry; dies on the first bad one. */
void catalog_validate(void);

const char *vmodel_name(unsigned m);
const char *pmodel_name(unsigned m);

/* Longest channel name in a profile. */
unsigned catalog_name_width(const struct profile *p);

#endif
