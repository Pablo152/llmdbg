#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
gcc -g -O2 -Wall -fstack-protector-strong -o build/csvfmt \
    src/main.c src/invoice.c src/csv.c src/text.c src/money.c src/vat.c
