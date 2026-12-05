// Minimal CSV reader: comma separated, optional double quotes with "" as an
// escaped quote, first line is the header.
#pragma once

#include <map>
#include <string>
#include <vector>

class CsvFile {
public:
    // Parses |text|; on failure returns false with a message in |*err|.
    bool parse(const std::string &text, std::string *err);

    // Column index by header name, -1 if there is no such column.
    int column(const std::string &name) const;
    bool require(const std::vector<std::string> &names, std::string *err) const;

    size_t rows() const { return rows_.size(); }
    const std::vector<std::string> &row(size_t i) const { return rows_[i]; }
    int line(size_t i) const { return lines_[i]; }

private:
    std::vector<std::string> header_;
    std::map<std::string, int> index_;
    std::vector<std::vector<std::string>> rows_;
    std::vector<int> lines_;
};
