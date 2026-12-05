#include "types.h"
#include "caltime.h"
#include "strpool.h"

#include <cstdio>

namespace trl {

namespace {
const char *const names[] = {"void", "bool", "int", "money", "duration", "time", "string", "<error>"};
}

const char *type_name(Type t)
{
    return names[static_cast<int>(t)];
}

bool type_from_name(const std::string &name, Type *out)
{
    for (int i = 0; i <= static_cast<int>(Type::String); i++) {
        if (name == names[i]) {
            *out = static_cast<Type>(i);
            return true;
        }
    }
    return false;
}

std::string format_value(Type t, int64_t v, const StrPool *pool)
{
    char buf[64];
    switch (t) {
    case Type::Bool:
        return v ? "true" : "false";
    case Type::Money: {
        int64_t a = v < 0 ? -v : v;
        std::snprintf(buf, sizeof buf, "%s%lld.%04lld EUR", v < 0 ? "-" : "",
                      static_cast<long long>(a / kMoneyScale),
                      static_cast<long long>(a % kMoneyScale));
        return buf;
    }
    case Type::Duration:
        std::snprintf(buf, sizeof buf, "%llds", static_cast<long long>(v));
        return buf;
    case Type::Time: {
        int y, m, d;
        int64_t day = v / kSecondsPerDay, sec = v % kSecondsPerDay;
        if (sec < 0) {
            sec += kSecondsPerDay;
            day--;
        }
        civil_from_days(day, &y, &m, &d);
        std::snprintf(buf, sizeof buf, "%04d-%02d-%02d %02lld:%02lld:%02lld", y, m, d,
                      static_cast<long long>(sec / 3600), static_cast<long long>(sec / 60 % 60),
                      static_cast<long long>(sec % 60));
        return buf;
    }
    case Type::String:
        if (pool && v >= 0 && v < pool->size())
            return "\"" + pool->str(static_cast<int>(v)) + "\"";
        break;
    default:
        break;
    }
    std::snprintf(buf, sizeof buf, "%lld", static_cast<long long>(v));
    return buf;
}

} // namespace trl
