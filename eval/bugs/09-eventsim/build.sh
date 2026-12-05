#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
CXX=clang++
CXXFLAGS="-g -O0 -std=c++17 -Wall -Wextra"
$CXX $CXXFLAGS -o build/eventsim \
    src/main.cpp src/scenario.cpp src/manager.cpp src/session.cpp src/bots.cpp \
    src/bus.cpp
