#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
gcc -std=c11 -D_GNU_SOURCE -g -O2 -Wall -Wextra -pthread -o build/tally \
	src/main.c src/source.c src/queue.c src/worker.c src/txn.c src/fx.c \
	src/stores.c src/returns.c src/report.c
