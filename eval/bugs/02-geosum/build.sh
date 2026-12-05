#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
clang -g -O2 -Wall -fPIC -shared -o build/libgeom.so \
    lib/arena.c lib/polygon.c lib/layer.c lib/version.c -lm
clang -g -O2 -Wall -Ilib -o build/geosum \
    src/main.c src/loader.c src/report.c src/units.c \
    -Lbuild -lgeom -Wl,-rpath,'$ORIGIN'
