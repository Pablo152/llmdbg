#ifndef KVSIM_CMD_H
#define KVSIM_CMD_H

#include <stddef.h>
#include <stdio.h>

struct cache;

#define CMD_MAX_ARGS 8

struct cmd_ctx {
    struct cache *cache;
    FILE *out;
    int lineno;
    int verbose;
};

/* Splits line in place into at most CMD_MAX_ARGS tokens.  Double-quoted
   tokens may contain blanks and the escapes \" and \\.  Returns the number
   of tokens, 0 for blank lines and comments, -1 on a syntax error. */
int cmd_split(char *line, char **argv, size_t *lens);

/* Runs one command.  Returns 0 on success, -1 on a usage error. */
int cmd_exec(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens);

#endif
