/* conf.h - capture configuration file
 *
 *   # comment
 *   title   "text"
 *   ring    SIZE            bytes per source ring, k and m suffixes allowed
 *   events  COUNT           events per source
 *   source  NAME profile=PROFILE seed=SEED [events=COUNT]
 */
#ifndef CONF_H
#define CONF_H

#include <stddef.h>
#include <stdint.h>

#include "frame.h"

#define CONF_MAX_SOURCES 8
#define CONF_TITLE_MAX	80

struct conf_source {
	char name[FRAME_NAME_MAX];
	char profile[FRAME_NAME_MAX];
	uint64_t seed;
	uint32_t events;	/* 0: the file's default */
	int line;
};

struct conf {
	const char *path;
	char title[CONF_TITLE_MAX];
	size_t ring_size;
	uint32_t events;
	struct conf_source src[CONF_MAX_SOURCES];
	unsigned nsrc;
};

void conf_defaults(struct conf *c);

/* Read a configuration file; dies with file:line on errors. */
void conf_load(struct conf *c, const char *path);

/* Events for source i, after defaults. */
uint32_t conf_events(const struct conf *c, unsigned i);

/* Parse "123", "64k", "1m"; returns -1 on error.  Suffixes multiply by
 * 1024 when binary is set, else by 1000. */
int conf_parse_count(const char *s, int binary, uint64_t *out);

#endif
