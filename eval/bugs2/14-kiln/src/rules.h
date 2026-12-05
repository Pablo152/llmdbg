// rules.h - rule kinds and resolved rules.
//
// Every rule in a manifest has a kind, which decides what the simulated
// tool does with the inputs: how much output it produces, how much work it
// takes per cost unit and whether its output appears in the final report.
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>

namespace kiln {

enum class RuleKind : std::uint8_t {
    Compile,
    Archive,
    Link,
    Codegen,
    Config,
    Test,
    Copy,
    Stamp,
    Phony,
};

constexpr std::size_t kKindCount = 9;

struct KindInfo {
    const char* name;
    RuleKind kind;
    std::uint32_t rounds_per_cost;  // mixing rounds per unit of rule cost
    std::uint32_t size_num;
    std::uint32_t size_den;
    std::uint32_t size_add;
    std::uint32_t size_min;
    std::uint32_t size_max;
    std::uint64_t salt;
    bool product;   // the output is listed in the build report
    bool worker;    // runs on a worker thread; otherwise the scheduler completes it
    bool buffer;    // renders its output into a pool buffer
};

extern const KindInfo kind_table[kKindCount];
extern const std::uint64_t kind_round_keys[kKindCount][16];

// nullptr if the name is not a known kind.
const KindInfo* find_kind(std::string_view name);

inline std::size_t kind_index(RuleKind k) { return static_cast<std::size_t>(k); }

// Output size of a step of kind k whose inputs total in_bytes.
std::uint64_t kind_output_size(const KindInfo& k, std::uint64_t in_bytes);

struct Rule {
    std::string name;
    const KindInfo* kind = nullptr;
    std::uint32_t cost = 1;
    std::string command;
    std::uint32_t pool = 0;      // index into Graph::pools; 0 is the unlimited default pool
    std::string description;
};

} // namespace kiln
