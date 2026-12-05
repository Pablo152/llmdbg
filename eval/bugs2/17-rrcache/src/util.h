/* Small helpers shared by all modules: fatal errors, checked allocation,
 * number formatting and the CRC-32C used for hashing names. */
#ifndef RRC_UTIL_H
#define RRC_UTIL_H

#include <stddef.h>
#include <stdint.h>

#define ARRAY_LEN(a) (sizeof(a) / sizeof((a)[0]))

#define container_of(ptr, type, member) \
	((type *)(void *)((char *)(ptr) - offsetof(type, member)))

_Noreturn void die(const char *fmt, ...);
void warnx(const char *fmt, ...);

void *xmalloc(size_t n);
void *xcalloc(size_t n, size_t size);
void *xrealloc(void *p, size_t n);

/* Formatting into caller-supplied buffers; each returns buf. */
char *fmt_count(char *buf, size_t n, unsigned long v);       /* 1,234,567 */
char *fmt_bytes(char *buf, size_t n, unsigned long v);       /* 12.3 KiB */
char *fmt_pct(char *buf, size_t n, unsigned long part, unsigned long whole);
char *fmt_clock(char *buf, size_t n, uint64_t ms);           /* 08:15:02.250 */

/* CRC-32C (Castagnoli), table in crc32c_tab.c. */
extern const uint32_t crc32c_table[256];
uint32_t crc32c(uint32_t crc, const void *data, size_t len);

/* Parse helpers: return 0 on success, -1 on error. */
int parse_u32(const char *s, uint32_t *out);
int parse_size(const char *s, size_t *out);                  /* 256K, 2M, 1048576 */

/* ASCII-only case folding; the program must not depend on the locale. */
static inline int ascii_lower(int c)
{
	return (c >= 'A' && c <= 'Z') ? c + ('a' - 'A') : c;
}

static inline int ascii_isdigit(int c)
{
	return c >= '0' && c <= '9';
}

static inline int ascii_isspace(int c)
{
	return c == ' ' || c == '\t' || c == '\r' || c == '\n' || c == '\f' || c == '\v';
}

#endif
