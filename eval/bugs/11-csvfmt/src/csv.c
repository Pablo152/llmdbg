#include "csv.h"

#include <string.h>

void csv_open(struct csv_reader *r, FILE *fp, char sep)
{
    memset(r, 0, sizeof *r);
    r->fp = fp;
    r->sep = sep;
}

/*
 * Reads one physical line and splits it.  Returns the number of fields,
 * 0 for a blank line and -1 at end of input.  Quoted fields may contain the
 * separator; a doubled quote stands for one quote character.
 */
int csv_read(struct csv_reader *r)
{
    char *in, *out;
    size_t len;

    if (!fgets(r->buf, sizeof r->buf, r->fp))
        return -1;
    r->line++;
    len = strlen(r->buf);
    while (len > 0 && (r->buf[len - 1] == '\n' || r->buf[len - 1] == '\r'))
        r->buf[--len] = '\0';
    r->nfields = 0;
    if (len == 0)
        return 0;

    in = out = r->buf;
    while (r->nfields < CSV_MAX_FIELDS) {
        r->field[r->nfields++] = out;
        if (*in == '"') {
            in++;
            while (*in) {
                if (*in == '"' && in[1] == '"') {
                    *out++ = '"';
                    in += 2;
                } else if (*in == '"') {
                    in++;
                    break;
                } else {
                    *out++ = *in++;
                }
            }
            while (*in && *in != r->sep)
                in++;
        } else {
            while (*in && *in != r->sep)
                *out++ = *in++;
        }
        if (*in != r->sep) {
            *out = '\0';
            break;
        }
        in++;
        *out++ = '\0';
    }
    return r->nfields;
}

const char *csv_get(const struct csv_reader *r, int i)
{
    if (i < 0 || i >= r->nfields)
        return "";
    return r->field[i];
}
