#include "csv.h"

CsvReader::CsvReader(std::istream& in, char sep) : in_(in), sep_(sep) {}

int CsvReader::get()
{
    int c = in_.get();
    if (c == '\n')
        ++lineNo_;
    return c;
}

int CsvReader::peek()
{
    return in_.peek();
}

bool CsvReader::next(std::vector<std::string>& fields)
{
    fields.clear();
    error_.clear();

    // Skip blank lines.
    for (;;) {
        int c = peek();
        if (c == EOF)
            return false;
        if (c == '\r' || c == '\n') {
            get();
            continue;
        }
        break;
    }

    recordLine_ = lineNo_;
    std::string field;
    bool quoted = false;
    bool afterQuote = false;

    for (;;) {
        int c = get();
        if (c == EOF) {
            if (quoted)
                error_ = "unterminated quoted field";
            fields.push_back(field);
            return true;
        }
        if (quoted) {
            if (c == '"') {
                if (peek() == '"') {
                    get();
                    field.push_back('"');
                } else {
                    quoted = false;
                    afterQuote = true;
                }
            } else {
                field.push_back(static_cast<char>(c));
            }
            continue;
        }
        if (c == sep_) {
            fields.push_back(field);
            field.clear();
            afterQuote = false;
            continue;
        }
        if (c == '\r') {
            if (peek() == '\n')
                continue;
            c = '\n';
        }
        if (c == '\n') {
            fields.push_back(field);
            return true;
        }
        if (c == '"' && field.empty() && !afterQuote) {
            quoted = true;
            continue;
        }
        if (afterQuote) {
            if (error_.empty())
                error_ = "text after closing quote";
            continue;
        }
        field.push_back(static_cast<char>(c));
    }
}
