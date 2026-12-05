// Recursive-descent parser for tariff rule files.
//
//   module   := decl*
//   decl     := 'tariff' STRING ';'
//             | 'const' NAME [':' type] '=' expr ';'
//             | 'holiday' DATE STRING ';'
//             | 'cap' STRING STRING money ';'
//             | 'fn' NAME '(' [param {',' param}] ')' '->' type block
//   stmt     := 'let' NAME [':' type] '=' expr ';'
//             | 'var' NAME [':' type] '=' expr ';'
//             | NAME '=' expr ';'
//             | 'if' expr block ['else' (if-stmt | block)]
//             | 'return' expr ';'
//             | expr ';'
//   expr     := and {'or' and}
//   and      := not {'and' not}
//   not      := 'not' not | compare
//   compare  := sum [('=='|'!='|'<'|'<='|'>'|'>=') sum]
//   sum      := term {('+'|'-') term}
//   term     := unary {('*'|'/') unary}
//   unary    := '-' unary | primary
//   primary  := INT | money | DURATION | TIMEOFDAY | DATE | STRING | 'true' | 'false'
//             | NAME | NAME '.' NAME | NAME '(' [expr {',' expr}] ')' | '(' expr ')'
//   money    := (INT | DECIMAL) 'EUR'
#pragma once

#include "ast.h"
#include "lexer.h"

#include <vector>

namespace trl {

class Parser {
public:
    explicit Parser(std::vector<Token> toks) : toks_(std::move(toks)) {}
    Module parse_module();

private:
    const Token &peek(size_t k = 0) const;
    const Token &next();
    bool accept(Tok k);
    const Token &expect(Tok k, const char *context);
    [[noreturn]] void fail(const Token &t, const std::string &msg) const;

    void declaration(Module &m);
    FnDecl function();
    Type type_name();
    int64_t money_literal();

    Block block();
    StmtPtr statement();
    StmtPtr if_statement();
    StmtPtr binding(StmtKind kind);

    ExprPtr expression();
    ExprPtr or_expr();
    ExprPtr and_expr();
    ExprPtr not_expr();
    ExprPtr compare();
    ExprPtr sum();
    ExprPtr term();
    ExprPtr unary();
    ExprPtr primary();

    std::vector<Token> toks_;
    size_t pos_ = 0;
};

} // namespace trl
