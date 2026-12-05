#ifndef BILLRUN_CLAIMS_H
#define BILLRUN_CLAIMS_H

#include "run.h"

/*
 * The concession claim file sent to the concession authority each cycle:
 * one line per bill with a concession, the card in register form.
 */
int claims_write(const char *path, const struct run *r);

#endif
