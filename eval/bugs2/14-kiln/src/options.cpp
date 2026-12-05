// options.cpp - command-line parsing.
#include "options.h"

#include "strutil.h"

#include <cstdint>

namespace kiln {

const char* usage_text()
{
    return "usage: kiln [options] MANIFEST [TARGET...]\n"
           "\n"
           "Builds TARGETs (default: the manifest's default targets) of MANIFEST.\n"
           "\n"
           "options:\n"
           "  -j N      run N steps in parallel (default 4)\n"
           "  -B N      output buffers shared by the workers (default depends on -j)\n"
           "  -q        do not print progress lines\n"
           "  -v        print scheduling statistics after the build\n"
           "  -n        dry run: load and check the manifest, print the plan\n"
           "  -t TOOL   run a tool instead of building (-t list for a list)\n"
           "  -h        show this help\n";
}

namespace {

bool number_arg(const char* flag, const char* text, unsigned lo, unsigned hi, unsigned& out,
                std::string& err)
{
    std::uint32_t v;
    if (!text || !parse_u32(text, v) || v < lo || v > hi) {
        err = strprintf("%s needs a number from %u to %u", flag, lo, hi);
        return false;
    }
    out = v;
    return true;
}

} // namespace

bool parse_options(int argc, char** argv, Options& opt, std::string& err)
{
    std::vector<std::string> positional;
    bool only_positional = false;
    for (int i = 1; i < argc; ++i) {
        std::string a = argv[i];
        const char* next = i + 1 < argc ? argv[i + 1] : nullptr;
        if (only_positional || a.size() < 2 || a[0] != '-') {
            positional.push_back(a);
            continue;
        }
        if (a == "--") {
            only_positional = true;
        } else if (a == "-h" || a == "--help") {
            opt.help = true;
        } else if (a == "-q") {
            opt.quiet = true;
        } else if (a == "-v") {
            opt.verbose = true;
        } else if (a == "-n") {
            opt.dry_run = true;
        } else if (a == "-j") {
            if (!number_arg("-j", next, 1, 64, opt.jobs, err))
                return false;
            ++i;
        } else if (starts_with(a, "-j")) {
            if (!number_arg("-j", a.c_str() + 2, 1, 64, opt.jobs, err))
                return false;
        } else if (a == "-B") {
            if (!number_arg("-B", next, 1, 256, opt.buffers, err))
                return false;
            ++i;
        } else if (a == "-t") {
            if (!next) {
                err = "-t needs a tool name";
                return false;
            }
            opt.tool = next;
            ++i;
        } else {
            err = "unknown option " + a;
            return false;
        }
    }
    if (opt.help)
        return true;
    if (positional.empty()) {
        err = "no manifest given";
        return false;
    }
    opt.manifest = positional[0];
    for (std::size_t i = 1; i < positional.size(); ++i) {
        if (opt.tool.empty())
            opt.targets.push_back(positional[i]);
        else
            opt.tool_args.push_back(positional[i]);
    }
    return true;
}

} // namespace kiln
