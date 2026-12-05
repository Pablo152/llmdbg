#include "diag.h"

namespace trl {

std::string format_diag(const std::string &file, SrcLoc loc, const std::string &msg)
{
    std::string s = file;
    if (loc.line > 0) {
        s += ":" + std::to_string(loc.line);
        if (loc.col > 0)
            s += ":" + std::to_string(loc.col);
    }
    s += ": " + msg;
    return s;
}

} // namespace trl
