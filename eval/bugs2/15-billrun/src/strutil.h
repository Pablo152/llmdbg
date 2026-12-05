#ifndef BILLRUN_STRUTIL_H
#define BILLRUN_STRUTIL_H

#include <stddef.h>

char *str_trim(char *s);
size_t str_copy(char *dst, size_t n, const char *src);
int str_parse_double(const char *s, double *out);
int str_parse_int(const char *s, int lo, int hi, int *out);
int str_is_upper_alnum(const char *s);
int str_has_prefix(const char *s, const char *prefix);
int str_split_words(char *s, char **words, int max);

#endif
