#ifndef KVSIM_EXPIRY_H
#define KVSIM_EXPIRY_H

#include <stddef.h>
#include <stdint.h>

struct entry;

/* Binary min-heap of expiry deadlines.  Each node keeps its deadline next
   to the entry pointer so sifting does not have to touch the entries more
   than to record their new position. */
struct exp_node {
    uint64_t when;
    struct entry *e;
};

struct expiry {
    struct exp_node *v;
    size_t n;
    size_t cap;
};

void expiry_init(struct expiry *x);
void expiry_destroy(struct expiry *x);
void expiry_push(struct expiry *x, struct entry *e, uint64_t when);
void expiry_remove(struct expiry *x, struct entry *e);
void expiry_update(struct expiry *x, struct entry *e, uint64_t when);
void expiry_retarget(struct expiry *x, struct entry *old, struct entry *e,
                     uint64_t when);
int expiry_due(const struct expiry *x, uint64_t now);
struct entry *expiry_pop(struct expiry *x);
int expiry_check(const struct expiry *x);

#endif
