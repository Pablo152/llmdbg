#ifndef RELAY_CLOCK_H
#define RELAY_CLOCK_H

#include <stdint.h>

/* Monotonic time in microseconds. */
int64_t now_us(void);

/* Sleeps for at least us microseconds, resuming after signals. */
void sleep_us(int64_t us);

#endif
