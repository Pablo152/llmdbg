#include "linker.h"

#include "util.h"

#include <algorithm>

bool Linker::link(std::vector<std::string>& errors)
{
    if (!arrange(errors))
        return false;
    if (!collectSymbols(errors))
        return false;
    layout();
    if (!checkRegions(errors))
        return false;
    defineLinkerSymbols();
    assignSymbolValues();
    return relocate(errors);
}

// Moves every input section into output order: placement rules in script
// order, and within a rule, objects in command-line order.
bool Linker::arrange(std::vector<std::string>& errors)
{
    size_t total = 0;
    for (const ObjectFile& o : objects_)
        total += o.sections.size();

    std::vector<Section> ordered;
    ordered.reserve(total);
    for (const PlacementRule& rule : script_.rules) {
        for (ObjectFile& o : objects_) {
            for (Section& s : o.sections) {
                if (s.placed || !globMatch(rule.pattern.c_str(), s.name.c_str()))
                    continue;
                s.placed = true;
                s.region = rule.region;
                ordered.push_back(std::move(s));
            }
        }
    }

    bool ok = true;
    for (const ObjectFile& o : objects_) {
        for (const Section& s : o.sections) {
            if (!s.placed) {
                errors.push_back(o.name + ": section " + s.name + " matches no PLACE rule");
                ok = false;
            }
        }
    }

    // From here on sections live in sections_ only. Symbols still name
    // their section; collectSymbols() maps the names to indices.
    for (ObjectFile& o : objects_)
        o.sections.clear();

    sections_ = std::move(ordered);
    return ok;
}

bool Linker::collectSymbols(std::vector<std::string>& errors)
{
    std::map<std::pair<std::string, std::string>, int> index;
    for (size_t i = 0; i < sections_.size(); ++i)
        index[{sections_[i].object, sections_[i].name}] = static_cast<int>(i);

    bool ok = true;
    for (ObjectFile& o : objects_) {
        for (Symbol& sym : o.symbols) {
            auto it = index.find({o.name, sym.sectionName});
            sym.section = it == index.end() ? -1 : it->second;
            size_t at = symbols_.size();
            if (sym.global) {
                auto [g, inserted] = globals_.emplace(sym.name, at);
                if (!inserted) {
                    errors.push_back("multiple definition of '" + sym.name + "' in " + o.name +
                                     " (first defined in " + symbols_[g->second].object + ")");
                    ok = false;
                    continue;
                }
            } else {
                if (!locals_.emplace(std::make_pair(o.name, sym.name), at).second) {
                    errors.push_back(o.name + ": duplicate local symbol '" + sym.name + "'");
                    ok = false;
                    continue;
                }
            }
            symbols_.push_back(sym);
        }
    }
    return ok;
}

const Symbol* Linker::lookup(const std::string& name, const std::string& object) const
{
    auto l = locals_.find({object, name});
    if (l != locals_.end())
        return &symbols_[l->second];
    auto g = globals_.find(name);
    if (g != globals_.end())
        return &symbols_[g->second];
    return nullptr;
}

// A call whose target lives in another memory region cannot be reached with
// a direct branch. It goes through an 8-byte veneer placed in the caller's
// region; all callers in a region share one veneer per target.
void Linker::addVeneers(const Section& s)
{
    for (const Reloc& r : s.relocs) {
        if (r.type != RelocType::Call)
            continue;
        const Symbol* target = lookup(r.symbol, s.object);
        if (!target || target->absolute || target->section < 0)
            continue;
        if (sections_[static_cast<size_t>(target->section)].region == s.region)
            continue;
        auto key = std::make_pair(r.symbol, s.region);
        if (veneers_.count(key))
            continue;

        Section v;
        v.name = ".veneer." + r.symbol;
        v.object = "(linker)";
        v.kind = SectionKind::Code;
        v.size = kVeneerSize;
        v.align = 4;
        v.region = s.region;
        v.synthetic = true;
        v.placed = true;
        v.target = r.symbol;
        veneers_.emplace(key, sections_.size());
        sections_.push_back(std::move(v));
    }
}

void Linker::layout()
{
    cursor_.assign(script_.regions.size(), 0);
    for (size_t r = 0; r < script_.regions.size(); ++r) {
        const int region = static_cast<int>(r);
        cursor_[r] = script_.regions[r].origin;
        const size_t firstNew = sections_.size();

        for (Section& s : sections_) {
            if (s.region != region || s.synthetic)
                continue;
            cursor_[r] = alignUp(cursor_[r], s.align);
            s.addr = cursor_[r];
            cursor_[r] += s.size;
            if (s.kind == SectionKind::Code)
                addVeneers(s);
        }

        // Veneers created for this region go after its last input section.
        for (size_t i = firstNew; i < sections_.size(); ++i) {
            Section& v = sections_[i];
            if (v.region != region)
                continue;
            cursor_[r] = alignUp(cursor_[r], v.align);
            v.addr = cursor_[r];
            cursor_[r] += v.size;
        }
    }
}

