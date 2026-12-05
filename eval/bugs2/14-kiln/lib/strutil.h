// strutil.h - small string helpers.
#pragma once

#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace kiln {

std::string_view trim(std::string_view s);
bool starts_with(std::string_view s, std::string_view prefix);
bool ends_with(std::string_view s, std::string_view suffix);

// Splits on runs of spaces and tabs.
std::vector<std::string_view> split_ws(std::string_view s);
std::vector<std::string_view> split(std::string_view s, char sep);

bool parse_u64(std::string_view s, std::uint64_t& out);       // decimal
bool parse_hex64(std::string_view s, std::uint64_t& out);     // optional 0x prefix
bool parse_u32(std::string_view s, std::uint32_t& out);

// Path pieces: dirname("a/b/c.o") == "a/b", basename == "c.o",
// stem == "c", extension == ".o".  dirname of a plain name is ".".
std::string_view path_dirname(std::string_view p);
std::string_view path_basename(std::string_view p);
std::string_view path_stem(std::string_view p);
std::string_view path_extension(std::string_view p);

// First path component ("lib/core/libcore.a" -> "lib").
std::string_view path_top(std::string_view p);

std::string strprintf(const char* fmt, ...) __attribute__((format(printf, 1, 2)));

// "1.5 KiB", "18.4 MiB"; plain bytes below 1 KiB.
std::string human_bytes(std::uint64_t n);

std::string join(const std::vector<std::string>& parts, std::string_view sep);

// Thousands separators: 1234567 -> "1,234,567".
std::string group_digits(std::uint64_t n);

} // namespace kiln
