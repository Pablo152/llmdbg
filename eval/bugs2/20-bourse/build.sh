#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
g++ -std=c++17 -g -O2 -Wall -Wextra -o build/bourse \
    src/main.cpp src/engine.cpp src/book.cpp src/auction.cpp src/phases.cpp \
    src/stops.cpp src/risk.cpp src/clearing.cpp src/depth_feed.cpp src/gateway.cpp src/session.cpp \
    src/stats.cpp src/surveillance.cpp src/report.cpp src/events.cpp src/msg.cpp src/refdata.cpp \
    src/types.cpp src/fixed.cpp src/ticks.cpp src/tick_table.cpp src/crc32_table.cpp \
    src/clock.cpp src/timer_queue.cpp
