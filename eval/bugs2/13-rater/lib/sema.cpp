#include "sema.h"

#include <map>

namespace trl {

namespace {

struct Local {
    std::string name;
    int slot;
    Type type;
    bool mutable_;
};

bool is_ordered(Type t)
{
    return t == Type::Int || t == Type::Money || t == Type::Duration || t == Type::Time;
}

const char *op_text(Tok op)
{
    switch (op) {
    case Tok::Plus: return "+";
    case Tok::Minus: return "-";
    case Tok::Star: return "*";
    case Tok::Slash: return "/";
    case Tok::Eq: return "==";
    case Tok::Ne: return "!=";
    case Tok::Lt: return "<";
    case Tok::Le: return "<=";
    case Tok::Gt: return ">";
    case Tok::Ge: return ">=";
    default: return "?";
    }
}

// Result type of an arithmetic or comparison operator, or Error.
Type binary_type(Tok op, Type l, Type r)
{
    switch (op) {
    case Tok::Plus:
        if (l == r && (l == Type::Int || l == Type::Money || l == Type::Duration))
            return l;
        if ((l == Type::Time && r == Type::Duration) || (l == Type::Duration && r == Type::Time))
            return Type::Time;
        return Type::Error;
    case Tok::Minus:
        if (l == r && (l == Type::Int || l == Type::Money || l == Type::Duration))
            return l;
        if (l == Type::Time && r == Type::Duration)
            return Type::Time;
        if (l == Type::Time && r == Type::Time)
            return Type::Duration;
        return Type::Error;
    case Tok::Star:
        if (l == Type::Int && r == Type::Int)
            return Type::Int;
        if ((l == Type::Money && r == Type::Int) || (l == Type::Int && r == Type::Money))
            return Type::Money;
        if ((l == Type::Duration && r == Type::Int) || (l == Type::Int && r == Type::Duration))
            return Type::Duration;
        return Type::Error;
    case Tok::Slash:
        if (r != Type::Int)
            return Type::Error;
        if (l == Type::Int || l == Type::Money || l == Type::Duration)
            return l;
        return Type::Error;
    case Tok::Eq:
    case Tok::Ne:
        if (l == r && l != Type::Void && l != Type::Error)
            return Type::Bool;
        return Type::Error;
    case Tok::Lt:
    case Tok::Le:
    case Tok::Gt:
    case Tok::Ge:
        if (l == r && is_ordered(l))
            return Type::Bool;
        return Type::Error;
    default:
        return Type::Error;
    }
}

class Checker {
public:
    Checker(Module &m, const HostSpec &host) : m_(m), host_(host) {}
    void run();

private:
    [[noreturn]] void fail(SrcLoc loc, const std::string &msg) const
    {
        throw CompileError(loc, msg);
    }

    void check_const(ConstDecl &c, int index);
    bool is_constant(const Expr &e) const;
    void check_function(FnDecl &f);
    void check_block(Block &b);
    void check_stmt(Stmt &s);
    Type check_expr(Expr &e);
    Type check_call(Expr &e);
    void expect_type(const Expr &e, Type want, const char *what) const;

    const Local *find_local(const std::string &name) const;
    int declare_local(const std::string &name, Type t, bool mut, SrcLoc loc);

    Module &m_;
    const HostSpec &host_;
    std::map<std::string, int> consts_;
    std::map<std::string, int> fns_;
    std::map<std::string, int> builtins_;
    std::map<std::string, int> fields_;
    std::vector<Type> const_types_;

