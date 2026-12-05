#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
CC=gcc
CFLAGS="-g -O1 -std=gnu11 -Wall -Wextra"
$CC $CFLAGS -o build/kvsim \
    src/main.c src/cmd.c src/cache.c src/entry.c src/table.c src/expiry.c \
    src/lru.c src/util.c
