#ifndef RELAY_TRACE_H
#define RELAY_TRACE_H

#include <stddef.h>

/* A recorded request trace: one "METHOD PATH" per line, '#' comments. */
struct trace {
	char **paths;
	size_t n;
};

int trace_load(struct trace *t, const char *file);
void trace_free(struct trace *t);

#endif
