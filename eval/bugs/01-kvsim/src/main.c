/* kvsim: replays a command script against an in-memory LRU cache with
   per-key deadlines and prints one reply per command, like a cache
   client would see them. */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "cache.h"
#include "cmd.h"
#include "util.h"

#define MAX_LINE 1024

static void usage(void)
{
    fprintf(stderr,
            "usage: kvsim [-m max_bytes] [-c] script\n"
            "  -m N   memory limit in bytes (default 16384)\n"
            "  -c     cross-check the cache after every command\n");
    exit(2);
}

static char *read_file(const char *path, size_t *len)
{
    FILE *f = fopen(path, "rb");
    char *buf;
    long n;

    if (!f)
        die("cannot open %s", path);
    if (fseek(f, 0, SEEK_END) != 0 || (n = ftell(f)) < 0)
        die("cannot size %s", path);
    rewind(f);
    buf = xmalloc((size_t)n + 1);
    if (fread(buf, 1, (size_t)n, f) != (size_t)n)
        die("short read on %s", path);
    buf[n] = '\0';
    fclose(f);
    *len = (size_t)n;
    return buf;
}

int main(int argc, char **argv)
{
    struct cache cache;
    struct cmd_ctx ctx;
    size_t max_bytes = 16384, len;
    int opt, check = 0, errors = 0;
    char *script, *p, *end;

    while ((opt = getopt(argc, argv, "m:c")) != -1) {
        switch (opt) {
        case 'm': {
            uint64_t v;
            if (parse_u64(optarg, &v) != 0 || v == 0)
                usage();
            max_bytes = (size_t)v;
            break;
        }
        case 'c':
            check = 1;
            break;
        default:
            usage();
        }
    }
    if (optind + 1 != argc)
        usage();

    /* Replies are followed live (tail -f, CI logs); do not hold them back. */
    setvbuf(stdout, NULL, _IOLBF, 0);

    script = read_file(argv[optind], &len);
    cache_init(&cache, max_bytes);
    ctx.cache = &cache;
    ctx.out = stdout;
    ctx.lineno = 0;
    ctx.verbose = 0;

    for (p = script, end = script + len; p < end; ) {
        char line[MAX_LINE];
        char *argvv[CMD_MAX_ARGS];
        size_t lens[CMD_MAX_ARGS];
        char *nl = memchr(p, '\n', (size_t)(end - p));
        size_t n = nl ? (size_t)(nl - p) : (size_t)(end - p);
        int ac;

        ctx.lineno++;
        if (n >= sizeof line)
            die("%s:%d: line too long", argv[optind], ctx.lineno);
        memcpy(line, p, n);
        line[n] = '\0';
        p += n + (nl ? 1 : 0);

        ac = cmd_split(line, argvv, lens);
        if (ac == 0)
            continue;
        if (ac < 0 || cmd_exec(&ctx, ac, argvv, lens) != 0) {
            fprintf(stdout, "[%03d] (error) bad command\n", ctx.lineno);
            errors++;
            continue;
        }
        if (check && cache_check(&cache) != 0)
            die("%s:%d: cache inconsistent", argv[optind], ctx.lineno);
    }

    printf("done: %d line(s), %d error(s), %zu key(s) left\n", ctx.lineno,
           errors, cache.table.count);
    cache_destroy(&cache);
    free(script);
    return errors ? 1 : 0;
}
