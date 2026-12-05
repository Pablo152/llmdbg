// Normalisation of dialled and registered numbers to E.164 ("+4930...").
#pragma once

#include <string>

// Accepts "+49 30 1234567", "0049301234567", "030 1234567" (national format,
// country code 49), with spaces, dashes, slashes, dots and parentheses as
// separators.  Returns "" when the text is not a plausible number.
std::string normalize_number(const std::string &raw);
