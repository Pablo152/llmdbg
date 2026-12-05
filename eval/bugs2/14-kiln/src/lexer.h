// lexer.h - splits manifest text into logical lines and tokens.
#pragma once

#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>

namespace kiln {

class ManifestError : public std::runtime_error {
public:
    ManifestError(const std::string& file, int line, const std::string& msg);
    int line() const { return line_; }

private:
    int line_;
};

enum class TokenKind {
    Word,     // a path, name or keyword
    Colon,    // ':' ending the output list of a build statement
    Pipe,     // '|'  implicit inputs follow
    Pipe2,    // '||' order-only inputs follow
    Assign,   // key=value
};

struct Token {
    TokenKind kind = TokenKind::Word;
    std::string text;    // the word, or the key of an assignment
    std::string value;   // the value of an assignment, unquoted
};

struct LogicalLine {
    int line = 0;                // first physical line
    std::vector<Token> tokens;
};

// Splits text into logical lines.  "#" starts a comment, a line ending in
// " $" continues on the next one, blank lines are dropped.
class Lexer {
public:
    Lexer(std::string_view text, std::string file);

    // False at end of input.
    bool next(LogicalLine& out);

private:
    bool read_physical(std::string& out);
    void tokenize(std::string_view s, int line, std::vector<Token>& out) const;
    std::string unquote(std::string_view s, int line) const;

    std::string_view text_;
    std::string file_;
    std::size_t pos_ = 0;
    int line_ = 0;
};

} // namespace kiln
