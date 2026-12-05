#pragma once

#include <string>

// Calendar date in the proleptic Gregorian calendar.
struct Date {
    int year = 0;
    int month = 0;
    int day = 0;

    // Accepts YYYY-MM-DD. Returns false and leaves `out` untouched on error.
    static bool parse(const std::string& text, Date& out);

    bool valid() const;
    std::string str() const;

    // Days since 1970-01-01 (negative before).
    long ordinal() const;

    bool operator<(const Date& o) const { return ordinal() < o.ordinal(); }
};

// Whole years between two dates, rounded down.
int yearsBetween(const Date& from, const Date& to);
