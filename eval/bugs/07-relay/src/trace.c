#include "trace.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int trace_load(struct trace *t, const char *file)
{
	FILE *f = fopen(file, "r");
	if (!f)
		return -1;

	size_t cap = 0;
	char line[1024];
	t->paths = NULL;
	t->n = 0;
	while (fgets(line, sizeof line, f)) {
		line[strcspn(line, "\r\n")] = '\0';
		if (line[0] == '\0' || line[0] == '#')
			continue;
		char *sp = strchr(line, ' ');
		if (!sp || strncmp(line, "GET", 3) != 0)
			continue;   /* the relay only serves GETs */
		char *path = sp + 1;
		while (*path == ' ')
			path++;
		if (*path != '/')
			continue;
		if (t->n == cap) {
			cap = cap ? cap * 2 : 1024;
			char **p = realloc(t->paths, cap * sizeof *p);
			if (!p) {
				fclose(f);
				return -1;
			}
			t->paths = p;
		}
		t->paths[t->n] = strdup(path);
		if (!t->paths[t->n]) {
			fclose(f);
			return -1;
		}
		t->n++;
	}
	fclose(f);
	return 0;
}

void trace_free(struct trace *t)
{
	for (size_t i = 0; i < t->n; i++)
		free(t->paths[i]);
	free(t->paths);
	t->paths = NULL;
	t->n = 0;
}
