#pragma once

#include <cstdint>
#include <string>
#include <vector>

enum class SectionKind { Code, ROData, Data, BSS };
enum class RelocType { Call, Abs32, PcRel32 };

const char* kindName(SectionKind k);
const char* relocName(RelocType t);

struct Reloc {
    uint64_t offset = 0;      // within the section
    RelocType type = RelocType::Abs32;
    std::string symbol;
    int64_t addend = 0;
    int line = 0;
};

struct Section {
    std::string name;
    std::string object;       // object file the section came from
    SectionKind kind = SectionKind::Code;
    uint64_t size = 0;
    uint64_t align = 1;
    int region = -1;          // index into LinkScript::regions once placed
    uint64_t addr = 0;
    bool synthetic = false;   // created by the linker, not read from an object
    bool placed = false;
    std::vector<Reloc> relocs;
    std::string target;       // for veneers: the function they branch to
};

struct Symbol {
    std::string name;
    std::string object;
    std::string sectionName;  // as written in the object
    int section = -1;         // index into Linker::sections() once arranged
    uint64_t offset = 0;
    bool global = false;
    bool function = false;
    bool absolute = false;    // defined by the linker, value is final
    uint64_t value = 0;
};

struct ObjectFile {
    std::string path;
    std::string name;         // from the "object" line
    std::vector<Section> sections;
    std::vector<Symbol> symbols;
};

// Reads the textual object description format. On error returns false and
// sets err to "path:line: message".
bool readObject(const std::string& path, ObjectFile& out, std::string& err);
