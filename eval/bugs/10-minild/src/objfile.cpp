#include "objfile.h"

#include "util.h"

#include <fstream>

const char* kindName(SectionKind k)
{
    switch (k) {
    case SectionKind::Code:
        return "code";
    case SectionKind::ROData:
        return "rodata";
    case SectionKind::Data:
        return "data";
    case SectionKind::BSS:
        return "bss";
    }
    return "?";
}

const char* relocName(RelocType t)
{
    switch (t) {
    case RelocType::Call:
        return "call";
    case RelocType::Abs32:
        return "abs32";
    case RelocType::PcRel32:
        return "pcrel32";
    }
    return "?";
}

namespace {

bool parseKind(const std::string& s, SectionKind& k)
{
    if (s == "code")
        k = SectionKind::Code;
    else if (s == "rodata")
        k = SectionKind::ROData;
    else if (s == "data")
        k = SectionKind::Data;
    else if (s == "bss")
        k = SectionKind::BSS;
    else
        return false;
    return true;
}

bool parseReloc(const std::string& s, RelocType& t)
{
    if (s == "call")
        t = RelocType::Call;
    else if (s == "abs32")
        t = RelocType::Abs32;
    else if (s == "pcrel32")
        t = RelocType::PcRel32;
    else
        return false;
    return true;
}

// "name", "name+0x10" or "name-4".
bool parseTarget(const std::string& s, std::string& sym, int64_t& addend)
{
    size_t pos = s.find_first_of("+-", 1);
    if (pos == std::string::npos) {
        sym = s;
        addend = 0;
        return !sym.empty();
    }
    sym = s.substr(0, pos);
    return !sym.empty() && parseSigned(s.substr(pos), addend);
}

Section* findSection(ObjectFile& obj, const std::string& name)
{
    for (Section& s : obj.sections)
        if (s.name == name)
            return &s;
    return nullptr;
}

} // namespace

bool readObject(const std::string& path, ObjectFile& out, std::string& err)
{
    std::ifstream in(path);
    if (!in) {
        err = path + ": cannot open";
        return false;
    }

    ObjectFile obj;
    obj.path = path;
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
        const std::string& kw = w[0];

        if (kw == "object") {
            if (w.size() != 2)
                return fail("usage: object NAME");
            if (!obj.name.empty())
                return fail("duplicate object line");
            obj.name = w[1];
            continue;
        }
        if (obj.name.empty())
            return fail("expected 'object NAME' first");

        if (kw == "section") {
            // section NAME KIND SIZE [align=N]
            if (w.size() < 4 || w.size() > 5)
                return fail("usage: section NAME KIND SIZE [align=N]");
            Section s;
            s.name = w[1];
            s.object = obj.name;
            if (!parseKind(w[2], s.kind))
                return fail("unknown section kind '" + w[2] + "'");
            if (!parseNumber(w[3], s.size))
                return fail("bad size '" + w[3] + "'");
            if (w.size() == 5) {
                if (w[4].compare(0, 6, "align=") != 0 || !parseNumber(w[4].substr(6), s.align))
                    return fail("bad alignment '" + w[4] + "'");
                if (!isPowerOfTwo(s.align))
                    return fail("alignment must be a power of two");
            }
            if (findSection(obj, s.name))
                return fail("duplicate section " + s.name);
            obj.sections.push_back(std::move(s));
        } else if (kw == "symbol") {
            // symbol NAME SECTION OFFSET [global|local] [func|object]
            if (w.size() < 4)
                return fail("usage: symbol NAME SECTION OFFSET [global|local] [func|object]");
            Symbol sym;
            sym.name = w[1];
            sym.object = obj.name;
            sym.sectionName = w[2];
            if (!parseNumber(w[3], sym.offset))
                return fail("bad offset '" + w[3] + "'");
            for (size_t i = 4; i < w.size(); ++i) {
                if (w[i] == "global")
                    sym.global = true;
                else if (w[i] == "local")
                    sym.global = false;
                else if (w[i] == "func")
                    sym.function = true;
                else if (w[i] == "object")
                    sym.function = false;
                else
                    return fail("unknown symbol attribute '" + w[i] + "'");
            }
            const Section* sec = findSection(obj, sym.sectionName);
            if (!sec)
                return fail("symbol " + sym.name + " in unknown section " + sym.sectionName);
            if (sym.offset > sec->size)
                return fail("symbol " + sym.name + " lies outside " + sym.sectionName);
            obj.symbols.push_back(std::move(sym));
        } else if (kw == "reloc") {
            // reloc SECTION OFFSET TYPE TARGET[+ADDEND]
            if (w.size() != 5)
                return fail("usage: reloc SECTION OFFSET TYPE TARGET");
            Section* sec = findSection(obj, w[1]);
            if (!sec)
                return fail("relocation in unknown section " + w[1]);
            Reloc r;
            r.line = line;
            if (!parseNumber(w[2], r.offset))
                return fail("bad offset '" + w[2] + "'");
            if (r.offset + 4 > sec->size)
                return fail("relocation outside " + sec->name);
            if (!parseReloc(w[3], r.type))
                return fail("unknown relocation type '" + w[3] + "'");
            if (!parseTarget(w[4], r.symbol, r.addend))
                return fail("bad relocation target '" + w[4] + "'");
            if (sec->kind == SectionKind::BSS)
                return fail("relocation in bss section " + sec->name);
            sec->relocs.push_back(std::move(r));
        } else {
            return fail("unknown directive '" + kw + "'");
        }
    }

    if (obj.name.empty()) {
        err = path + ": empty object";
        return false;
    }
    out = std::move(obj);
    return true;
}
