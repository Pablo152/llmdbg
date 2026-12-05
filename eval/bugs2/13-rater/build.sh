#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
g++ -std=c++17 -g -O1 -Wall -Wextra -o build/rater \
    lib/strpool.cpp lib/caltime.cpp lib/diag.cpp lib/types.cpp lib/lexer.cpp \
    lib/parser.cpp lib/sema.cpp lib/opcodes.cpp lib/codegen.cpp lib/opt.cpp \
    lib/flow.cpp lib/verify.cpp lib/disasm.cpp lib/vm.cpp lib/compiler.cpp \
    src/main.cpp src/util.cpp src/csv.cpp src/clock.cpp src/money.cpp src/phone.cpp \
    src/numplan.cpp src/numplan_table.cpp src/customers.cpp src/calls.cpp src/lz.cpp src/crc32.cpp src/crc32_table.cpp src/host.cpp \
    src/rating.cpp src/invoice.cpp
