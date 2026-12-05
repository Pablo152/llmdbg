#include "codegen.h"
#include "sema.h"

#include <map>

namespace trl {

namespace {

Op arith_op(Tok t)
{
    switch (t) {
    case Tok::Plus: return OP_ADD;
    case Tok::Minus: return OP_SUB;
    case Tok::Star: return OP_MUL;
    case Tok::Slash: return OP_DIV;
    case Tok::Eq: return OP_EQ;
    case Tok::Ne: return OP_NE;
    case Tok::Lt: return OP_LT;
    case Tok::Le: return OP_LE;
    case Tok::Gt: return OP_GT;
    case Tok::Ge: return OP_GE;
    default: return OP_NOP;
    }
}

class Generator {
public:
    Generator(const Module &m, StrPool &pool, Program &prog) : m_(m), pool_(pool), prog_(prog) {}
    void function(const FnDecl &d, Function &f);

private:
    int emit(Op op, int line, int a = 0, int b = 0);
    int here() const { return static_cast<int>(fn_->code.size()); }
    void patch(int at, int target) { fn_->code[at].a = target; }
    int constant(int64_t v, Type t);

    void block(const Block &b);
    void stmt(const Stmt &s);
    void expr(const Expr &e);

    const Module &m_;
    StrPool &pool_;
    Program &prog_;
    Function *fn_ = nullptr;
    std::map<std::pair<int64_t, int>, int> const_index_;
};

int Generator::emit(Op op, int line, int a, int b)
{
    Insn in;
    in.op = op;
    in.a = a;
    in.b = b;
    in.line = line;
    fn_->code.push_back(in);
    return here() - 1;
}

int Generator::constant(int64_t v, Type t)
{
    auto key = std::make_pair(v, static_cast<int>(t));
    auto it = const_index_.find(key);
    if (it != const_index_.end())
        return it->second;
    int k = static_cast<int>(prog_.consts.size());
    prog_.consts.push_back(Constant{v, t});
    const_index_.emplace(key, k);
    return k;
}

void Generator::function(const FnDecl &d, Function &f)
{
    fn_ = &f;
    f.name = d.name;
    f.nparams = static_cast<int>(d.params.size());
    f.nlocals = d.nlocals;
    f.ret = d.ret;
    for (const Param &p : d.params)
        f.param_types.push_back(p.type);
    f.local_names = d.local_names;
    block(d.body);
    fn_ = nullptr;
}

void Generator::block(const Block &b)
{
    for (const StmtPtr &s : b) {
        stmt(*s);
        if (s->kind == StmtKind::Return)
            break;
    }
}

void Generator::stmt(const Stmt &s)
{
    int line = s.loc.line;
    switch (s.kind) {
    case StmtKind::Let:
    case StmtKind::Var:
    case StmtKind::Assign:
        expr(*s.expr);
        emit(OP_STORE, line, s.slot);
        return;
    case StmtKind::Return:
        expr(*s.expr);
        emit(OP_RET, line);
        return;
    case StmtKind::ExprStmt:
        expr(*s.expr);
        if (s.expr->type != Type::Void)
            emit(OP_POP, line);
        return;
    case StmtKind::If: {
        expr(*s.expr);
        int skip_then = emit(OP_JF, line);
        block(s.then_body);
        if (!s.has_else) {
            patch(skip_then, here());
            return;
        }
        int skip_else = -1;
        if (!always_returns(s.then_body))
            skip_else = emit(OP_JMP, line);
        patch(skip_then, here());
        block(s.else_body);
        if (skip_else >= 0)
            patch(skip_else, here());
        return;
    }
    }
}

void Generator::expr(const Expr &e)
{
    int line = e.loc.line;
    switch (e.kind) {
    case ExprKind::IntLit:
    case ExprKind::MoneyLit:
    case ExprKind::DurationLit:
    case ExprKind::TimeLit:
        emit(OP_CONST, line, constant(e.value, e.type));
        return;
    case ExprKind::StringLit:
        emit(OP_CONST, line, constant(pool_.intern(e.name), Type::String));
        return;
    case ExprKind::BoolLit:
        emit(e.value ? OP_TRUE : OP_FALSE, line);
        return;
    case ExprKind::Name:
        if (e.ref == RefKind::Local)
            emit(OP_LOAD, line, e.index);
        else
            expr(*m_.consts[e.index].expr);
        return;
    case ExprKind::Field:
        emit(OP_FIELD, line, e.index);
        return;
    case ExprKind::Call:
        for (const ExprPtr &a : e.args)
            expr(*a);
        emit(e.ref == RefKind::Function ? OP_CALL : OP_BUILTIN, line, e.index,
             static_cast<int>(e.args.size()));
        return;
    case ExprKind::Neg:
        expr(*e.lhs);
        emit(OP_NEG, line);
        return;
    case ExprKind::Not:
        expr(*e.lhs);
        emit(OP_NOT, line);
        return;
    case ExprKind::Binary:
        expr(*e.lhs);
        expr(*e.rhs);
        emit(arith_op(e.op), line);
        return;
    case ExprKind::And:
    case ExprKind::Or: {
        // Short circuit: the left value decides unless it is true (and) or
        // false (or); in that case it is dropped and the right operand is
        // the result.
        expr(*e.lhs);
        int j = emit(e.kind == ExprKind::And ? OP_JFK : OP_JTK, line);
        expr(*e.rhs);
        patch(j, here());
        return;
    }
    }
}

} // namespace

int Program::find_function(const std::string &name) const
{
    for (size_t i = 0; i < funcs.size(); i++)
        if (funcs[i].name == name)
            return static_cast<int>(i);
    return -1;
}

void generate(const Module &m, const HostSpec &host, StrPool &pool, Program &prog)
{
    prog.tariff = m.tariff;
    prog.strings = &pool;
    prog.builtins = host.builtins;
    prog.fields = host.fields;
    for (const HolidayDecl &h : m.holidays)
        prog.holidays.push_back(Holiday{h.day, h.name});
    for (const CapDecl &c : m.caps)
        prog.caps.push_back(Cap{c.plan, c.bucket, c.amount});

    Generator g(m, pool, prog);
    prog.funcs.resize(m.fns.size());
    for (size_t i = 0; i < m.fns.size(); i++)
        g.function(m.fns[i], prog.funcs[i]);
}

} // namespace trl
