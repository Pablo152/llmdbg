#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
g++ -std=c++17 -g -O1 -Wall -Wextra -o build/orgchart \
    src/main.cpp src/builder.cpp src/roster.cpp src/record.cpp \
    src/csv.cpp src/date.cpp src/report.cpp
