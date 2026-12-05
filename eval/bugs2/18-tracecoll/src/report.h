/* report.h - the capture report */
#ifndef REPORT_H
#define REPORT_H

#include "conf.h"
#include "consumer.h"
#include "decode.h"
#include "fmt.h"
#include "producer.h"

void report_header(struct outbuf *o, const struct conf *c);
void report_source(struct outbuf *o, const struct source *s,
		   const struct decoder *d);
void report_totals(struct outbuf *o, const struct source *src,
		   const struct decoder *dec, unsigned n);

/* Transport statistics; these depend on thread timing. */
void report_transport(struct outbuf *o, const struct source *src,
		      unsigned n, const struct consumer *c);

#endif
