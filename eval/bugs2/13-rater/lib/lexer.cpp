#include "lexer.h"
#include "caltime.h"

#include <cctype>

namespace trl {

namespace {

struct Keyword {
    const char *text;
    Tok kind;
};

const Keyword keywords[] = {
    {"tariff", Tok::KwTariff}, {"const", Tok::KwConst},   {"holiday", Tok::KwHoliday},
    {"cap", Tok::KwCap},       {"fn", Tok::KwFn},         {"let", Tok::KwLet},
    {"var", Tok::KwVar},       {"if", Tok::KwIf},         {"else", Tok::KwElse},
    {"return", Tok::KwReturn}, {"and", Tok::KwAnd},       {"or", Tok::KwOr},
    {"not", Tok::KwNot},       {"true", Tok::KwTrue},     {"false", Tok::KwFalse},
};

bool is_digit(char c) { return c >= '0' && c <= '9'; }
bool is_ident_start(char c) { return std::isalpha(static_cast<unsigned char>(c)) || c == '_'; }
bool is_ident_char(char c) { return std::isalnum(static_cast<unsigned char>(c)) || c == '_'; }

} // namespace

const char *tok_name(Tok t)
{
    switch (t) {
    case Tok::End: return "end of file";
    case Tok::Ident: return "identifier";
    case Tok::Int: return "integer";
    case Tok::Decimal: return "decimal number";
    case Tok::Duration: return "duration";
    case Tok::TimeOfDay: return "time of day";
    case Tok::Date: return "date";
    case Tok::String: return "string";
    case Tok::LParen: return "'('";
    case Tok::RParen: return "')'";
    case Tok::LBrace: return "'{'";
    case Tok::RBrace: return "'}'";
    case Tok::Comma: return "','";
    case Tok::Semi: return "';'";
    case Tok::Colon: return "':'";
    case Tok::Arrow: return "'->'";
    case Tok::Dot: return "'.'";
    case Tok::Assign: return "'='";
    default: break;
    }
    for (const Keyword &k : keywords)
        if (k.kind == t)
            return k.text;
    return "operator";
}

void Lexer::fail(const std::string &msg) const
{
    throw CompileError(SrcLoc{line_, col_}, msg);
}

void Lexer::advance()
{
    if (cur() == '\n') {
        line_++;
        col_ = 1;
    } else {
        col_++;
    }
    pos_++;
}

void Lexer::skip_space()
{
    for (;;) {
        char c = cur();
        if (c == ' ' || c == '\t' || c == '\r' || c == '\n') {
            advance();
        } else if (c == '#') {
            while (cur() != '\n' && cur() != '\0')
                advance();
        } else {
            return;
        }
    }
}

std::vector<Token> Lexer::run()
{
    std::vector<Token> out;
    for (;;) {
        skip_space();
        start_ = SrcLoc{line_, col_};
        char c = cur();
        if (c == '\0') {
            Token t;
            t.kind = Tok::End;
            t.loc = start_;
            out.push_back(t);
            return out;
        }
        if (is_digit(c)) {
            out.push_back(number());
            continue;
        }
        if (c == '"') {
            out.push_back(string_lit());
            continue;
        }
        if (is_ident_start(c)) {
            out.push_back(word());
            continue;
        }
        Token t;
        t.loc = start_;
        char n = at(1);
        int len = 1;
        switch (c) {
        case '(': t.kind = Tok::LParen; break;
        case ')': t.kind = Tok::RParen; break;
        case '{': t.kind = Tok::LBrace; break;
        case '}': t.kind = Tok::RBrace; break;
        case ',': t.kind = Tok::Comma; break;
        case ';': t.kind = Tok::Semi; break;
        case ':': t.kind = Tok::Colon; break;
        case '.': t.kind = Tok::Dot; break;
        case '+': t.kind = Tok::Plus; break;
        case '*': t.kind = Tok::Star; break;
        case '/': t.kind = Tok::Slash; break;
        case '-':
            if (n == '>') {
                t.kind = Tok::Arrow;
                len = 2;
            } else {
                t.kind = Tok::Minus;
            }
            break;
        case '=':
            if (n == '=') {
                t.kind = Tok::Eq;
                len = 2;
            } else {
                t.kind = Tok::Assign;
            }
            break;
        case '!':
            if (n != '=')
                fail("unexpected '!' (use 'not')");
            t.kind = Tok::Ne;
            len = 2;
            break;
        case '<':
            t.kind = n == '=' ? Tok::Le : Tok::Lt;
            len = n == '=' ? 2 : 1;
            break;
        case '>':
            t.kind = n == '=' ? Tok::Ge : Tok::Gt;
            len = n == '=' ? 2 : 1;
            break;
        default:
            fail(std::string("unexpected character '") + c + "'");
        }
        t.text = src_.substr(pos_, len);
        for (int i = 0; i < len; i++)
            advance();
        out.push_back(t);
    }
}

Token Lexer::number()
{
    Token t;
    t.loc = start_;
    size_t begin = pos_;
    int64_t v = 0;
    int ndigits = 0;
    while (is_digit(cur())) {
        v = v * 10 + (cur() - '0');
        if (v > 1000000000000LL)
            fail("number too large");
        ndigits++;
        advance();
    }

    if (cur() == '-' && ndigits == 4 && is_digit(at(1)) && is_digit(at(2)) && at(3) == '-' &&
        is_digit(at(4)) && is_digit(at(5))) {
        int y = static_cast<int>(v);
        int m = (at(1) - '0') * 10 + (at(2) - '0');
        int d = (at(4) - '0') * 10 + (at(5) - '0');
        for (int i = 0; i < 6; i++)
            advance();
        if (!valid_date(y, m, d))
            fail("invalid date");
        t.kind = Tok::Date;
        t.value = days_from_civil(y, m, d);
    } else if (cur() == ':' && ndigits <= 2 && is_digit(at(1)) && is_digit(at(2))) {
        int64_t h = v;
        int64_t mi = (at(1) - '0') * 10 + (at(2) - '0');
        int64_t s = 0;
        for (int i = 0; i < 3; i++)
            advance();
        if (cur() == ':' && is_digit(at(1)) && is_digit(at(2))) {
            s = (at(1) - '0') * 10 + (at(2) - '0');
            for (int i = 0; i < 3; i++)
                advance();
        }
        if (h > 24 || mi > 59 || s > 59 || (h == 24 && (mi != 0 || s != 0)))
            fail("invalid time of day");
        t.kind = Tok::TimeOfDay;
        t.value = h * 3600 + mi * 60 + s;
    } else if (cur() == '.' && is_digit(at(1))) {
        advance();
        int frac = 0;
        while (is_digit(cur())) {
            if (frac == 4)
                fail("more than four decimal places");
            v = v * 10 + (cur() - '0');
            frac++;
            advance();
        }
        for (; frac < 4; frac++)
            v *= 10;
        t.kind = Tok::Decimal;
        t.value = v;
    } else if (is_ident_start(cur())) {
        // A duration: <n>h, <n>m, <n>s, or a sequence such as 1h30m.
        int64_t total = 0;
        int64_t part = v;
        for (;;) {
            char u = cur();
            int64_t mul = u == 'h' ? 3600 : u == 'm' ? 60 : u == 's' ? 1 : 0;
            if (mul == 0)
                fail("bad duration unit");
            advance();
            total += part * mul;
            if (!is_digit(cur()))
                break;
            part = 0;
            while (is_digit(cur())) {
                part = part * 10 + (cur() - '0');
                advance();
            }
        }
        if (is_ident_char(cur()))
            fail("bad duration");
        t.kind = Tok::Duration;
        t.value = total;
    } else {
        t.kind = Tok::Int;
        t.value = v;
    }
    t.text = src_.substr(begin, pos_ - begin);
    return t;
}

Token Lexer::string_lit()
{
    Token t;
    t.loc = start_;
    t.kind = Tok::String;
    advance();
    for (;;) {
        char c = cur();
        if (c == '\0' || c == '\n')
            fail("unterminated string");
        advance();
        if (c == '"')
            break;
        if (c == '\\') {
            char e = cur();
            advance();
            switch (e) {
            case 'n': t.text += '\n'; break;
            case 't': t.text += '\t'; break;
            case '"': t.text += '"'; break;
            case '\\': t.text += '\\'; break;
            default: fail("unknown escape in string");
            }
            continue;
        }
        t.text += c;
    }
    return t;
}

Token Lexer::word()
{
    Token t;
    t.loc = start_;
    size_t begin = pos_;
    while (is_ident_char(cur()))
        advance();
    t.text = src_.substr(begin, pos_ - begin);
    t.kind = Tok::Ident;
    for (const Keyword &k : keywords) {
        if (t.text == k.text) {
            t.kind = k.kind;
            break;
        }
    }
    return t;
}

} // namespace trl
