#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
clang -g -O2 -Wall -o build/ledger \
    src/main.c src/import.c src/csv.c src/date.c src/money.c src/rules.c src/book.c src/report.c
