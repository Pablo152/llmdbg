/*
 * Opening and closing catalogue files.
 */
#define _POSIX_C_SOURCE 200809L
#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>

#include "pcat_int.h"

static int read_exact(int fd, void *buf, size_t len, off_t off)
{
	size_t done = 0;

	while (done < len) {
		ssize_t n = pread(fd, (uint8_t *)buf + done, len - done, off + (off_t)done);

		if (n < 0) {
			if (errno == EINTR)
				continue;
			return PCAT_EIO;
		}
		if (n == 0)
			return PCAT_ESHORT;
		done += (size_t)n;
	}
	return 0;
}

static int is_power_of_two(uint32_t v)
{
	return v != 0 && (v & (v - 1)) == 0;
}

static void copy_label(char *dst, const uint8_t *src, size_t n)
{
	size_t len = n;

	while (len > 0 && (src[len - 1] == ' ' || src[len - 1] == 0))
		len--;
	for (size_t i = 0; i < len; i++)
		dst[i] = (src[i] >= 0x20 && src[i] < 0x7f) ? (char)src[i] : '?';
	dst[len] = 0;
}

static int parse_table(struct pcat *st, struct pcat_table *t, const uint8_t *d, uint8_t *schema_buf)
{
	uint32_t schema_page;
	unsigned schema_off;
	size_t avail = st->page_size - PAGE_HDR;
	int rc;

	copy_label(t->name, d, PCAT_NAME_LEN);
	t->id = d[16];
	t->nfields = d[17];
	t->key_fields = d[18];
	t->rec_size = get_be16(d + 20);
	t->nrecs = get_be32(d + 24);
	t->first_data = get_be32(d + 28);
	t->data_pages = get_be32(d + 32);
	t->index_root = get_be32(d + 36);
	t->index_depth = d[40];
	schema_page = get_be32(d + 44);
	schema_off = get_be16(d + 48);
	t->owner = st;

	if (t->name[0] == 0 || t->rec_size == 0 || t->rec_size > avail)
		return PCAT_EFORMAT;
	if (t->index_depth > PCAT_MAX_DEPTH)
		return PCAT_EFORMAT;
	if (t->first_data > st->page_count || t->data_pages > st->page_count - t->first_data)
		return PCAT_EFORMAT;
	if (t->index_depth > 0 && (t->index_root == 0 || t->index_root >= st->page_count))
		return PCAT_EFORMAT;
	if (schema_page == 0 || schema_page >= st->page_count)
		return PCAT_EFORMAT;

	rc = pcat__read_page(st, schema_page, schema_buf);
	if (rc == 0)
		rc = pcat__check_page(st, schema_buf, schema_page);
	if (rc != 0)
		return rc;
	if (schema_buf[4] != PT_SCHEMA)
		return PCAT_EFORMAT;
	rc = pcat__parse_schema(st, t, schema_buf, schema_off);
	if (rc != 0)
		return rc;

	t->per_page = (unsigned)(avail / t->rec_size);
	if ((uint64_t)t->per_page * t->data_pages < t->nrecs)
		return PCAT_EFORMAT;
	t->ent_disk = (unsigned)(4 + t->key_size);
	t->ent_mem = (t->ent_disk + 3) & ~3u;
	t->ents_per_page = (unsigned)(avail / t->ent_mem);
	return 0;
}

