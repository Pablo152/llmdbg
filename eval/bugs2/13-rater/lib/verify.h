// Bytecode verifier: every instruction's operands are in range, every path
// reaches each instruction with the same stack depth, no path underflows
// the stack or runs off the end, and RET always finds exactly one value.
#pragma once

#include "bytecode.h"

#include <string>

namespace trl {

// On success sets f.max_stack and returns true; otherwise describes the
// first problem in |*err|.
bool verify_function(const Program &p, Function &f, std::string *err);

} // namespace trl
