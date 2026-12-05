#include "path.h"

#include <sys/stat.h>

#include <vector>

std::string joinPath(const std::string& dir, const std::string& rel)
{
    if (dir.empty() || dir == "." || (!rel.empty() && rel[0] == '/'))
        return rel;
    if (dir.back() == '/')
        return dir + rel;
    return dir + "/" + rel;
}

std::string canonicalPath(const std::string& path)
{
    const bool absolute = !path.empty() && path[0] == '/';
    std::vector<std::string> parts;
    size_t i = 0;
    while (i <= path.size()) {
        size_t j = path.find('/', i);
        if (j == std::string::npos)
            j = path.size();
        std::string part = path.substr(i, j - i);
        i = j + 1;
        if (part.empty() || part == ".")
            continue;
        if (part == "..") {
            if (!parts.empty() && parts.back() != "..") {
                parts.pop_back();
                continue;
            }
            if (absolute)
                continue;
        }
        parts.push_back(part);
    }

    std::string out = absolute ? "/" : "";
    for (size_t k = 0; k < parts.size(); ++k) {
        if (k)
            out += '/';
        out += parts[k];
    }
    if (out.empty())
        out = ".";
    return out;
}

std::string dirName(const std::string& path)
{
    size_t slash = path.rfind('/');
    if (slash == std::string::npos)
        return "";
    if (slash == 0)
        return "/";
    return path.substr(0, slash);
}

std::string baseName(const std::string& path)
{
    size_t slash = path.rfind('/');
    return slash == std::string::npos ? path : path.substr(slash + 1);
}

bool fileExists(const std::string& root, const std::string& rel)
{
    struct stat st;
    std::string full = joinPath(root, rel);
    return ::stat(full.c_str(), &st) == 0 && S_ISREG(st.st_mode);
}
