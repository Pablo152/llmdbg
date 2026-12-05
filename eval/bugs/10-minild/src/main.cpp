#include "linker.h"
#include "mapfile.h"
#include "objfile.h"
#include "script.h"
#include "util.h"

#include <cstdio>
#include <cstring>
#include <fstream>
#include <string>
#include <vector>

namespace {

void usage()
{
    std::fprintf(stderr,
                 "usage: minild -T SCRIPT [-M | -Map FILE] [--no-symbols] [--no-calls]\n"
                 "              [-e ENTRY] OBJECT.od... | @RESPONSEFILE\n");
}

// Expands @file arguments: one argument per line, '#' starts a comment.
// Relative paths inside a response file are taken relative to the file.
bool expandResponse(const std::string& path, std::vector<std::string>& out)
{
    std::ifstream in(path);
    if (!in) {
        std::fprintf(stderr, "minild: cannot open response file %s\n", path.c_str());
        return false;
    }
    std::string dir;
    size_t slash = path.rfind('/');
    if (slash != std::string::npos)
        dir = path.substr(0, slash + 1);
    std::string line;
    while (std::getline(in, line)) {
        for (const std::string& w : splitWords(line)) {
            if (w[0] == '/' || dir.empty())
                out.push_back(w);
            else
                out.push_back(dir + w);
        }
    }
    return true;
}

} // namespace

int main(int argc, char** argv)
{
    std::string scriptPath, mapPath, entry;
    bool mapToStdout = false;
    MapOptions mapOpts;
    std::vector<std::string> inputs;

    for (int i = 1; i < argc; ++i) {
        std::string a = argv[i];
        if (a == "-T" && i + 1 < argc) {
            scriptPath = argv[++i];
        } else if (a == "-M") {
            mapToStdout = true;
        } else if (a == "-Map" && i + 1 < argc) {
            mapPath = argv[++i];
        } else if (a == "-e" && i + 1 < argc) {
            entry = argv[++i];
        } else if (a == "--no-symbols") {
            mapOpts.symbols = false;
        } else if (a == "--no-calls") {
            mapOpts.calls = false;
        } else if (a[0] == '@') {
            if (!expandResponse(a.substr(1), inputs))
                return 1;
        } else if (a[0] == '-') {
            usage();
            return 1;
        } else {
            inputs.push_back(a);
        }
    }
    if (scriptPath.empty() || inputs.empty()) {
        usage();
        return 1;
    }

    LinkScript script;
    std::string err;
    if (!readScript(scriptPath, script, err)) {
        std::fprintf(stderr, "minild: %s\n", err.c_str());
        return 1;
    }
    if (!entry.empty())
        script.entry = entry;

    Linker linker(std::move(script));
    for (const std::string& path : inputs) {
        ObjectFile obj;
        if (!readObject(path, obj, err)) {
            std::fprintf(stderr, "minild: %s\n", err.c_str());
            return 1;
        }
        linker.addObject(std::move(obj));
    }

    std::vector<std::string> errors;
    bool ok = linker.link(errors);
    for (const std::string& e : errors)
        std::fprintf(stderr, "minild: error: %s\n", e.c_str());
    if (!ok)
        return 1;

    if (!linker.entry() && !linker.script().entry.empty())
        std::fprintf(stderr, "minild: warning: entry symbol %s not found\n",
                     linker.script().entry.c_str());

    if (mapToStdout)
        writeMap(stdout, linker, mapOpts);
    if (!mapPath.empty()) {
        std::FILE* f = std::fopen(mapPath.c_str(), "w");
        if (!f) {
            std::fprintf(stderr, "minild: cannot write %s\n", mapPath.c_str());
            return 1;
        }
        writeMap(f, linker, mapOpts);
        std::fclose(f);
    }
    return 0;
}
