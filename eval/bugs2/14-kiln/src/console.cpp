// console.cpp - serialised line output.
#include "console.h"

namespace kiln {

void Console::put(std::FILE* f, const std::string& s)
{
    std::lock_guard<std::mutex> g(mu_);
    std::fwrite(s.data(), 1, s.size(), f);
    std::fputc('\n', f);
    std::fflush(f);
}

void Console::line(const std::string& s)
{
    put(out_, s);
}

void Console::status(const std::string& s)
{
    if (!quiet_)
        put(out_, s);
}

void Console::error(const std::string& s)
{
    put(err_, s);
}

} // namespace kiln