    FnDecl *fn_ = nullptr;
    std::vector<std::vector<Local>> scopes_;
};

void Checker::run()
{
    for (size_t i = 0; i < host_.builtins.size(); i++)
        builtins_[host_.builtins[i].name] = static_cast<int>(i);
    for (size_t i = 0; i < host_.fields.size(); i++)
        fields_[host_.fields[i].name] = static_cast<int>(i);

    for (size_t i = 0; i < m_.fns.size(); i++) {
        FnDecl &f = m_.fns[i];
        if (fns_.count(f.name) || builtins_.count(f.name))
            fail(f.loc, "function '" + f.name + "' is already defined");
        if (f.ret == Type::Void)
            fail(f.loc, "function '" + f.name + "' must return a value");
        fns_[f.name] = static_cast<int>(i);
    }

    const_types_.assign(m_.consts.size(), Type::Error);
    for (size_t i = 0; i < m_.consts.size(); i++)
        check_const(m_.consts[i], static_cast<int>(i));

    for (size_t i = 0; i < m_.holidays.size(); i++)
        for (size_t j = 0; j < i; j++)
            if (m_.holidays[i].day == m_.holidays[j].day)
                fail(m_.holidays[i].loc, "holiday declared twice");

    for (const CapDecl &c : m_.caps)
        if (c.amount < 0)
            fail(c.loc, "a cap cannot be negative");

    for (FnDecl &f : m_.fns)
        check_function(f);
}

bool Checker::is_constant(const Expr &e) const
{
    switch (e.kind) {
    case ExprKind::IntLit:
    case ExprKind::MoneyLit:
    case ExprKind::DurationLit:
    case ExprKind::TimeLit:
    case ExprKind::StringLit:
    case ExprKind::BoolLit:
        return true;
    case ExprKind::Name:
        return consts_.count(e.name) != 0;
    case ExprKind::Neg:
    case ExprKind::Not:
        return is_constant(*e.lhs);
    case ExprKind::Binary:
    case ExprKind::And:
    case ExprKind::Or:
        return is_constant(*e.lhs) && is_constant(*e.rhs);
    default:
        return false;
    }
}

void Checker::check_const(ConstDecl &c, int index)
{
    if (consts_.count(c.name) || fns_.count(c.name))
        fail(c.loc, "'" + c.name + "' is already defined");
    if (!is_constant(*c.expr))
        fail(c.expr->loc, "the value of a const must be a constant expression");
    Type t = check_expr(*c.expr);
    if (c.has_type && t != c.decl_type)
        fail(c.loc, std::string("const '") + c.name + "' is declared " + type_name(c.decl_type) +
                        " but its value is " + type_name(t));
    const_types_[index] = t;
    consts_[c.name] = index;
}

const Local *Checker::find_local(const std::string &name) const
{
    for (auto s = scopes_.rbegin(); s != scopes_.rend(); ++s)
        for (const Local &l : *s)
            if (l.name == name)
                return &l;
    return nullptr;
}

int Checker::declare_local(const std::string &name, Type t, bool mut, SrcLoc loc)
{
    if (find_local(name))
        fail(loc, "'" + name + "' is already defined in this function");
    if (consts_.count(name))
        fail(loc, "'" + name + "' is a constant");
    int slot = fn_->nlocals++;
    fn_->local_names.push_back(name);
    scopes_.back().push_back(Local{name, slot, t, mut});
    return slot;
}

void Checker::check_function(FnDecl &f)
{
    fn_ = &f;
    f.nlocals = 0;
    f.local_names.clear();
    scopes_.clear();
    scopes_.emplace_back();
    for (const Param &p : f.params)
        declare_local(p.name, p.type, false, f.loc);
    check_block(f.body);
    if (!always_returns(f.body))
        fail(f.loc, "function '" + f.name + "' can end without returning a value");
    scopes_.clear();
    fn_ = nullptr;
}

void Checker::check_block(Block &b)
{
    scopes_.emplace_back();
    for (StmtPtr &s : b)
        check_stmt(*s);
    scopes_.pop_back();
}

void Checker::expect_type(const Expr &e, Type want, const char *what) const
{
    if (e.type != want)
        fail(e.loc, std::string(what) + " must be " + type_name(want) + ", not " +
                        type_name(e.type));
}

void Checker::check_stmt(Stmt &s)
{
    switch (s.kind) {
    case StmtKind::Let:
    case StmtKind::Var: {
        Type t = check_expr(*s.expr);
        if (t == Type::Void)
            fail(s.expr->loc, "this expression has no value");
        if (s.has_type && t != s.decl_type)
            fail(s.loc, std::string("'") + s.name + "' is declared " + type_name(s.decl_type) +
                            " but initialised with " + type_name(t));
        s.slot = declare_local(s.name, t, s.kind == StmtKind::Var, s.loc);
        return;
    }
    case StmtKind::Assign: {
        const Local *l = find_local(s.name);
        if (!l)
            fail(s.loc, "unknown variable '" + s.name + "'");
        if (!l->mutable_)
            fail(s.loc, "'" + s.name + "' cannot be assigned (declare it with 'var')");
        Type t = check_expr(*s.expr);
        if (t != l->type)
            fail(s.loc, std::string("cannot assign ") + type_name(t) + " to '" + s.name +
                            "' of type " + type_name(l->type));
        s.slot = l->slot;
        return;
    }
    case StmtKind::If:
        check_expr(*s.expr);
        expect_type(*s.expr, Type::Bool, "an if condition");
        check_block(s.then_body);
        if (s.has_else)
            check_block(s.else_body);
        return;
    case StmtKind::Return:
        check_expr(*s.expr);
        expect_type(*s.expr, fn_->ret, "the return value");
        return;
    case StmtKind::ExprStmt:
        if (s.expr->kind != ExprKind::Call)
            fail(s.loc, "only a call can be used as a statement");
        check_expr(*s.expr);
        return;
    }
}

Type Checker::check_call(Expr &e)
{
    auto fi = fns_.find(e.name);
    if (fi != fns_.end()) {
        const FnDecl &f = m_.fns[fi->second];
        e.ref = RefKind::Function;
        e.index = fi->second;
        if (e.args.size() != f.params.size())
            fail(e.loc, "'" + e.name + "' takes " + std::to_string(f.params.size()) +
                            " argument(s), " + std::to_string(e.args.size()) + " given");
        for (size_t i = 0; i < e.args.size(); i++) {
            Type t = check_expr(*e.args[i]);
            if (t != f.params[i].type)
                fail(e.args[i]->loc, std::string("argument ") + std::to_string(i + 1) + " of '" +
                                         e.name + "' must be " + type_name(f.params[i].type) +
                                         ", not " + type_name(t));
        }
        return f.ret;
    }
    auto bi = builtins_.find(e.name);
    if (bi == builtins_.end())
        fail(e.loc, "unknown function '" + e.name + "'");
    const BuiltinSpec &b = host_.builtins[bi->second];
    e.ref = RefKind::Builtin;
    e.index = bi->second;
    if (e.args.size() != b.params.size())
        fail(e.loc, "'" + e.name + "' takes " + std::to_string(b.params.size()) +
                        " argument(s), " + std::to_string(e.args.size()) + " given");
    for (size_t i = 0; i < e.args.size(); i++) {
        Type t = check_expr(*e.args[i]);
        if (t != b.params[i])
            fail(e.args[i]->loc, std::string("argument ") + std::to_string(i + 1) + " of '" +
                                     e.name + "' must be " + type_name(b.params[i]) + ", not " +
                                     type_name(t));
    }
    return b.ret;
}

Type Checker::check_expr(Expr &e)
{
    switch (e.kind) {
    case ExprKind::IntLit: e.type = Type::Int; break;
    case ExprKind::MoneyLit: e.type = Type::Money; break;
    case ExprKind::DurationLit: e.type = Type::Duration; break;
    case ExprKind::TimeLit: e.type = Type::Time; break;
    case ExprKind::StringLit: e.type = Type::String; break;
    case ExprKind::BoolLit: e.type = Type::Bool; break;
    case ExprKind::Name: {
        if (fn_) {
            if (const Local *l = find_local(e.name)) {
                e.ref = RefKind::Local;
                e.index = l->slot;
                e.type = l->type;
                break;
            }
        }
        auto ci = consts_.find(e.name);
        if (ci == consts_.end())
            fail(e.loc, "unknown name '" + e.name + "'");
        e.ref = RefKind::Const;
        e.index = ci->second;
        e.type = const_types_[ci->second];
        break;
    }
    case ExprKind::Field: {
        auto fi = fields_.find(e.name);
        if (fi == fields_.end())
            fail(e.loc, "unknown field '" + e.name + "'");
        e.ref = RefKind::Field;
        e.index = fi->second;
        e.type = host_.fields[fi->second].type;
        break;
    }
    case ExprKind::Call:
        e.type = check_call(e);
        break;
    case ExprKind::Neg: {
        Type t = check_expr(*e.lhs);
        if (t != Type::Int && t != Type::Money && t != Type::Duration)
            fail(e.loc, std::string("cannot negate a ") + type_name(t));
        e.type = t;
        break;
    }
    case ExprKind::Not:
        check_expr(*e.lhs);
        expect_type(*e.lhs, Type::Bool, "the operand of 'not'");
        e.type = Type::Bool;
        break;
    case ExprKind::And:
    case ExprKind::Or:
        check_expr(*e.lhs);
        check_expr(*e.rhs);
        expect_type(*e.lhs, Type::Bool, e.kind == ExprKind::And ? "an operand of 'and'"
                                                                 : "an operand of 'or'");
        expect_type(*e.rhs, Type::Bool, e.kind == ExprKind::And ? "an operand of 'and'"
                                                                 : "an operand of 'or'");
        e.type = Type::Bool;
        break;
    case ExprKind::Binary: {
        Type l = check_expr(*e.lhs);
        Type r = check_expr(*e.rhs);
        Type t = binary_type(e.op, l, r);
        if (t == Type::Error)
            fail(e.loc, std::string("operator ") + op_text(e.op) + " cannot be applied to " +
                            type_name(l) + " and " + type_name(r));
        e.type = t;
        break;
    }
    }
    return e.type;
}

} // namespace

bool always_returns(const Block &b)
{
    for (const StmtPtr &s : b) {
        if (s->kind == StmtKind::Return)
            return true;
        if (s->kind == StmtKind::If && s->has_else && always_returns(s->then_body) &&
            always_returns(s->else_body))
            return true;
    }
    return false;
}

void check_module(Module &m, const HostSpec &host)
{
    Checker c(m, host);
    c.run();
}

} // namespace trl
