#include "text.h"

#include <ctype.h>
#include <string.h>

/* Number of bytes in the UTF-8 sequence starting with this byte. */
int utf8_len(unsigned char lead)
{
    if (lead < 0x80)
        return 1;
    if ((lead & 0xe0) == 0xc0)
        return 2;
    if ((lead & 0xf0) == 0xe0)
        return 3;
    if ((lead & 0xf8) == 0xf0)
        return 4;
    return 1;
}

static int seq_ok(const char *s, int n)
{
    int i;
    for (i = 1; i < n; i++)
        if (((unsigned char)s[i] & 0xc0) != 0x80)
            return 0;
    return 1;
}

int utf8_columns(const char *s)
{
    int cols = 0;
    while (*s) {
        int n = utf8_len((unsigned char)*s);
        if (!seq_ok(s, n))
            n = 1;
        s += n;
        cols++;
    }
    return cols;
}

/*
 * Copies src into dst so that it occupies exactly `cols` columns on a
 * terminal: longer text is cut at a character boundary, shorter text is
 * padded with spaces.  dst is always NUL-terminated.
 */
void fit_columns(char *dst, const char *src, int cols)
{
    int used = 0;
    size_t o = 0;

    while (*src && used < cols) {
        int n = utf8_len((unsigned char)*src);
        if (!seq_ok(src, n))
            n = 1;
        memcpy(dst + o, src, (size_t)n);
        o += (size_t)n;
        src += n;
        used++;
    }
    while (used < cols) {
        dst[o++] = ' ';
        used++;
    }
    dst[o] = '\0';
}

void copy_upper(char *dst, size_t n, const char *src)
{
    size_t i = 0;
    if (n == 0)
        return;
    while (*src == ' ')
        src++;
    for (; src[i] && src[i] != ' ' && i + 1 < n; i++)
        dst[i] = (char)toupper((unsigned char)src[i]);
    dst[i] = '\0';
}

char *trim(char *s)
{
    char *e;
    while (isspace((unsigned char)*s))
        s++;
    e = s + strlen(s);
    while (e > s && isspace((unsigned char)e[-1]))
        *--e = '\0';
    return s;
}

void center(char *dst, size_t n, const char *src, int cols)
{
    int w = utf8_columns(src), left, i;
    size_t o = 0, len = strlen(src);

    left = w < cols ? (cols - w) / 2 : 0;
    for (i = 0; i < left && o + 1 < n; i++)
        dst[o++] = ' ';
    if (o + len >= n)
        len = n - o - 1;
    memcpy(dst + o, src, len);
    dst[o + len] = '\0';
}
