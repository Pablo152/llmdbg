/* check.h - compare what the collector received with what the sources sent */
#ifndef CHECK_H
#define CHECK_H

#include "decode.h"
#include "fmt.h"
#include "producer.h"

/* Stream-level checks (sequence numbers, end-of-stream counts); prints one
 * summary line and a line per problem, returns the number of problems. */
unsigned check_streams(struct outbuf *o, const struct source *src,
		       const struct decoder *dec, unsigned n);

/* Per-channel totals against the sources' own; prints a line per channel
 * that differs and a verdict, returns the number of channels that differ. */
unsigned check_channels(struct outbuf *o, const struct source *src,
			const struct decoder *dec, unsigned n);

#endif
