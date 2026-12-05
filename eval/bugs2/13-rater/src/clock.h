// Call timestamps: seconds since 2000-01-01 00:00:00 local tariff time.
#pragma once

#include <cstdint>
#include <string>

using Timestamp = int64_t;

// "YYYY-MM-DD HH:MM:SS" (a 'T' instead of the space is accepted).
bool parse_timestamp(const std::string &s, Timestamp *out);
// "YYYY-MM"
bool parse_month(const std::string &s, int *year, int *month);

Timestamp month_start(int year, int month);
Timestamp month_end(int year, int month);   // first second of the next month

std::string format_date(Timestamp t);       // 2024-03-14
std::string format_clock(Timestamp t);      // 16:02:51
std::string format_duration(int64_t secs);  // 7:30, 1:02:03
std::string format_month(int year, int month);

int64_t day_number(Timestamp t);
int64_t second_of_day(Timestamp t);
int iso_weekday(Timestamp t);
