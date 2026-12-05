#pragma once

#include <cstdint>
#include <iomanip>
#include <ostream>
#include <string>

namespace chat {

// Timestamped, line-oriented log of what the simulated server did.  Lines
// are flushed as they are written so a crash or a kill never loses them.
class Transcript {
public:
    explicit Transcript(std::ostream& out) : out_(out) {}

    void line(uint64_t t, const std::string& s) {
        out_ << '[' << std::setw(5) << t << "] " << s << std::endl;
        ++lines_;
    }
    void raw(const std::string& s) { out_ << s << std::endl; }
    std::size_t lines() const { return lines_; }

private:
    std::ostream& out_;
    std::size_t lines_ = 0;
};

}  // namespace chat
