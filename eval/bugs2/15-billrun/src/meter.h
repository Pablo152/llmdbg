#ifndef BILLRUN_METER_H
#define BILLRUN_METER_H

#include "account.h"
#include "mdf.h"
#include "profile.h"

/* A meter in the meter data file. */
struct meter {
    char id[METER_ID_LEN];      /* kind letter and serial number, e.g. "M1234567" */
    struct mdf_meter hdr;       /* the header as the agent sent it */
    unsigned hdr_len;           /* ... and its length in the file */
    long offset;                /* file offset of the header */
    int first, nregs;           /* its registers: readbook.h[first], ... */
};

const struct profile *meter_profile(const struct meter *m);
int meter_remote(const struct meter *m);
int meter_digits(const struct meter *m);

#endif
