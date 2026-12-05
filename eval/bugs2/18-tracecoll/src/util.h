/* util.h - error handling and allocation helpers */
#ifndef UTIL_H
#define UTIL_H

#include <stddef.h>
#include <stdint.h>
#include <stdnoreturn.h>

#define ARRAY_LEN(a) (sizeof(a) / sizeof((a)[0]))

extern const char *progname;

noreturn void die(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
void warn(const char *fmt, ...) __attribute__((format(printf, 1, 2)));

void *xmalloc(size_t n);
void *xcalloc(size_t n, size_t size);
void *xrealloc(void *p, size_t n);
void *xaligned(size_t align, size_t n);
char *xstrdup(const char *s);

/* Copy at most cap - 1 bytes of src into dst and terminate it. */
size_t strlcpy_(char *dst, const char *src, size_t cap);

static inline uint64_t min_u64(uint64_t a, uint64_t b)
{
	return a < b ? a : b;
}

static inline uint64_t max_u64(uint64_t a, uint64_t b)
{
	return a > b ? a : b;
}

static inline int is_pow2(uint64_t v)
{
	return v != 0 && (v & (v - 1)) == 0;
}

/* Index of the most significant set bit; v must not be 0. */
static inline unsigned msb32(uint32_t v)
{
	return 31u - (unsigned)__builtin_clz(v);
}

static inline void cpu_relax(void)
{
#if defined(__x86_64__) || defined(__i386__)
	__builtin_ia32_pause();
#endif
}

#endif
