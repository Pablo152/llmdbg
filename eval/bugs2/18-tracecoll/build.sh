#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
gcc -std=c11 -D_GNU_SOURCE -g -O2 -Wall -Wextra -pthread -o build/tracecoll \
	src/main.c src/conf.c src/catalog.c src/catalog_tab.c src/msgfmt.c \
	src/templates_tab.c src/rng.c src/alias.c src/gen.c src/slots.c \
	src/producer.c src/frame.c src/ring.c src/bell.c src/consumer.c \
	src/decode.c src/dict.c src/varint.c src/arena.c src/plan.c src/agg.c src/hist.c \
	src/recent.c src/window.c src/crc32c.c src/crc32c_tab.c src/report.c \
	src/check.c src/fmt.c src/util.c
