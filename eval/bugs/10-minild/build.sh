#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
clang++ -std=c++17 -g -O2 -Wall -Wextra -o build/minild \
    src/main.cpp src/linker.cpp src/objfile.cpp src/script.cpp \
    src/mapfile.cpp src/util.cpp
