#include "strutil.h"

#include <errno.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>

static int is_space(int c)
{
    return c == ' ' || c == '\t' || c == '\r' || c == '\n';
}

char *str_trim(char *s)
{
    char *end;

    while (is_space((unsigned char)*s))
        s++;
    end = s + strlen(s);
    while (end > s && is_space((unsigned char)end[-1]))
        end--;
    *end = '\0';
    return s;
}

/* Copy with truncation; dst is always terminated.  Returns strlen(src). */
size_t str_copy(char *dst, size_t n, const char *src)
{
    size_t len = strlen(src);

    if (n > 0) {
        size_t k = len < n - 1 ? len : n - 1;

        memcpy(dst, src, k);
        dst[k] = '\0';
    }
    return len;
}

/* The whole string must be a finite number. */
int str_parse_double(const char *s, double *out)
{
    char *end;
    double v;

    if (*s == '\0')
        return -1;
    errno = 0;
    v = strtod(s, &end);
    if (errno != 0 || *end != '\0' || !isfinite(v))
        return -1;
    *out = v;
    return 0;
}

int str_parse_int(const char *s, int lo, int hi, int *out)
{
    char *end;
    long v;

    if (*s == '\0')
        return -1;
    errno = 0;
    v = strtol(s, &end, 10);
    if (errno != 0 || *end != '\0' || v < lo || v > hi)
        return -1;
    *out = (int)v;
    return 0;
}

int str_is_upper_alnum(const char *s)
{
    if (*s == '\0')
        return 0;
    for (; *s; s++)
        if (!((*s >= 'A' && *s <= 'Z') || (*s >= '0' && *s <= '9')))
            return 0;
    return 1;
}

int str_has_prefix(const char *s, const char *prefix)
{
    return strncmp(s, prefix, strlen(prefix)) == 0;
}

/* Split s in place at blanks.  Returns the number of words, at most max. */
int str_split_words(char *s, char **words, int max)
{
    int n = 0;

    for (;;) {
        while (*s == ' ' || *s == '\t')
            s++;
        if (*s == '\0' || n == max)
            break;
        words[n++] = s;
        while (*s != '\0' && *s != ' ' && *s != '\t')
            s++;
        if (*s == '\0')
            break;
        *s++ = '\0';
    }
    return n;
}
