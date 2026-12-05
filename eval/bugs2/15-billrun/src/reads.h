#ifndef BILLRUN_READS_H
#define BILLRUN_READS_H

#include "account.h"
#include "meter.h"

enum reg {
    REG_E1,     /* general (anytime) import */
    REG_PK,     /* peak */
    REG_SH,     /* shoulder */
    REG_OP,     /* off-peak */
    REG_CL,     /* controlled load */
    REG_EX,     /* export */
    NREG
};

struct read {
    int day;
    char type;          /* 'A' actual, 'C' customer read, 'E' network estimate */
    double value;       /* cumulative register value, kWh */
};

/* All reads of one register of one meter, in date order. */
struct hist {
    const struct meter *meter;
    int reg;
    double wrap;        /* the register rolls over to 0 at this value */
    const struct read *r;
    int n;
};

struct readbook {
    struct meter *m;    /* sorted by meter number */
    int nmeters;
    struct hist *h;     /* by meter, then register */
    int n;
    struct read *all;
    long nreads;
    long network_est;   /* 'E' reads, kept but never used as a period boundary */
    int created;        /* day the agent wrote the file, 0 if the file does not say */
    unsigned agent;
};

int reads_load(const char *path, struct readbook *rb);
void reads_free(struct readbook *rb);
const struct meter *reads_meter(const struct readbook *rb, const char *id);
const struct hist *reads_hist(const struct readbook *rb, const char *meter, int reg);

const char *reg_name(int reg);
int reg_parse(const char *s);
double reg_advance(double from, double to, double wrap);

int read_is_actual(const struct read *r);
int hist_on(const struct hist *h, int day);
int hist_prev_actual(const struct hist *h, int day);
int hist_next_actual(const struct hist *h, int day);
int hist_nearest_actual(const struct hist *h, int day, int window);
int hist_first_actual(const struct hist *h);

#endif
