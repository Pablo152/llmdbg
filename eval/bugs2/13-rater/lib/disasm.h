// Listing of compiled functions, used in verifier diagnostics.
#pragma once

#include "bytecode.h"

#include <string>

namespace trl {

std::string disassemble(const Program &p, int fn);
// Writes the listing of function |fn| (all functions when fn < 0) to stderr.
void dump_function(const Program &p, int fn);

} // namespace trl
