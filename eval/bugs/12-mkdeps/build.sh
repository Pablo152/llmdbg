#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
g++ -std=c++17 -g -O2 -Wall -Wextra -o build/mkdeps \
    src/main.cpp src/parser.cpp src/planner.cpp src/graph.cpp \
    src/vars.cpp src/path.cpp
