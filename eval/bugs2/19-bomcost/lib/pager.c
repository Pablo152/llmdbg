/*
 * Reading raw pages from the file.
 */
#define _POSIX_C_SOURCE 200809L
#include <errno.h>
#include <unistd.h>

#include "pcat_int.h"

int pcat__read_page(struct pcat *st, uint32_t pno, uint8_t *buf)
{
	off_t off = (off_t)pno * st->page_size;
	size_t done = 0;

	if (pno >= st->page_count)
		return PCAT_ECORRUPT;
	while (done < st->page_size) {
		ssize_t n = pread(st->fd, buf + done, st->page_size - done, off + (off_t)done);

		if (n < 0) {
			if (errno == EINTR)
				continue;
			return PCAT_EIO;
		}
		if (n == 0)
			return PCAT_ESHORT;
		done += (size_t)n;
	}
	st->stats.reads++;
	return 0;
}

/*
 * Checks the header and checksum of a raw page that is not page 0.
 */
int pcat__check_page(const struct pcat *st, const uint8_t *raw, uint32_t pno)
{
	uint32_t stored = get_be32(raw);
	uint8_t type = raw[4];

	if (get_be32(raw + 8) != pno)
		return PCAT_ECORRUPT;
	if (type != PT_SCHEMA && type != PT_INDEX && type != PT_DATA)
		return PCAT_ECORRUPT;
	if (!(st->opt_flags & PCAT_NOCRC) && pcat__crc32c(0, raw + 4, st->page_size - 4) != stored)
		return PCAT_ECORRUPT;
	return 0;
}
