#pragma once

#include <cstdint>
#include <string>
#include <vector>

struct Region {
    std::string name;
    uint64_t origin = 0;
    uint64_t length = 0;
    std::string attrs;        // r, w, x
};

// Input sections whose name matches `pattern` go to `region`, in rule order.
struct PlacementRule {
    std::string pattern;
    int region = -1;
    int line = 0;
};

struct LinkScript {
    std::string entry;
    std::vector<Region> regions;
    std::vector<PlacementRule> rules;

    int findRegion(const std::string& name) const;
};

bool readScript(const std::string& path, LinkScript& out, std::string& err);
