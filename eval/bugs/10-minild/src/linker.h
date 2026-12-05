#pragma once

#include "objfile.h"
#include "script.h"

#include <cstdint>
#include <map>
#include <string>
#include <utility>
#include <vector>

// A resolved call, kept for the cross-reference part of the map.
struct CallSite {
    std::string fromObject;
    std::string fromSection;
    uint64_t site = 0;
    std::string callee;
    uint64_t dest = 0;
    bool viaVeneer = false;
};

class Linker {
public:
    explicit Linker(LinkScript script) : script_(std::move(script)) {}

    void addObject(ObjectFile obj) { objects_.push_back(std::move(obj)); }

    // Runs every phase. Returns false if any error was reported.
    bool link(std::vector<std::string>& errors);

    const LinkScript& script() const { return script_; }
    const std::vector<Section>& sections() const { return sections_; }
    const std::vector<Symbol>& symbols() const { return symbols_; }
    const std::vector<CallSite>& calls() const { return calls_; }
    uint64_t regionEnd(int region) const { return cursor_[static_cast<size_t>(region)]; }
    const Symbol* entry() const;

    static constexpr uint64_t kVeneerSize = 8;

private:
    bool arrange(std::vector<std::string>& errors);
    bool collectSymbols(std::vector<std::string>& errors);
    void layout();
    void addVeneers(const Section& s);
    void defineLinkerSymbols();
    void assignSymbolValues();
    bool relocate(std::vector<std::string>& errors);
    bool checkRegions(std::vector<std::string>& errors);

    const Symbol* lookup(const std::string& name, const std::string& object) const;
    void define(const std::string& name, uint64_t value);

    LinkScript script_;
    std::vector<ObjectFile> objects_;
    std::vector<Section> sections_;
    std::vector<Symbol> symbols_;
    std::map<std::string, size_t> globals_;
    std::map<std::pair<std::string, std::string>, size_t> locals_;
    std::map<std::pair<std::string, int>, size_t> veneers_;
    std::vector<uint64_t> cursor_;
    std::vector<CallSite> calls_;
};
