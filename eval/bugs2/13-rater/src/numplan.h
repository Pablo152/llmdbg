// Numbering plan: which tariff zone an E.164 number belongs to.
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

enum Zone : uint8_t {
    Z_UNKNOWN,
    Z_NATIONAL,
    Z_MOBILE,
    Z_FREEPHONE,
    Z_SHARED,
    Z_PREMIUM,
    Z_PERSONAL,
    Z_EU1,
    Z_EU2,
    Z_WORLD1,
    Z_WORLD2,
    Z_WORLD3,
    Z_WORLD4,
    Z_SATELLITE,
    Z__COUNT
};

struct PrefixEntry {
    const char *prefix;   // digits following the '+'
    uint8_t zone;
    uint8_t cc_len;       // digits of the country code
    uint8_t ndc_len;      // digits of the area or network code after it (0: none)
    const char *label;
};

struct CountryEntry {
    const char *iso;      // ISO 3166 alpha-2
    const char *name;
    bool eea;             // roaming charged like at home
};

extern const PrefixEntry kNumberPlan[];
extern const size_t kNumberPlanSize;
extern const CountryEntry kCountries[];
extern const size_t kCountryCount;

const char *zone_name(int zone);

class NumberPlan {
public:
    NumberPlan();

    // Longest prefix of |e164| ("+4930...") in the plan, or nullptr.
    const PrefixEntry *lookup(const std::string &e164);
    const CountryEntry *country(const std::string &iso) const;
    // "+49 30 4471092": country code and area code set apart.
    std::string format(const std::string &e164);

    size_t cache_hits() const { return hits_; }
    size_t cache_misses() const { return misses_; }

private:
    const PrefixEntry *search(const std::string &digits) const;

    struct Slot {
        std::string number;
        const PrefixEntry *entry = nullptr;
        bool used = false;
    };

    std::vector<const PrefixEntry *> sorted_;
    std::vector<const CountryEntry *> countries_;
    size_t max_len_ = 0;
    std::vector<Slot> cache_;
    size_t hits_ = 0;
    size_t misses_ = 0;
};
