#include "csv.h"
#include "util.h"

namespace {

// Splits one record starting at |pos|; advances |pos| past the line end.
bool parse_record(const std::string &text, size_t *pos, int *line, std::vector<std::string> *out,
                  std::string *err)
{
    out->clear();
    std::string field;
    bool quoted = false;
    bool was_quoted = false;
    size_t i = *pos;
    for (; i < text.size(); i++) {
        char c = text[i];
        if (quoted) {
            if (c == '"') {
                if (i + 1 < text.size() && text[i + 1] == '"') {
                    field += '"';
                    i++;
                } else {
                    quoted = false;
                }
            } else {
                if (c == '\n')
                    (*line)++;
                field += c;
            }
            continue;
        }
        if (c == '"' && field.empty() && !was_quoted) {
            quoted = true;
            was_quoted = true;
        } else if (c == ',') {
            out->push_back(was_quoted ? field : trim(field));
            field.clear();
            was_quoted = false;
        } else if (c == '\n') {
            break;
        } else if (c != '\r') {
            field += c;
        }
    }
    if (quoted) {
        *err = "unterminated quoted field";
        return false;
    }
    out->push_back(was_quoted ? field : trim(field));
    *pos = i < text.size() ? i + 1 : i;
    return true;
}

} // namespace

bool CsvFile::parse(const std::string &text, std::string *err)
{
    size_t pos = 0;
    int line = 1;
    std::vector<std::string> rec;
    bool have_header = false;
    while (pos < text.size()) {
        int rec_line = line;
        if (!parse_record(text, &pos, &line, &rec, err)) {
            *err = "line " + std::to_string(rec_line) + ": " + *err;
            return false;
        }
        line++;
        if (rec.size() == 1 && rec[0].empty())
            continue;   // blank line
        if (!have_header) {
            header_ = rec;
            for (size_t i = 0; i < header_.size(); i++)
                index_[header_[i]] = static_cast<int>(i);
            have_header = true;
            continue;
        }
        if (rec.size() != header_.size()) {
            *err = "line " + std::to_string(rec_line) + ": expected " +
                   std::to_string(header_.size()) + " fields, found " + std::to_string(rec.size());
            return false;
        }
        rows_.push_back(rec);
        lines_.push_back(rec_line);
    }
    if (!have_header) {
        *err = "empty file";
        return false;
    }
    return true;
}

int CsvFile::column(const std::string &name) const
{
    auto it = index_.find(name);
    return it == index_.end() ? -1 : it->second;
}

bool CsvFile::require(const std::vector<std::string> &names, std::string *err) const
{
    for (const std::string &n : names) {
        if (column(n) < 0) {
            *err = "missing column '" + n + "'";
            return false;
        }
    }
    return true;
}
