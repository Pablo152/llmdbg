// Tokenizer for tariff rule files.
#pragma once

#include "diag.h"

#include <cstdint>
#include <string>
#include <vector>

namespace trl {

enum class Tok {
    End,
    Ident,
    Int,        // 42
    Decimal,    // 0.0490, value scaled to four decimals
    Duration,   // 90s, 5m, 1h30m; value in seconds
    TimeOfDay,  // 08:00 or 08:00:30; value in seconds since midnight
    Date,       // 2024-03-29; value is a day number (caltime.h)
    String,
    KwTariff, KwConst, KwHoliday, KwCap, KwFn, KwLet, KwVar, KwIf, KwElse,
    KwReturn, KwAnd, KwOr, KwNot, KwTrue, KwFalse,
    LParen, RParen, LBrace, RBrace, Comma, Semi, Colon, Arrow, Dot,
    Plus, Minus, Star, Slash, Assign, Eq, Ne, Lt, Le, Gt, Ge,
};

struct Token {
    Tok kind = Tok::End;
    std::string text;
    int64_t value = 0;
    SrcLoc loc;
};

const char *tok_name(Tok t);

class Lexer {
public:
    explicit Lexer(const std::string &src) : src_(src) {}
    std::vector<Token> run();

private:
    [[noreturn]] void fail(const std::string &msg) const;
    char cur() const { return pos_ < src_.size() ? src_[pos_] : '\0'; }
    char at(size_t off) const { return pos_ + off < src_.size() ? src_[pos_ + off] : '\0'; }
    void advance();
    void skip_space();
    Token number();
    Token string_lit();
    Token word();

    const std::string &src_;
    size_t pos_ = 0;
    int line_ = 1;
    int col_ = 1;
    SrcLoc start_;
};

} // namespace trl
