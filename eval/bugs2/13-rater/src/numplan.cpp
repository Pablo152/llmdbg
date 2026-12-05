#include "numplan.h"

#include <algorithm>
#include <cstring>
#include <stdexcept>

namespace {

const char *const zone_names[Z__COUNT] = {
    "unknown", "national", "mobile", "freephone", "shared", "premium", "personal",
    "eu1",     "eu2",      "world1", "world2",    "world3", "world4",  "satellite",
};

constexpr size_t kCacheSlots = 1024;

uint32_t fnv1a(const std::string &s)
{
    uint32_t h = 2166136261u;
    for (unsigned char c : s) {
        h ^= c;
        h *= 16777619u;
    }
    return h;
}

} // namespace

const char *zone_name(int zone)
{
    if (zone < 0 || zone >= Z__COUNT)
        return "unknown";
    return zone_names[zone];
}

NumberPlan::NumberPlan() : cache_(kCacheSlots)
{
    sorted_.reserve(kNumberPlanSize);
    for (size_t i = 0; i < kNumberPlanSize; i++) {
        sorted_.push_back(&kNumberPlan[i]);
        max_len_ = std::max(max_len_, std::strlen(kNumberPlan[i].prefix));
    }
    std::sort(sorted_.begin(), sorted_.end(), [](const PrefixEntry *a, const PrefixEntry *b) {
        return std::strcmp(a->prefix, b->prefix) < 0;
    });
    for (size_t i = 1; i < sorted_.size(); i++)
        if (std::strcmp(sorted_[i - 1]->prefix, sorted_[i]->prefix) == 0)
            throw std::logic_error(std::string("duplicate prefix ") + sorted_[i]->prefix);

    for (size_t i = 0; i < kCountryCount; i++)
        countries_.push_back(&kCountries[i]);
    std::sort(countries_.begin(), countries_.end(),
              [](const CountryEntry *a, const CountryEntry *b) {
                  return std::strcmp(a->iso, b->iso) < 0;
              });
}

const PrefixEntry *NumberPlan::search(const std::string &digits) const
{
    size_t len = std::min(max_len_, digits.size());
    for (; len > 0; len--) {
        std::string key = digits.substr(0, len);
        auto it = std::lower_bound(sorted_.begin(), sorted_.end(), key,
                                   [](const PrefixEntry *e, const std::string &k) {
                                       return std::strcmp(e->prefix, k.c_str()) < 0;
                                   });
        if (it != sorted_.end() && key == (*it)->prefix)
            return *it;
    }
    return nullptr;
}

const PrefixEntry *NumberPlan::lookup(const std::string &e164)
{
    if (e164.size() < 2 || e164[0] != '+')
        return nullptr;
    Slot &slot = cache_[fnv1a(e164) % kCacheSlots];
    if (slot.used && slot.number == e164) {
        hits_++;
        return slot.entry;
    }
    misses_++;
    const PrefixEntry *e = search(e164.substr(1));
    slot.number = e164;
    slot.entry = e;
    slot.used = true;
    return e;
}

const CountryEntry *NumberPlan::country(const std::string &iso) const
{
    auto it = std::lower_bound(countries_.begin(), countries_.end(), iso,
                               [](const CountryEntry *c, const std::string &k) {
                                   return std::strcmp(c->iso, k.c_str()) < 0;
                               });
    if (it != countries_.end() && iso == (*it)->iso)
        return *it;
    return nullptr;
}

std::string NumberPlan::format(const std::string &e164)
{
    const PrefixEntry *e = lookup(e164);
    if (!e)
        return e164;
    std::string digits = e164.substr(1);
    std::string out = "+" + digits.substr(0, e->cc_len);
    size_t pos = e->cc_len;
    if (e->ndc_len > 0 && pos + e->ndc_len < digits.size()) {
        out += " " + digits.substr(pos, e->ndc_len);
        pos += e->ndc_len;
    }
    if (pos < digits.size())
        out += " " + digits.substr(pos);
    return out;
}
