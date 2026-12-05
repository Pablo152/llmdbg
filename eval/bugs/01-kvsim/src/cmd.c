#include "cmd.h"

#include <ctype.h>
#include <stdarg.h>
#include <inttypes.h>
#include <string.h>
#include <strings.h>

#include "cache.h"
#include "entry.h"
#include "util.h"

int cmd_split(char *line, char **argv, size_t *lens)
{
    char *r = line, *w = line;
    int argc = 0;

    for (;;) {
        while (*r == ' ' || *r == '\t' || *r == '\r' || *r == '\n')
            r++;
        if (*r == '\0' || (*r == '#' && argc == 0))
            break;
        if (argc == CMD_MAX_ARGS)
            return -1;
        argv[argc] = w;
        if (*r == '"') {
            r++;
            while (*r && *r != '"') {
                if (*r == '\\' && (r[1] == '"' || r[1] == '\\'))
                    r++;
                *w++ = *r++;
            }
            if (*r != '"')
                return -1;
            r++;
            if (*r && !isspace((unsigned char)*r))
                return -1;
        } else {
            while (*r && !isspace((unsigned char)*r))
                *w++ = *r++;
        }
        lens[argc] = (size_t)(w - argv[argc]);
        argc++;
        if (*r)
            r++;
        *w++ = '\0';
    }
    return argc;
}

static void reply(struct cmd_ctx *ctx, const char *fmt, ...)
    __attribute__((format(printf, 2, 3)));

static void reply(struct cmd_ctx *ctx, const char *fmt, ...)
{
    va_list ap;

    fprintf(ctx->out, "[%03d] ", ctx->lineno);
    va_start(ap, fmt);
    vfprintf(ctx->out, fmt, ap);
    va_end(ap);
    fputc('\n', ctx->out);
}

static void reply_value(struct cmd_ctx *ctx, const struct entry *e)
{
    const size_t shown = 60;

    if (!e) {
        reply(ctx, "(nil)");
    } else if (e->vlen <= shown) {
        reply(ctx, "\"%s\"", e->val);
    } else {
        reply(ctx, "\"%.*s...\" (%zu bytes)", (int)shown, e->val, e->vlen);
    }
}

static int do_set(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    uint64_t ttl = 0;

    if (argc == 5 && strcasecmp(argv[3], "EX") == 0) {
        if (parse_u64(argv[4], &ttl) != 0 || ttl == 0)
            return -1;
    } else if (argc != 3) {
        return -1;
    }
    cache_set(ctx->cache, argv[1], argv[2], lens[2], ttl);
    reply(ctx, "OK");
    return 0;
}

static int do_get(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    (void)lens;
    if (argc != 2)
        return -1;
    reply_value(ctx, cache_get(ctx->cache, argv[1]));
    return 0;
}

static int do_del(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    int n = 0;

    (void)lens;
    if (argc < 2)
        return -1;
    for (int i = 1; i < argc; i++)
        if (cache_del(ctx->cache, argv[i]) == CACHE_OK)
            n++;
    reply(ctx, "(integer) %d", n);
    return 0;
}

static int do_expire(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    uint64_t ttl;

    (void)lens;
    if (argc != 3 || parse_u64(argv[2], &ttl) != 0)
        return -1;
    reply(ctx, "(integer) %d",
          cache_expire(ctx->cache, argv[1], ttl) == CACHE_OK ? 1 : 0);
    return 0;
}

static int do_persist(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    (void)lens;
    if (argc != 2)
        return -1;
    reply(ctx, "(integer) %d",
          cache_persist(ctx->cache, argv[1]) == CACHE_OK ? 1 : 0);
    return 0;
}

static int do_ttl(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    (void)lens;
    if (argc != 2)
        return -1;
    reply(ctx, "(integer) %" PRId64, cache_ttl(ctx->cache, argv[1]));
    return 0;
}

static int do_incr(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    int64_t by = 1, v;

    (void)lens;
    if (argc == 3) {
        if (parse_i64(argv[2], &by) != 0)
            return -1;
    } else if (argc != 2) {
        return -1;
    }
    if (cache_incr(ctx->cache, argv[1], by, &v) != CACHE_OK) {
        reply(ctx, "(error) value is not an integer");
        return 0;
    }
    reply(ctx, "(integer) %" PRId64, v);
    return 0;
}

static int do_append(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    size_t n;

    if (argc != 3)
        return -1;
    cache_append(ctx->cache, argv[1], argv[2], lens[2], &n);
    reply(ctx, "(integer) %zu", n);
    return 0;
}

static int do_tick(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    uint64_t s;
    size_t n;

    (void)lens;
    if (argc != 2 || parse_u64(argv[1], &s) != 0)
        return -1;
    n = cache_tick(ctx->cache, s);
    reply(ctx, "t=%" PRIu64 " expired=%zu live=%zu", ctx->cache->now, n,
          ctx->cache->table.count);
    return 0;
}

static int do_keys(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    struct entry *found[64];
    size_t n;

    (void)lens;
    if (argc > 2)
        return -1;
    n = cache_keys(ctx->cache, argc == 2 ? argv[1] : "", found, 64);
    reply(ctx, "%zu key(s)", n);
    for (size_t i = 0; i < n; i++)
        fprintf(ctx->out, "      %zu) %s\n", i + 1, found[i]->key);
    return 0;
}

static int do_stats(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    const struct cache *c = ctx->cache;
    const struct cache_stats *s = &c->stats;

    (void)argv;
    (void)lens;
    if (argc != 1)
        return -1;
    reply(ctx, "keys=%zu bytes=%zu/%zu sets=%" PRIu64 " gets=%" PRIu64
          " hits=%" PRIu64 " misses=%" PRIu64 " deleted=%" PRIu64
          " evicted=%" PRIu64 " expired=%" PRIu64,
          c->table.count, c->bytes, c->max_bytes, s->sets, s->gets, s->hits,
          s->misses, s->deletes, s->evicted, s->expired);
    return 0;
}

static int do_check(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    int rc;

    (void)argv;
    (void)lens;
    if (argc != 1)
        return -1;
    rc = cache_check(ctx->cache);
    if (rc == 0)
        reply(ctx, "consistent");
    else
        reply(ctx, "(error) inconsistent (%d)", rc);
    return 0;
}

struct command {
    const char *name;
    int (*fn)(struct cmd_ctx *, int, char **, size_t *);
};

static const struct command commands[] = {
    { "SET",     do_set },
    { "GET",     do_get },
    { "DEL",     do_del },
    { "EXPIRE",  do_expire },
    { "PERSIST", do_persist },
    { "TTL",     do_ttl },
    { "INCR",    do_incr },
    { "INCRBY",  do_incr },
    { "APPEND",  do_append },
    { "TICK",    do_tick },
    { "KEYS",    do_keys },
    { "STATS",   do_stats },
    { "CHECK",   do_check },
};

int cmd_exec(struct cmd_ctx *ctx, int argc, char **argv, size_t *lens)
{
    for (size_t i = 0; i < sizeof commands / sizeof commands[0]; i++) {
        if (strcasecmp(argv[0], commands[i].name) == 0) {
            if (strcasecmp(argv[0], "INCRBY") == 0 && argc != 3)
                return -1;
            return commands[i].fn(ctx, argc, argv, lens);
        }
    }
    return -1;
}
