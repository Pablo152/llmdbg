#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
clang++ -std=c++17 -g -O1 -Wall -Wextra -pthread -Ilib -o build/kiln \
    lib/bufpool.cpp lib/latch.cpp lib/hash.cpp lib/crc32c.cpp \
    lib/crc32c_table.cpp lib/strutil.cpp lib/intern.cpp \
    src/main.cpp src/options.cpp src/lexer.cpp src/parser.cpp src/graph.cpp \
    src/validate.cpp src/priority.cpp src/rules.cpp src/kind_table.cpp \
    src/store.cpp src/memo.cpp src/pools.cpp src/actions.cpp src/scheduler.cpp \
    src/worker.cpp src/writer.cpp src/progress.cpp src/console.cpp src/executor.cpp \
    src/report.cpp src/tools.cpp
