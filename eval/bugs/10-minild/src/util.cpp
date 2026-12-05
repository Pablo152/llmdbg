#include "util.h"

#include <cctype>
#include <cerrno>
#include <cstdio>
#include <cstdlib>

bool parseNumber(const std::string& text, uint64_t& out)
{
    if (text.empty())
        return false;
    std::string body = text;
    uint64_t scale = 1;
    char last = body.back();
    if (last == 'K' || last == 'k') {
        scale = 1024;
        body.pop_back();
    } else if (last == 'M' || last == 'm') {
        scale = 1024 * 1024;
        body.pop_back();
    }
    if (body.empty())
        return false;

    int base = 10;
    size_t start = 0;
    if (body.size() > 2 && body[0] == '0' && (body[1] == 'x' || body[1] == 'X')) {
        base = 16;
        start = 2;
    } else if (body.size() > 2 && body[0] == '0' && (body[1] == 'b' || body[1] == 'B')) {
        base = 2;
        start = 2;
    }
    errno = 0;
    char* end = nullptr;
    unsigned long long v = std::strtoull(body.c_str() + start, &end, base);
    if (errno != 0 || end == body.c_str() + start || *end != '\0')
        return false;
    if (scale > 1 && v > UINT64_MAX / scale)
        return false;
    out = static_cast<uint64_t>(v) * scale;
    return true;
}

bool parseSigned(const std::string& text, int64_t& out)
{
    if (text.empty())
        return false;
    bool neg = text[0] == '-';
    uint64_t mag = 0;
    if (!parseNumber(neg || text[0] == '+' ? text.substr(1) : text, mag))
        return false;
    if (mag > static_cast<uint64_t>(INT64_MAX))
        return false;
    out = neg ? -static_cast<int64_t>(mag) : static_cast<int64_t>(mag);
    return true;
}

uint64_t alignUp(uint64_t value, uint64_t align)
{
    if (align <= 1)
        return value;
    return (value + align - 1) & ~(align - 1);
}

bool isPowerOfTwo(uint64_t v)
{
    return v != 0 && (v & (v - 1)) == 0;
}

std::string hex(uint64_t v, int width)
{
    char buf[32];
    std::snprintf(buf, sizeof buf, "0x%0*llx", width, static_cast<unsigned long long>(v));
    return buf;
}

std::string trim(const std::string& s)
{
    size_t b = 0, e = s.size();
    while (b < e && std::isspace(static_cast<unsigned char>(s[b])))
        ++b;
    while (e > b && std::isspace(static_cast<unsigned char>(s[e - 1])))
        --e;
    return s.substr(b, e - b);
}

std::vector<std::string> splitWords(const std::string& line)
{
    std::vector<std::string> words;
    size_t i = 0;
    while (i < line.size()) {
        while (i < line.size() && std::isspace(static_cast<unsigned char>(line[i])))
            ++i;
        if (i >= line.size() || line[i] == '#')
            break;
        size_t j = i;
        while (j < line.size() && !std::isspace(static_cast<unsigned char>(line[j])))
            ++j;
        words.push_back(line.substr(i, j - i));
        i = j;
    }
    return words;
}

bool globMatch(const char* p, const char* t)
{
    const char* star = nullptr;
    const char* resume = nullptr;
    while (*t) {
        if (*p == '?' || *p == *t) {
            ++p;
            ++t;
        } else if (*p == '*') {
            star = p++;
            resume = t;
        } else if (star) {
            p = star + 1;
            t = ++resume;
        } else {
            return false;
        }
    }
    while (*p == '*')
        ++p;
    return *p == '\0';
}
