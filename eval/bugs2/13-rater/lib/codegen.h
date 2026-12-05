// Translation of a checked module into stack bytecode.
#pragma once

#include "ast.h"
#include "bytecode.h"

namespace trl {

// Fills |prog| from |m|, which must have passed check_module().  String
// constants are interned in |pool|.
void generate(const Module &m, const HostSpec &host, StrPool &pool, Program &prog);

} // namespace trl
