#ifndef CSVFMT_TEXT_H
#define CSVFMT_TEXT_H

#include <stddef.h>

int utf8_len(unsigned char lead);
int utf8_columns(const char *s);
void fit_columns(char *dst, const char *src, int cols);
void copy_upper(char *dst, size_t n, const char *src);
char *trim(char *s);
void center(char *dst, size_t n, const char *src, int cols);

#endif
