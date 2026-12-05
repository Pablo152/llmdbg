// Value types of the rules language.  All values are carried as int64_t in
// the VM; the type only matters to the compiler and to formatting:
//   bool      0 or 1
//   int       plain integer
//   money     ten-thousandths of the currency unit (0.0490 EUR == 490)
//   duration  seconds
//   time      seconds since 2000-01-01 00:00:00 (see caltime.h)
//   string    StrPool id
#pragma once

#include <cstdint>
#include <string>

namespace trl {

enum class Type : uint8_t { Void, Bool, Int, Money, Duration, Time, String, Error };

constexpr int64_t kMoneyScale = 10000;

const char *type_name(Type t);
bool type_from_name(const std::string &name, Type *out);
// Text for a constant of the given type, as the disassembler shows it.
std::string format_value(Type t, int64_t v, const class StrPool *pool);

} // namespace trl
