#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
clang -std=c11 -g -O2 -Wall -Wextra -o build/rrcache \
    src/main.c src/capture.c src/ingest.c src/wire.c src/cache.c src/lookup.c \
    src/rrset.c src/records.c src/rdtypes.c src/negcache.c src/tree.c src/wheel.c \
    src/pool.c src/dname.c src/rdata.c src/rrtype.c src/rrtype_tab.c src/sites.c \
    src/suffix_tab.c src/stats.c src/report.c src/audit.c src/util.c src/crc32c_tab.c
