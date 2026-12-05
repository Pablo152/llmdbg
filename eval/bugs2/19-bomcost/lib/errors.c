/*
 * Error strings, statistics and version.
 */
#include "pcat_int.h"

const char *pcat_strerror(int err)
{
	switch (err) {
	case PCAT_OK:
		return "success";
	case PCAT_ENOTFOUND:
		return "no such record";
	case PCAT_EIO:
		return "read error";
	case PCAT_EFORMAT:
		return "not a catalogue file or unsupported format";
	case PCAT_ECORRUPT:
		return "damaged page (checksum or structure)";
	case PCAT_ENOMEM:
		return "out of memory";
	case PCAT_EINVAL:
		return "invalid argument";
	case PCAT_ENOTABLE:
		return "no such table";
	case PCAT_ENOFIELD:
		return "no such field";
	case PCAT_ESHORT:
		return "file is truncated";
	case PCAT_EBUSY:
		return "all page buffers are pinned";
	}
	return "unknown error";
}

void pcat_get_stats(const pcat *st, struct pcat_stats *out)
{
	*out = st->stats;
}

const char *pcat_version(void)
{
	return PCAT_VERSION;
}
