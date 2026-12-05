#pragma once

#include <cstdint>
#include <string>
#include <vector>

// Parses 123, 0x7b, 0b1111011, and sizes with a K or M suffix (64K, 1M).
bool parseNumber(const std::string& text, uint64_t& out);
bool parseSigned(const std::string& text, int64_t& out);

uint64_t alignUp(uint64_t value, uint64_t align);
bool isPowerOfTwo(uint64_t v);

std::string hex(uint64_t v, int width = 8);
std::string trim(const std::string& s);
std::vector<std::string> splitWords(const std::string& line);

// Shell-style wildcard match supporting '*' and '?'.
bool globMatch(const char* pattern, const char* text);
