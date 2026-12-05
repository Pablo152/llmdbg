#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
clang -std=c11 -D_GNU_SOURCE -g -O0 -Wall -Wextra -pthread -o build/relay \
	src/main.c src/relay.c src/cache.c src/tier2.c src/upstream.c \
	src/metrics.c src/reporter.c src/trace.c src/clock.c
