#pragma once

#include "linker.h"

#include <cstdio>

struct MapOptions {
    bool symbols = true;
    bool calls = true;
};

void writeMap(std::FILE* out, const Linker& linker, const MapOptions& opts);
