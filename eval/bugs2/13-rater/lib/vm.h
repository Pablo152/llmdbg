// Interpreter for compiled tariffs.
#pragma once

#include "bytecode.h"
#include "diag.h"

#include <cstdint>
#include <string>
#include <vector>

namespace trl {

// Supplies the values of fields (call.number, ...) and implements builtins.
// Indexes are those of the HostSpec the program was compiled against.
class Host {
public:
    virtual ~Host() = default;
    virtual int64_t field(int id) = 0;
    virtual int64_t builtin(int id, const int64_t *args, int nargs) = 0;
};

class VM {
public:
    explicit VM(const Program &p);

    // Runs function |fn| to completion and returns its value.  Throws
    // RuntimeError on division by zero or runaway recursion.
    int64_t call(int fn, const int64_t *args, int nargs, Host &host);

    uint64_t instructions() const { return executed_; }

private:
    struct Frame {
        int fn;
        int pc;
        int base;   // index of local 0 in stack_
    };

    [[noreturn]] void fail(const Frame &fr, const std::string &msg) const;

    const Program &p_;
    std::vector<int64_t> stack_;
    std::vector<Frame> frames_;
    uint64_t executed_ = 0;
};

} // namespace trl
