#include "script.h"

#include "util.h"

#include <fstream>

int LinkScript::findRegion(const std::string& name) const
{
    for (size_t i = 0; i < regions.size(); ++i)
        if (regions[i].name == name)
            return static_cast<int>(i);
    return -1;
}

bool readScript(const std::string& path, LinkScript& out, std::string& err)
{
    std::ifstream in(path);
    if (!in) {
        err = path + ": cannot open";
        return false;
    }

    LinkScript script;
    std::string raw;
    int line = 0;
    auto fail = [&](const std::string& msg) {
        err = path + ":" + std::to_string(line) + ": " + msg;
        return false;
    };

    while (std::getline(in, raw)) {
        ++line;
        std::vector<std::string> w = splitWords(raw);
        if (w.empty())
            continue;
        if (w[0] == "ENTRY") {
            if (w.size() != 2)
                return fail("usage: ENTRY SYMBOL");
            script.entry = w[1];
        } else if (w[0] == "MEMORY") {
            if (w.size() != 5)
                return fail("usage: MEMORY NAME ORIGIN LENGTH ATTRS");
            Region r;
            r.name = w[1];
            if (!parseNumber(w[2], r.origin) || !parseNumber(w[3], r.length) || r.length == 0)
                return fail("bad origin or length");
            r.attrs = w[4];
            if (script.findRegion(r.name) >= 0)
                return fail("duplicate region " + r.name);
            for (const Region& o : script.regions) {
                if (r.origin < o.origin + o.length && o.origin < r.origin + r.length)
                    return fail("region " + r.name + " overlaps " + o.name);
            }
            script.regions.push_back(r);
        } else if (w[0] == "PLACE") {
            if (w.size() != 3)
                return fail("usage: PLACE PATTERN REGION");
            PlacementRule rule;
            rule.pattern = w[1];
            rule.region = script.findRegion(w[2]);
            rule.line = line;
            if (rule.region < 0)
                return fail("unknown region " + w[2]);
            script.rules.push_back(rule);
        } else {
            return fail("unknown directive '" + w[0] + "'");
        }
    }
    if (script.regions.empty()) {
        err = path + ": no MEMORY regions";
        return false;
    }
    out = std::move(script);
    return true;
}
