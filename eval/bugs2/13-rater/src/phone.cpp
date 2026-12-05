#include "phone.h"

namespace {

const char kHomeCountry[] = "49";
constexpr size_t kMinDigits = 6;
constexpr size_t kMaxDigits = 15;

} // namespace

std::string normalize_number(const std::string &raw)
{
    std::string d;
    bool plus = false;
    for (size_t i = 0; i < raw.size(); i++) {
        char c = raw[i];
        if (c >= '0' && c <= '9') {
            d += c;
        } else if (c == '+' && d.empty() && !plus) {
            plus = true;
        } else if (c == ' ' || c == '-' || c == '/' || c == '.' || c == '(' || c == ')') {
            continue;
        } else {
            return "";
        }
    }

    std::string intl;
    if (plus)
        intl = d;
    else if (d.size() > 2 && d[0] == '0' && d[1] == '0')
        intl = d.substr(2);
    else if (d.size() > 1 && d[0] == '0')
        intl = kHomeCountry + d.substr(1);
    else
        return "";

    if (intl.empty() || intl[0] == '0' || intl.size() < kMinDigits || intl.size() > kMaxDigits)
        return "";
    return "+" + intl;
}
