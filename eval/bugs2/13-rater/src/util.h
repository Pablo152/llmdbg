// Small string and file helpers.
#pragma once

#include <string>
#include <vector>

bool read_file(const std::string &path, std::string *out);
std::string trim(const std::string &s);
std::vector<std::string> split(const std::string &s, char sep);
bool starts_with(const std::string &s, const std::string &prefix);
bool parse_int(const std::string &s, long long *out);
std::string pad_right(const std::string &s, size_t width);
std::string pad_left(const std::string &s, size_t width);
