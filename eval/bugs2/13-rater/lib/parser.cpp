#include "parser.h"

namespace trl {

namespace {

ExprPtr make_expr(ExprKind k, SrcLoc loc)
{
    return std::make_unique<Expr>(k, loc);
}

ExprPtr make_binary(ExprKind k, Tok op, ExprPtr l, ExprPtr r, SrcLoc loc)
{
    ExprPtr e = make_expr(k, loc);
    e->op = op;
    e->lhs = std::move(l);
    e->rhs = std::move(r);
    return e;
}

} // namespace

const Token &Parser::peek(size_t k) const
{
    size_t i = pos_ + k;
    return i < toks_.size() ? toks_[i] : toks_.back();
}

const Token &Parser::next()
{
    const Token &t = peek();
    if (pos_ + 1 < toks_.size())
        pos_++;
    return t;
}

bool Parser::accept(Tok k)
{
    if (peek().kind != k)
        return false;
    next();
    return true;
}

const Token &Parser::expect(Tok k, const char *context)
{
    if (peek().kind != k)
        fail(peek(), std::string("expected ") + tok_name(k) + " " + context + ", found " +
                         (peek().kind == Tok::End ? "end of file" : "'" + peek().text + "'"));
    return next();
}

void Parser::fail(const Token &t, const std::string &msg) const
{
    throw CompileError(t.loc, msg);
}

Module Parser::parse_module()
{
    Module m;
    while (peek().kind != Tok::End)
        declaration(m);
    if (m.tariff.empty())
        throw CompileError(SrcLoc{1, 1}, "missing 'tariff' declaration");
    return m;
}

void Parser::declaration(Module &m)
{
    const Token &t = peek();
    switch (t.kind) {
    case Tok::KwTariff: {
        next();
        if (!m.tariff.empty())
            fail(t, "duplicate 'tariff' declaration");
        m.tariff = expect(Tok::String, "after 'tariff'").text;
        expect(Tok::Semi, "after tariff name");
        return;
    }
    case Tok::KwConst: {
        next();
        ConstDecl c;
        c.loc = t.loc;
        c.name = expect(Tok::Ident, "after 'const'").text;
        if (accept(Tok::Colon)) {
            c.has_type = true;
            c.decl_type = type_name();
        }
        expect(Tok::Assign, "in const declaration");
        c.expr = expression();
        expect(Tok::Semi, "after const declaration");
        m.consts.push_back(std::move(c));
        return;
    }
    case Tok::KwHoliday: {
        next();
        HolidayDecl h;
        h.loc = t.loc;
        h.day = expect(Tok::Date, "after 'holiday'").value;
        h.name = expect(Tok::String, "after holiday date").text;
        expect(Tok::Semi, "after holiday declaration");
        m.holidays.push_back(h);
        return;
    }
    case Tok::KwCap: {
        next();
        CapDecl c;
        c.loc = t.loc;
        c.plan = expect(Tok::String, "(plan) after 'cap'").text;
        c.bucket = expect(Tok::String, "(bucket) in cap declaration").text;
        c.amount = money_literal();
        expect(Tok::Semi, "after cap declaration");
        m.caps.push_back(c);
        return;
    }
    case Tok::KwFn:
        m.fns.push_back(function());
        return;
    default:
        fail(t, "expected a declaration, found '" + t.text + "'");
    }
}

FnDecl Parser::function()
{
    FnDecl f;
    f.loc = expect(Tok::KwFn, "").loc;
    f.name = expect(Tok::Ident, "after 'fn'").text;
    expect(Tok::LParen, "after function name");
    if (peek().kind != Tok::RParen) {
        do {
            Param p;
            p.name = expect(Tok::Ident, "(parameter name)").text;
            expect(Tok::Colon, "after parameter name");
            p.type = type_name();
            f.params.push_back(p);
        } while (accept(Tok::Comma));
    }
    expect(Tok::RParen, "after parameters");
    expect(Tok::Arrow, "before return type");
    f.ret = type_name();
    f.body = block();
    return f;
}

Type Parser::type_name()
{
    const Token &t = expect(Tok::Ident, "(type name)");
    Type ty;
    if (!type_from_name(t.text, &ty))
        fail(t, "unknown type '" + t.text + "'");
    return ty;
}

int64_t Parser::money_literal()
{
    bool neg = accept(Tok::Minus);
    const Token &t = peek();
    int64_t v;
    if (t.kind == Tok::Int)
        v = t.value * kMoneyScale;
    else if (t.kind == Tok::Decimal)
        v = t.value;
    else
        fail(t, "expected an amount");
    next();
    const Token &cur = expect(Tok::Ident, "(currency) after amount");
    if (cur.text != "EUR")
        fail(cur, "unknown currency '" + cur.text + "'");
    return neg ? -v : v;
}

Block Parser::block()
{
    expect(Tok::LBrace, "to start a block");
    Block b;
    while (peek().kind != Tok::RBrace) {
        if (peek().kind == Tok::End)
            fail(peek(), "unterminated block");
        b.push_back(statement());
    }
    next();
    return b;
}

StmtPtr Parser::binding(StmtKind kind)
{
    const Token &kw = next();
    auto s = std::make_unique<Stmt>(kind, kw.loc);
    s->name = expect(Tok::Ident, "(variable name)").text;
    if (accept(Tok::Colon)) {
        s->has_type = true;
        s->decl_type = type_name();
    }
    expect(Tok::Assign, "in variable declaration");
    s->expr = expression();
    expect(Tok::Semi, "after variable declaration");
    return s;
}

StmtPtr Parser::if_statement()
{
    const Token &kw = expect(Tok::KwIf, "");
    auto s = std::make_unique<Stmt>(StmtKind::If, kw.loc);
    s->expr = expression();
    s->then_body = block();
    if (accept(Tok::KwElse)) {
        s->has_else = true;
        if (peek().kind == Tok::KwIf)
            s->else_body.push_back(if_statement());
        else
            s->else_body = block();
    }
    return s;
}

StmtPtr Parser::statement()
{
    const Token &t = peek();
    switch (t.kind) {
    case Tok::KwLet:
        return binding(StmtKind::Let);
    case Tok::KwVar:
        return binding(StmtKind::Var);
    case Tok::KwIf:
        return if_statement();
    case Tok::KwReturn: {
        next();
        auto s = std::make_unique<Stmt>(StmtKind::Return, t.loc);
        s->expr = expression();
        expect(Tok::Semi, "after return value");
        return s;
    }
    case Tok::Ident:
        if (peek(1).kind == Tok::Assign) {
            auto s = std::make_unique<Stmt>(StmtKind::Assign, t.loc);
            s->name = next().text;
            next();
            s->expr = expression();
            expect(Tok::Semi, "after assignment");
            return s;
        }
        break;
    default:
        break;
    }
    auto s = std::make_unique<Stmt>(StmtKind::ExprStmt, t.loc);
    s->expr = expression();
    expect(Tok::Semi, "after expression");
    return s;
}

ExprPtr Parser::expression()
{
    return or_expr();
}

ExprPtr Parser::or_expr()
{
    ExprPtr l = and_expr();
    while (peek().kind == Tok::KwOr) {
        SrcLoc loc = next().loc;
        ExprPtr r = and_expr();
        l = make_binary(ExprKind::Or, Tok::KwOr, std::move(l), std::move(r), loc);
    }
    return l;
}

ExprPtr Parser::and_expr()
{
    ExprPtr l = not_expr();
    while (peek().kind == Tok::KwAnd) {
        SrcLoc loc = next().loc;
        ExprPtr r = not_expr();
        l = make_binary(ExprKind::And, Tok::KwAnd, std::move(l), std::move(r), loc);
    }
    return l;
}

ExprPtr Parser::not_expr()
{
    if (peek().kind == Tok::KwNot) {
        SrcLoc loc = next().loc;
        ExprPtr e = make_expr(ExprKind::Not, loc);
        e->lhs = not_expr();
        return e;
    }
    return compare();
}

ExprPtr Parser::compare()
{
    ExprPtr l = sum();
    Tok k = peek().kind;
    if (k == Tok::Eq || k == Tok::Ne || k == Tok::Lt || k == Tok::Le || k == Tok::Gt ||
        k == Tok::Ge) {
        SrcLoc loc = next().loc;
        ExprPtr r = sum();
        l = make_binary(ExprKind::Binary, k, std::move(l), std::move(r), loc);
        Tok k2 = peek().kind;
        if (k2 == Tok::Eq || k2 == Tok::Ne || k2 == Tok::Lt || k2 == Tok::Le || k2 == Tok::Gt ||
            k2 == Tok::Ge)
            fail(peek(), "comparisons cannot be chained");
    }
    return l;
}

ExprPtr Parser::sum()
{
    ExprPtr l = term();
    while (peek().kind == Tok::Plus || peek().kind == Tok::Minus) {
        const Token &op = next();
        ExprPtr r = term();
        l = make_binary(ExprKind::Binary, op.kind, std::move(l), std::move(r), op.loc);
    }
    return l;
}

ExprPtr Parser::term()
{
    ExprPtr l = unary();
    while (peek().kind == Tok::Star || peek().kind == Tok::Slash) {
        const Token &op = next();
        ExprPtr r = unary();
        l = make_binary(ExprKind::Binary, op.kind, std::move(l), std::move(r), op.loc);
    }
    return l;
}

ExprPtr Parser::unary()
{
    if (peek().kind == Tok::Minus) {
        SrcLoc loc = next().loc;
        ExprPtr e = make_expr(ExprKind::Neg, loc);
        e->lhs = unary();
        return e;
    }
    return primary();
}

ExprPtr Parser::primary()
{
    const Token &t = peek();
    switch (t.kind) {
    case Tok::Int:
    case Tok::Decimal: {
        next();
        if (peek().kind == Tok::Ident && peek().text == "EUR") {
            next();
            ExprPtr e = make_expr(ExprKind::MoneyLit, t.loc);
            e->value = t.kind == Tok::Int ? t.value * kMoneyScale : t.value;
            return e;
        }
        if (t.kind == Tok::Decimal)
            fail(t, "a decimal number needs a currency (EUR)");
        ExprPtr e = make_expr(ExprKind::IntLit, t.loc);
        e->value = t.value;
        return e;
    }
    case Tok::Duration:
    case Tok::TimeOfDay: {
        next();
        ExprPtr e = make_expr(ExprKind::DurationLit, t.loc);
        e->value = t.value;
        return e;
    }
    case Tok::Date: {
        next();
        ExprPtr e = make_expr(ExprKind::TimeLit, t.loc);
        e->value = t.value * 86400;
        return e;
    }
    case Tok::String: {
        next();
        ExprPtr e = make_expr(ExprKind::StringLit, t.loc);
        e->name = t.text;
        return e;
    }
    case Tok::KwTrue:
    case Tok::KwFalse: {
        next();
        ExprPtr e = make_expr(ExprKind::BoolLit, t.loc);
        e->value = t.kind == Tok::KwTrue;
        return e;
    }
    case Tok::LParen: {
        next();
        ExprPtr e = expression();
        expect(Tok::RParen, "to close '('");
        return e;
    }
    case Tok::Ident: {
        next();
        if (peek().kind == Tok::Dot) {
            next();
            const Token &member = expect(Tok::Ident, "after '.'");
            ExprPtr e = make_expr(ExprKind::Field, t.loc);
            e->name = t.text + "." + member.text;
            return e;
        }
        if (peek().kind == Tok::LParen) {
            next();
            ExprPtr e = make_expr(ExprKind::Call, t.loc);
            e->name = t.text;
            if (peek().kind != Tok::RParen) {
                do {
                    e->args.push_back(expression());
                } while (accept(Tok::Comma));
            }
            expect(Tok::RParen, "after arguments");
            return e;
        }
        ExprPtr e = make_expr(ExprKind::Name, t.loc);
        e->name = t.text;
        return e;
    }
    default:
        fail(t, t.kind == Tok::End ? "unexpected end of file" : "unexpected '" + t.text + "'");
    }
}

} // namespace trl
