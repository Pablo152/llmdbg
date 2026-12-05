// lexer.cpp - manifest tokenizer.
#include "lexer.h"

#include "strutil.h"

namespace kiln {

ManifestError::ManifestError(const std::string& file, int line, const std::string& msg)
    : std::runtime_error(file + ":" + std::to_string(line) + ": " + msg), line_(line)
{
}

Lexer::Lexer(std::string_view text, std::string file) : text_(text), file_(std::move(file))
{
}

bool Lexer::read_physical(std::string& out)
{
    if (pos_ >= text_.size())
        return false;
    std::size_t e = text_.find('\n', pos_);
    if (e == std::string_view::npos)
        e = text_.size();
    out.assign(text_.substr(pos_, e - pos_));
    if (!out.empty() && out.back() == '\r')
        out.pop_back();
    pos_ = e + 1;
    ++line_;
    return true;
}

// Removes a comment unless the '#' is inside a quoted string.
static std::string_view strip_comment(std::string_view s)
{
    bool quoted = false;
    for (std::size_t i = 0; i < s.size(); ++i) {
        char c = s[i];
        if (c == '\\' && quoted && i + 1 < s.size()) {
            ++i;
            continue;
        }
        if (c == '"')
            quoted = !quoted;
        else if (c == '#' && !quoted)
            return s.substr(0, i);
    }
    return s;
}

bool Lexer::next(LogicalLine& out)
{
    std::string phys;
    std::string joined;
    for (;;) {
        if (!read_physical(phys))
            return false;
        int first = line_;
        std::string_view s = trim(strip_comment(phys));
        if (s.empty())
            continue;
        joined.assign(s);
        while (ends_with(joined, " $")) {
            joined.resize(joined.size() - 2);
            if (!read_physical(phys))
                throw ManifestError(file_, line_, "line continuation at end of file");
            joined.push_back(' ');
            joined.append(trim(strip_comment(phys)));
        }
        out.line = first;
        out.tokens.clear();
        tokenize(joined, first, out.tokens);
        if (!out.tokens.empty())
            return true;
    }
}

std::string Lexer::unquote(std::string_view s, int line) const
{
    if (s.size() < 2 || s.front() != '"' || s.back() != '"')
        return std::string(s);
    std::string out;
    out.reserve(s.size());
    for (std::size_t i = 1; i + 1 < s.size(); ++i) {
        char c = s[i];
        if (c == '\\') {
            if (i + 2 >= s.size())
                throw ManifestError(file_, line, "dangling backslash in string");
            char n = s[++i];
            switch (n) {
            case 'n': out.push_back('\n'); break;
            case 't': out.push_back('\t'); break;
            case '"': out.push_back('"'); break;
            case '\\': out.push_back('\\'); break;
            default:
                throw ManifestError(file_, line, std::string("unknown escape \\") + n);
            }
        } else {
            out.push_back(c);
        }
    }
    return out;
}

void Lexer::tokenize(std::string_view s, int line, std::vector<Token>& out) const
{
    std::size_t i = 0;
    while (i < s.size()) {
        while (i < s.size() && (s[i] == ' ' || s[i] == '\t'))
            ++i;
        if (i >= s.size())
            break;
        // A word runs to the next unquoted blank.
        std::size_t b = i;
        bool quoted = false;
        while (i < s.size()) {
            char c = s[i];
            if (c == '\\' && quoted && i + 1 < s.size()) {
                i += 2;
                continue;
            }
            if (c == '"')
                quoted = !quoted;
            else if (!quoted && (c == ' ' || c == '\t'))
                break;
            ++i;
        }
        if (quoted)
            throw ManifestError(file_, line, "unterminated string");
        std::string_view w = s.substr(b, i - b);

        Token t;
        if (w == "|") {
            t.kind = TokenKind::Pipe;
        } else if (w == "||") {
            t.kind = TokenKind::Pipe2;
        } else if (w == ":") {
            t.kind = TokenKind::Colon;
        } else {
            std::size_t eq = w.find('=');
            if (eq != std::string_view::npos && eq > 0 && w[0] != '"') {
                t.kind = TokenKind::Assign;
                t.text.assign(w.substr(0, eq));
                t.value = unquote(w.substr(eq + 1), line);
            } else if (w.size() > 1 && w.back() == ':') {
                t.kind = TokenKind::Word;
                t.text.assign(w.substr(0, w.size() - 1));
                out.push_back(std::move(t));
                Token colon;
                colon.kind = TokenKind::Colon;
                out.push_back(std::move(colon));
                continue;
            } else {
                t.kind = TokenKind::Word;
                t.text = unquote(w, line);
            }
        }
        out.push_back(std::move(t));
    }
}

} // namespace kiln