static int parse_header(struct pcat *st, const uint8_t *p, off_t file_size)
{
	uint32_t stored;
	uint8_t *schema_buf;
	int rc = 0;

	st->format = get_be16(p + 4);
	st->flags = get_be16(p + 6);
	st->page_count = get_be32(p + 12);
	st->ntables = get_be16(p + 16);
	st->serial = get_be32(p + 20);
	copy_label(st->label, p + 24, 40);

	stored = get_be32(p + st->page_size - 4);
	if (!(st->opt_flags & PCAT_NOCRC) && pcat__crc32c(0, p, st->page_size - 4) != stored)
		return PCAT_ECORRUPT;
	if (st->page_count == 0)
		return PCAT_EFORMAT;
	if ((off_t)st->page_count * st->page_size > file_size)
		return PCAT_ESHORT;
	if (st->ntables > PCAT_MAX_TABLES ||
	    FILE_HDR_SIZE + (size_t)st->ntables * TABLE_DESC_SIZE > st->page_size - 4)
		return PCAT_EFORMAT;

	schema_buf = malloc(st->page_size);
	if (schema_buf == NULL)
		return PCAT_ENOMEM;
	for (unsigned i = 0; i < st->ntables && rc == 0; i++) {
		rc = parse_table(st, &st->tables[i], p + FILE_HDR_SIZE + (size_t)i * TABLE_DESC_SIZE,
		                 schema_buf);
		for (unsigned j = 0; j < i && rc == 0; j++)
			if (st->tables[j].id == st->tables[i].id ||
			    strcmp(st->tables[j].name, st->tables[i].name) == 0)
				rc = PCAT_EFORMAT;
	}
	free(schema_buf);
	return rc;
}

static void release(struct pcat *st)
{
	if (st->fd >= 0)
		close(st->fd);
	for (unsigned i = 0; i < PCAT_MAX_TABLES; i++) {
		free(st->tables[i].fields);
		free(st->tables[i].plan);
	}
	pcat__cache_free(st);
	free(st->pin_stack);
	free(st->iobuf);
	free(st->path);
	free(st);
}

int pcat_open(const char *path, const struct pcat_options *opt, pcat **out)
{
	uint8_t head[FILE_HDR_SIZE];
	struct pcat *st;
	struct stat sb;
	size_t plen;
	int rc;

	if (path == NULL || out == NULL)
		return PCAT_EINVAL;
	*out = NULL;
	st = calloc(1, sizeof *st);
	if (st == NULL)
		return PCAT_ENOMEM;
	st->fd = -1;
	plen = strlen(path);
	st->path = malloc(plen + 1);
	if (st->path == NULL) {
		release(st);
		return PCAT_ENOMEM;
	}
	memcpy(st->path, path, plen + 1);
	st->opt_flags = opt ? opt->flags : 0;

	st->fd = open(path, O_RDONLY | O_CLOEXEC);
	if (st->fd < 0 || fstat(st->fd, &sb) != 0) {
		release(st);
		return PCAT_EIO;
	}
	rc = read_exact(st->fd, head, sizeof head, 0);
	if (rc != 0) {
		release(st);
		return rc == PCAT_ESHORT ? PCAT_EFORMAT : rc;
	}
	if (memcmp(head, PCAT_MAGIC, 4) != 0 || get_be16(head + 4) != PCAT_FORMAT) {
		release(st);
		return PCAT_EFORMAT;
	}
	st->page_size = get_be32(head + 8);
	if (!is_power_of_two(st->page_size) || st->page_size < PCAT_MIN_PAGE ||
	    st->page_size > PCAT_MAX_PAGE) {
		release(st);
		return PCAT_EFORMAT;
	}
	st->stats.page_size = st->page_size;
	st->iobuf = malloc(st->page_size);
	if (st->iobuf == NULL) {
		release(st);
		return PCAT_ENOMEM;
	}
	rc = read_exact(st->fd, st->iobuf, st->page_size, 0);
	if (rc == 0)
		rc = parse_header(st, st->iobuf, sb.st_size);
	if (rc == 0)
		rc = pcat__cache_init(st, opt && opt->cache_pages ? opt->cache_pages : PCAT_DEFAULT_PAGES);
	if (rc != 0) {
		release(st);
		return rc;
	}
	*out = st;
	return 0;
}

void pcat_close(pcat *st)
{
	if (st != NULL)
		release(st);
}

const char *pcat_label(const pcat *st)
{
	return st->label;
}

uint32_t pcat_serial(const pcat *st)
{
	return st->serial;
}
