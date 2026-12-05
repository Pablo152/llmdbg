// Errors raised by the rules compiler and by the VM.
#pragma once

#include <stdexcept>
#include <string>

namespace trl {

struct SrcLoc {
    int line = 0;
    int col = 0;
};

class CompileError : public std::runtime_error {
public:
    CompileError(SrcLoc where, const std::string &msg)
        : std::runtime_error(msg), loc(where) {}
    SrcLoc loc;
};

class RuntimeError : public std::runtime_error {
public:
    RuntimeError(const std::string &fn, int line, const std::string &msg)
        : std::runtime_error(msg), function(fn), line(line) {}
    std::string function;
    int line;
};

// "file:line:col: message", the format used for every diagnostic.
std::string format_diag(const std::string &file, SrcLoc loc, const std::string &msg);

} // namespace trl
