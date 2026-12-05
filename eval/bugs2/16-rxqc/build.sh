#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
gcc -std=c11 -g -O2 -Wall -Wextra -o build/rxqc \
    src/main.c src/station.c src/reader.c src/xrbio.c src/inflate.c src/xrbnames.c \
    src/decode.c src/qc.c src/mp.c src/satstat.c src/pvt.c src/rxstat.c \
    src/check.c src/conf.c src/limits.c src/report.c src/gnss.c src/sigtab.c src/gtime.c \
    src/crc32.c src/util.c -lm
