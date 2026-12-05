#ifndef TALLY_TXN_H
#define TALLY_TXN_H

#include <stdint.h>

enum txn_kind { TX_SALE, TX_REFUND, TX_VOID };

enum refund_reason {
	RR_NONE,
	RR_DAMAGED,
	RR_WRONG_ITEM,
	RR_NOT_NEEDED,
	RR_PRICE_MATCH,
	RR_OTHER,
	RR_COUNT
};

/*
 * One point-of-sale transaction.  Export line format, space separated:
 *
 *   <unix time> <store> <kind> <amount> <currency> <receipt> [<reason>]
 *
 * e.g. "1710234843 S03 SALE 1299 EUR R03-0012345".  The amount is in the
 * currency's minor unit; <reason> is present on refunds only.
 */
struct txn {
	int64_t when;
	unsigned store;          /* S01 -> 1 */
	enum txn_kind kind;
	int64_t amount;          /* minor units of currency */
	char currency[4];
	char receipt[16];
	enum refund_reason reason;
};

/* Returns 0 on success, -1 if the line is malformed. */
int txn_parse(const char *line, struct txn *t);

const char *txn_reason_name(enum refund_reason r);

#endif
