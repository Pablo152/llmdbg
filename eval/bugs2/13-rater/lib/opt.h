// Peephole optimisation of compiled functions.
#pragma once

#include "bytecode.h"

namespace trl {

// Rewrites |f| in place.  May add constants to |p|.
void optimize(Program &p, Function &f);

} // namespace trl
