// console.h - line-oriented output shared by several threads.
#pragma once

#include <cstdio>
#include <mutex>
#include <string>

namespace kiln {

class Console {
public:
    Console(std::FILE* out, std::FILE* err, bool quiet) : out_(out), err_(err), quiet_(quiet) {}

    // A line of normal output; each line is flushed so that a reader of a
    // pipe sees it at once.
    void line(const std::string& s);
    // Progress-style output, suppressed with -q.
    void status(const std::string& s);
    void error(const std::string& s);

    bool quiet() const { return quiet_; }

private:
    void put(std::FILE* f, const std::string& s);

    std::mutex mu_;
    std::FILE* out_;
    std::FILE* err_;
    bool quiet_;
};

} // namespace kiln
