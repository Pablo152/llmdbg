#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
gcc -std=c11 -g -O0 -Wall -Wextra -o build/billrun \
    src/main.c src/run.c src/bill.c src/period.c src/terms.c src/usage.c \
    src/estimate.c src/profile.c src/price.c src/concession.c src/cardreg.c src/feedin.c \
    src/season.c src/tariff.c src/region.c src/account.c src/reads.c src/meter.c src/mdf.c \
    src/report.c src/stats.c src/audit.c src/claims.c src/money.c src/date.c src/csv.c \
    src/strutil.c src/diag.c src/crc32.c \
    src/tariff_tab.c src/region_tab.c src/cardreg_tab.c src/crc32_tab.c src/zone_tab.c \
    src/profile_tab.c -lm
