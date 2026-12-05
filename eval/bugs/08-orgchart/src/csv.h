#pragma once

#include <istream>
#include <string>
#include <vector>

// Minimal RFC 4180 reader: quoted fields, doubled quotes inside quotes,
// separators and line breaks inside quotes, CRLF or LF line endings.
class CsvReader {
public:
    explicit CsvReader(std::istream& in, char sep = ',');

    // Reads the next record. Returns false at end of input. Blank lines are
    // skipped. On a malformed record, returns true and sets error().
    bool next(std::vector<std::string>& fields);

    // Line number (1-based) on which the last record started.
    int line() const { return recordLine_; }

    const std::string& error() const { return error_; }

private:
    int get();
    int peek();

    std::istream& in_;
    char sep_;
    int lineNo_ = 1;
    int recordLine_ = 0;
    std::string error_;
};
