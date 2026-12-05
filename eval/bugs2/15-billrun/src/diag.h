#ifndef BILLRUN_DIAG_H
#define BILLRUN_DIAG_H

/* Messages about input files go to stderr as "billrun: FILE:LINE: ...". */

void diag_error(const char *path, long line, const char *fmt, ...)
    __attribute__((format(printf, 3, 4)));
void diag_warn(const char *path, long line, const char *fmt, ...)
    __attribute__((format(printf, 3, 4)));
void diag_fatal(const char *fmt, ...) __attribute__((format(printf, 1, 2), noreturn));
int diag_errors(void);
int diag_warnings(void);
void diag_set_limit(int max_messages);

#endif
