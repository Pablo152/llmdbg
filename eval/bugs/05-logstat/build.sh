#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
clang -std=c11 -D_GNU_SOURCE -g -O1 -Wall -Wextra -o build/logstat \
	src/main.c src/reqlog.c src/logline.c src/normalize.c src/strtab.c \
	src/report.c src/timeutil.c src/util.c
