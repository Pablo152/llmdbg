// manifest.h - the parsed form of a .kiln build manifest.
//
// A manifest declares pools, rules, source files and build steps:
//
//   project orchard
//   pool link depth=2
//   rule cc kind=compile cost=6 cmd="cc -O2 -c $in -o $out"
//   source src/core/alloc.c size=5120 seed=0x81f3a2c4
//   build obj/core/alloc.o: cc src/core/alloc.c | gen/core/config.h
//   build all: phony obj/core/alloc.o
//   default all
//
// Inputs after "|" are implicit (they change the result but are not named
// on the command line), inputs after "||" are order-only (they must exist
// first but do not change the result).
#pragma once

#include <cstdint>
#include <string>
#include <utility>
#include <vector>

namespace kiln {

struct PoolDecl {
    std::string name;
    std::uint32_t depth = 1;
    int line = 0;
};

struct RuleDecl {
    std::string name;
    std::string kind;
    std::uint32_t cost = 1;
    std::string command;
    std::string pool;          // default pool for steps using the rule
    std::string description;
    int line = 0;
};

struct SourceDecl {
    std::string path;
    std::uint64_t size = 0;
    std::uint64_t seed = 0;
    int line = 0;
};

struct BuildDecl {
    std::string output;
    std::string rule;
    std::vector<std::string> inputs;
    std::vector<std::string> implicit;
    std::vector<std::string> order_only;
    std::string pool;          // overrides the rule's pool
    std::uint32_t cost = 0;    // 0: use the rule's cost
    std::vector<std::pair<std::string, std::string>> vars;
    int line = 0;
};

struct Manifest {
    std::string path;
    std::string project;
    std::uint32_t version = 0;
    std::vector<PoolDecl> pools;
    std::vector<RuleDecl> rules;
    std::vector<SourceDecl> sources;
    std::vector<BuildDecl> builds;
    std::vector<std::string> defaults;
};

// Reads and parses a manifest file; throws ManifestError on failure.
Manifest load_manifest(const std::string& path);

// Parses manifest text; `path` is used in error messages only.
Manifest parse_manifest(const std::string& text, const std::string& path);

} // namespace kiln