bool Linker::checkRegions(std::vector<std::string>& errors)
{
    bool ok = true;
    for (size_t r = 0; r < script_.regions.size(); ++r) {
        const Region& reg = script_.regions[r];
        uint64_t used = cursor_[r] - reg.origin;
        if (used > reg.length) {
            errors.push_back("region " + reg.name + " overflowed by " +
                             std::to_string(used - reg.length) + " bytes");
            ok = false;
        }
    }
    return ok;
}

void Linker::define(const std::string& name, uint64_t value)
{
    if (globals_.count(name))
        return; // an object's own definition wins
    Symbol sym;
    sym.name = name;
    sym.object = "(linker)";
    sym.global = true;
    sym.absolute = true;
    sym.value = value;
    globals_.emplace(name, symbols_.size());
    symbols_.push_back(sym);
}

void Linker::defineLinkerSymbols()
{
    auto bounds = [this](SectionKind kind, uint64_t& lo, uint64_t& hi) {
        lo = UINT64_MAX;
        hi = 0;
        for (const Section& s : sections_) {
            if (s.kind != kind || s.synthetic)
                continue;
            lo = std::min(lo, s.addr);
            hi = std::max(hi, s.addr + s.size);
        }
        if (lo == UINT64_MAX)
            lo = hi = 0;
    };

    uint64_t lo, hi;
    bounds(SectionKind::Data, lo, hi);
    define("__data_start", lo);
    define("__data_end", hi);
    bounds(SectionKind::BSS, lo, hi);
    define("__bss_start", lo);
    define("__bss_end", hi);
    bounds(SectionKind::ROData, lo, hi);
    define("__rodata_start", lo);
    define("__rodata_end", hi);

    int ram = script_.findRegion("RAM");
    if (ram >= 0) {
        const Region& r = script_.regions[static_cast<size_t>(ram)];
        define("__stack_top", r.origin + r.length);
    }
}

void Linker::assignSymbolValues()
{
    for (Symbol& sym : symbols_) {
        if (sym.absolute)
            continue;
        if (sym.section < 0)
            continue;
        sym.value = sections_[static_cast<size_t>(sym.section)].addr + sym.offset;
    }
}

bool Linker::relocate(std::vector<std::string>& errors)
{
    bool ok = true;
    for (const Section& s : sections_) {
        for (const Reloc& r : s.relocs) {
            const Symbol* target = lookup(r.symbol, s.object);
            if (!target) {
                errors.push_back(s.object + "(" + s.name + "+" + hex(r.offset, 0) +
                                 "): undefined reference to '" + r.symbol + "'");
                ok = false;
                continue;
            }
            uint64_t site = s.addr + r.offset;
            uint64_t value = target->value + static_cast<uint64_t>(r.addend);

            switch (r.type) {
            case RelocType::Call: {
                CallSite c;
                c.fromObject = s.object;
                c.fromSection = s.name;
                c.site = site;
                c.callee = r.symbol;
                c.dest = value;
                if (!target->absolute && target->section >= 0 &&
                    sections_[static_cast<size_t>(target->section)].region != s.region) {
                    auto v = veneers_.find({r.symbol, s.region});
                    if (v == veneers_.end()) {
                        errors.push_back(s.object + "(" + s.name + "+" + hex(r.offset, 0) +
                                         "): no veneer for call to '" + r.symbol + "'");
                        ok = false;
                        continue;
                    }
                    c.dest = sections_[v->second].addr;
                    c.viaVeneer = true;
                }
                calls_.push_back(c);
                break;
            }
            case RelocType::Abs32:
                if (value > 0xffffffffu) {
                    errors.push_back(s.object + "(" + s.name + "+" + hex(r.offset, 0) +
                                     "): abs32 value " + hex(value) + " does not fit");
                    ok = false;
                }
                break;
            case RelocType::PcRel32: {
                int64_t disp = static_cast<int64_t>(value - site);
                if (disp < INT32_MIN || disp > INT32_MAX) {
                    errors.push_back(s.object + "(" + s.name + "+" + hex(r.offset, 0) +
                                     "): pcrel32 displacement out of range");
                    ok = false;
                }
                break;
            }
            }
        }
    }
    return ok;
}

const Symbol* Linker::entry() const
{
    if (script_.entry.empty())
        return nullptr;
    auto g = globals_.find(script_.entry);
    return g == globals_.end() ? nullptr : &symbols_[g->second];
}
