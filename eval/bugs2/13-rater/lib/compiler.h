// Front door of the rules library: source text in, verified program out.
#pragma once

#include "bytecode.h"
#include "diag.h"

#include <memory>
#include <string>

namespace trl {

struct CompileOptions {
    bool optimize = true;
};

// Throws CompileError (with a source location) for errors in the rules, and
// for internal errors found by the bytecode verifier (without one).
std::unique_ptr<Program> compile_rules(const std::string &source, const HostSpec &host,
                                       StrPool &pool,
                                       const CompileOptions &opts = CompileOptions());

} // namespace trl
