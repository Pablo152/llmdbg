/* recent.h - the last few events of a channel, oldest overwritten first */
#ifndef RECENT_H
#define RECENT_H

#include <stdint.h>

#define RECENT_LEN	16u	/* power of two */

struct recent_ent {
	uint64_t t;
	uint32_t seq;
	int32_t value;
};

struct recent {
	uint32_t pos;		/* events pushed so far */
	struct recent_ent e[RECENT_LEN];
};

void recent_init(struct recent *r);
void recent_push(struct recent *r, uint64_t t, uint32_t seq, int32_t value);
unsigned recent_count(const struct recent *r);

/* age 0 is the newest; age must be below recent_count(). */
const struct recent_ent *recent_get(const struct recent *r, unsigned age);

/* Mean of the values held, times 100, rounded half away from zero. */
int64_t recent_mean_x100(const struct recent *r);

#endif
