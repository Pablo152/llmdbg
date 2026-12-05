#ifndef BILLRUN_CARDREG_H
#define BILLRUN_CARDREG_H

#include <stddef.h>
#include <stdint.h>

#include "account.h"
#include "period.h"

/*
 * The concession register: the cards the concession authority knows about,
 * from its periodic extract (cardreg_tab.c).  The extract identifies a card
 * only by the CRC-32 of its normalised number.
 */

enum card_class { CC_PEN = 1, CC_VET, CC_HCC, CC_LIH, CC_MED, CC_LSE };
enum card_state { CS_ACTIVE = 'A', CS_CANCELLED = 'C' };

struct cardreg_entry {
    uint32_t key;           /* CRC-32 of the normalised card number */
    unsigned char cls;      /* enum card_class */
    char state;             /* enum card_state */
    int from;               /* first day of validity */
    int to;                 /* last day of validity */
};

extern const struct cardreg_entry cardreg_table[];
extern const int cardreg_count;
extern const char cardreg_extract[];

/* A card may still be used this many days after it expires. */
#define CARD_GRACE_DAYS 28

enum cover_status {
    CV_NONE,        /* no concession on the account */
    CV_OK,          /* the card can be used */
    CV_NOT_YET,     /* not valid yet */
    CV_EXPIRED,     /* expired, and the grace period is over */
    CV_CANCELLED,
    CV_UNKNOWN,     /* not in the register, or registered for another concession */
    CV_NSTATUS
};

/* When a card can be used, according to the register. */
struct card_window {
    int from;       /* first day of validity */
    int valid_to;   /* expiry date (last valid day) */
    int end;        /* first day it can no longer be used, after the grace period */
};

int card_normalise(const char *card, char *out, size_t n);
uint32_t card_key(const char *norm);
const struct cardreg_entry *cardreg_find(uint32_t key);
int cardreg_check(const char *card, int cls, const struct period *p, struct card_window *w);
const char *cover_status_name(int status);

#endif
