// Control flow of bool tests whose operand is known at compile time.  Used
// by jump threading (opt.cpp): a JFK/JTK that is taken knows the value it
// leaves on the stack, so the tests at its target that look at that value
// are already decided.
#pragma once

#include "bytecode.h"

#include <vector>

namespace trl {

struct KnownFlow {
    int dest;     // first address where something other than a decided test happens
    bool keep;    // the value is still on the stack at dest
};

// Control arrives at |t| with a bool on top of the stack whose value is |v|.
KnownFlow follow_known(const std::vector<Insn> &code, int t, bool v);

// Follows unconditional jumps from |t|.
int skip_jmps(const std::vector<Insn> &code, int t);

} // namespace trl
