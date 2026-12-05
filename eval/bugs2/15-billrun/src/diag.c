#include "diag.h"

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>

static int n_errors;
static int n_warnings;
static int limit = 50;
static int shown;

static void emit(const char *kind, const char *path, long line, const char *fmt, va_list ap)
{
    if (limit > 0 && shown >= limit) {
        if (shown == limit)
            fprintf(stderr, "billrun: further messages suppressed\n");
        shown++;
        return;
    }
    shown++;
    if (line > 0)
        fprintf(stderr, "billrun: %s:%ld: %s: ", path, line, kind);
    else
        fprintf(stderr, "billrun: %s: %s: ", path, kind);
    vfprintf(stderr, fmt, ap);
    fputc('\n', stderr);
}

void diag_error(const char *path, long line, const char *fmt, ...)
{
    va_list ap;

    n_errors++;
    va_start(ap, fmt);
    emit("error", path, line, fmt, ap);
    va_end(ap);
}

void diag_warn(const char *path, long line, const char *fmt, ...)
{
    va_list ap;

    n_warnings++;
    va_start(ap, fmt);
    emit("warning", path, line, fmt, ap);
    va_end(ap);
}

void diag_fatal(const char *fmt, ...)
{
    va_list ap;

    fputs("billrun: ", stderr);
    va_start(ap, fmt);
    vfprintf(stderr, fmt, ap);
    va_end(ap);
    fputc('\n', stderr);
    exit(2);
}

int diag_errors(void)
{
    return n_errors;
}

int diag_warnings(void)
{
    return n_warnings;
}

void diag_set_limit(int max_messages)
{
    limit = max_messages;
}
