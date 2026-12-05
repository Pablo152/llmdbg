#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p build
clang -std=c11 -O2 -Wall -Wextra -fPIC -shared -o build/libpcat.so \
    lib/store.c lib/pager.c lib/crc32c.c lib/crc32c_tab.c lib/codec.c lib/cache.c \
    lib/btree.c lib/iter.c lib/pin.c lib/schema.c lib/verify.c lib/errors.c
clang -std=c11 -g -O1 -Wall -Wextra -Ilib -o build/bomcost \
    src/main.c src/util.c src/money.c src/uom.c src/uom_table.c src/db.c src/partidx.c \
    src/costtab.c src/fx.c src/workctr.c src/plan.c src/lotpolicy.c src/costing.c \
    src/purchase.c src/material.c src/routing.c src/report.c src/rollup.c src/levels.c src/whereused.c \
    -Lbuild -lpcat -Wl,-rpath,'$ORIGIN'
