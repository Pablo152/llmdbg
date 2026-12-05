/* Expiry timing wheel with one-second ticks.
 *
 * Level 0 has 256 one-second slots, level 1 has 64 slots of 256 seconds,
 * and anything further out waits on a single overflow list.  Entries move
 * down a level when the wheel reaches their slot.  An entry fires on the
 * tick at which the clock reaches its expiry time. */
#ifndef RRC_WHEEL_H
#define RRC_WHEEL_H

#include <stddef.h>
#include <stdint.h>

#include "list.h"

#define WHEEL_L0_BITS 8
#define WHEEL_L1_BITS 6
#define WHEEL_L0 (1u << WHEEL_L0_BITS)
#define WHEEL_L1 (1u << WHEEL_L1_BITS)
#define WHEEL_SPAN (WHEEL_L0 * WHEEL_L1)

enum { WK_RRSET = 1, WK_NEG = 2 };

struct wentry {
	struct dlink link;
	uint32_t expire;
	uint8_t kind;
	uint8_t level;
};

struct wheel {
	struct dlink l0[WHEEL_L0];
	struct dlink l1[WHEEL_L1];
	struct dlink far;
	uint32_t now;
	size_t count;
	unsigned long fired;
	unsigned long cascaded;
};

typedef void (*wheel_fire_fn)(struct wentry *e, void *arg);

void wheel_init(struct wheel *w, uint32_t now);
void wheel_add(struct wheel *w, struct wentry *e);
void wheel_del(struct wheel *w, struct wentry *e);
void wheel_advance(struct wheel *w, uint32_t to, wheel_fire_fn fire, void *arg);

/* Audit helper: 1 if e sits in the slot its expiry time calls for. */
int wheel_placed(const struct wheel *w, const struct wentry *e);

#endif
