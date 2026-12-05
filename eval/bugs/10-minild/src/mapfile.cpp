#include "mapfile.h"

#include "util.h"

#include <algorithm>

namespace {

void memoryTable(std::FILE* out, const Linker& ld)
{
    const LinkScript& sc = ld.script();
    std::fprintf(out, "Memory configuration\n\n");
    std::fprintf(out, "%-8s %-12s %-12s %-12s %-12s %s\n", "Name", "Origin", "Length", "Used",
                 "Free", "Attr");
    for (size_t r = 0; r < sc.regions.size(); ++r) {
        const Region& reg = sc.regions[r];
        uint64_t used = ld.regionEnd(static_cast<int>(r)) - reg.origin;
        std::fprintf(out, "%-8s %-12s %-12s %-12s %-12s %s\n", reg.name.c_str(),
                     hex(reg.origin).c_str(), hex(reg.length).c_str(), hex(used).c_str(),
                     hex(reg.length - used).c_str(), reg.attrs.c_str());
    }
    std::fprintf(out, "\n");
}

void sectionTable(std::FILE* out, const Linker& ld)
{
    const LinkScript& sc = ld.script();
    std::fprintf(out, "Section layout\n");
    for (size_t r = 0; r < sc.regions.size(); ++r) {
        std::fprintf(out, "\n%s\n", sc.regions[r].name.c_str());
        std::fprintf(out, "  %-12s %-12s %5s  %-6s  %-26s %s\n", "Address", "Size", "Align",
                     "Kind", "Section", "Object");
        for (const Section& s : ld.sections()) {
            if (s.region != static_cast<int>(r))
                continue;
            std::fprintf(out, "  %-12s %-12s %5llu  %-6s  %-26s %s\n", hex(s.addr).c_str(),
                         hex(s.size).c_str(), static_cast<unsigned long long>(s.align),
                         kindName(s.kind), s.name.c_str(), s.object.c_str());
        }
    }
    std::fprintf(out, "\n");
}

void symbolTable(std::FILE* out, const Linker& ld)
{
    std::vector<const Symbol*> syms;
    for (const Symbol& s : ld.symbols())
        syms.push_back(&s);
    std::stable_sort(syms.begin(), syms.end(), [](const Symbol* a, const Symbol* b) {
        if (a->value != b->value)
            return a->value < b->value;
        return a->name < b->name;
    });
    std::fprintf(out, "Symbols\n\n");
    std::fprintf(out, "  %-12s %-6s %-6s %-22s %s\n", "Value", "Bind", "Type", "Name", "Object");
    for (const Symbol* s : syms) {
        const char* type = s->absolute ? "abs" : (s->function ? "func" : "object");
        std::fprintf(out, "  %-12s %-6s %-6s %-22s %s\n", hex(s->value).c_str(),
                     s->global ? "global" : "local", type, s->name.c_str(), s->object.c_str());
    }
    std::fprintf(out, "\n");
}

void callTable(std::FILE* out, const Linker& ld)
{
    size_t far = 0;
    for (const CallSite& c : ld.calls())
        far += c.viaVeneer;
    std::fprintf(out, "Calls: %zu direct, %zu through veneers\n\n", ld.calls().size() - far, far);
    if (far == 0)
        return;
    std::fprintf(out, "  %-12s %-28s %-16s %s\n", "Site", "Caller", "Callee", "Veneer");
    for (const CallSite& c : ld.calls()) {
        if (!c.viaVeneer)
            continue;
        std::string caller = c.fromObject + "(" + c.fromSection + ")";
        std::fprintf(out, "  %-12s %-28s %-16s %s\n", hex(c.site).c_str(), caller.c_str(),
                     c.callee.c_str(), hex(c.dest).c_str());
    }
    std::fprintf(out, "\n");
}

} // namespace

void writeMap(std::FILE* out, const Linker& ld, const MapOptions& opts)
{
    memoryTable(out, ld);
    sectionTable(out, ld);
    if (opts.symbols)
        symbolTable(out, ld);
    if (opts.calls)
        callTable(out, ld);
    if (const Symbol* e = ld.entry())
        std::fprintf(out, "Entry point: %s = %s\n", e->name.c_str(), hex(e->value).c_str());
    else
        std::fprintf(out, "Entry point: (none)\n");
}
