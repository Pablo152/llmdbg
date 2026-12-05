#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
CC=gcc
CFLAGS="-g -O0 -std=gnu11 -Wall -Wextra"
$CC $CFLAGS -fPIC -shared -o build/libmanifest.so \
    lib/parse.c lib/merge.c lib/package.c lib/index.c
$CC $CFLAGS -Ilib -o build/pkgidx src/main.c src/report.c \
    -Lbuild -lmanifest -Wl,-rpath,'$ORIGIN'
