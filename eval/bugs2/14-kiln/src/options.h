// options.h - command-line options.
#pragma once

#include <string>
#include <vector>

namespace kiln {

struct Options {
    std::string manifest;
    std::vector<std::string> targets;
    unsigned jobs = 4;
    unsigned buffers = 0;             // 0: derived from jobs
    bool quiet = false;
    bool verbose = false;
    bool dry_run = false;
    std::string tool;                 // -t NAME
    std::vector<std::string> tool_args;
    bool help = false;
};

// Parses argv.  On error returns false and sets err.
bool parse_options(int argc, char** argv, Options& opt, std::string& err);

const char* usage_text();

} // namespace kiln
