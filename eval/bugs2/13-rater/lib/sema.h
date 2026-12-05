// Name resolution and type checking.  Annotates the module in place: every
// expression gets a type, names get their storage, functions get their
// local slot layout.
#pragma once

#include "ast.h"
#include "bytecode.h"

namespace trl {

void check_module(Module &m, const HostSpec &host);

// True when control cannot fall off the end of the block.
bool always_returns(const Block &b);

} // namespace trl
