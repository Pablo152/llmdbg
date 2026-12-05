// The code generator is deliberately simple: every 'and'/'or' leaves its
// value on the stack with a keeping jump (JFK/JTK), every 'if' then tests
// that value again with JF, and constant expressions are computed at run
// time.  The passes here clean up after it:
//
//   fold_constants   CONST CONST <op>, CONST NEG, TRUE/FALSE NOT
//   thread_jumps     a jump whose outcome at its target is already known goes
//                    straight to where control ends up
//   drop_jumps       JMP to the next instruction
//   fuse             compare + JF/JT -> compare-and-jump; NOT + JF/JT;
//                    LOAD/FIELD + CONST + EQ -> LOAD_EQK/FIELD_EQK
//   compact          removes NOPs and unreachable code, renumbers targets
//
// None of the passes moves an instruction; they only rewrite instructions in
// place or turn them into NOPs.  compact() is the only place where addresses
// change.
#include "opt.h"
#include "flow.h"

namespace trl {

namespace {

constexpr int kMaxRounds = 8;

std::vector<char> jump_targets(const std::vector<Insn> &code)
{
    std::vector<char> t(code.size() + 1, 0);
    for (const Insn &in : code)
        if (info(in.op).flags & F_JUMP)
            t[in.a] = 1;
    return t;
}

int add_constant(Program &p, int64_t v, Type t)
{
    for (size_t i = 0; i < p.consts.size(); i++)
        if (p.consts[i].value == v && p.consts[i].type == t)
            return static_cast<int>(i);
    p.consts.push_back(Constant{v, t});
    return static_cast<int>(p.consts.size() - 1);
}

bool fold_binary(uint8_t op, int64_t l, int64_t r, int64_t *out)
{
    switch (op) {
    case OP_ADD: *out = l + r; return true;
    case OP_SUB: *out = l - r; return true;
    case OP_MUL: *out = l * r; return true;
    case OP_DIV:
        if (r == 0)
            return false;   // leave it to the VM to report
        *out = l / r;
        return true;
    case OP_EQ: *out = l == r; return true;
    case OP_NE: *out = l != r; return true;
    case OP_LT: *out = l < r; return true;
    case OP_LE: *out = l <= r; return true;
    case OP_GT: *out = l > r; return true;
    case OP_GE: *out = l >= r; return true;
    default: return false;
    }
}

// Type of a folded arithmetic result (see binary_type in sema.cpp).
Type folded_type(Type l, Type r)
{
    if (l == Type::Money || r == Type::Money)
        return Type::Money;
    if (l == Type::Time && r == Type::Time)
        return Type::Duration;
    if (l == Type::Time || r == Type::Time)
        return Type::Time;
    if (l == Type::Duration || r == Type::Duration)
        return Type::Duration;
    return Type::Int;
}

bool fold_constants(Program &p, Function &f)
{
    std::vector<Insn> &c = f.code;
    std::vector<char> target = jump_targets(c);
    bool changed = false;
    for (size_t i = 0; i + 1 < c.size(); i++) {
        Insn &a = c[i];
        Insn &b = c[i + 1];
        if (target[i + 1])
            continue;
        if (a.op == OP_CONST && b.op == OP_NEG) {
            Constant k = p.consts[a.a];
            a.a = add_constant(p, -k.value, k.type);
            b.op = OP_NOP;
            changed = true;
            continue;
        }
        if ((a.op == OP_TRUE || a.op == OP_FALSE) && b.op == OP_NOT) {
            a.op = a.op == OP_TRUE ? OP_FALSE : OP_TRUE;
            b.op = OP_NOP;
            changed = true;
            continue;
        }
        if (i + 2 >= c.size() || a.op != OP_CONST || b.op != OP_CONST || target[i + 2])
            continue;
        Insn &op = c[i + 2];
        Constant l = p.consts[a.a];
        Constant r = p.consts[b.a];
        int64_t v;
        if (!fold_binary(op.op, l.value, r.value, &v))
            continue;
        if (info(op.op).flags & F_CMP) {
            a.op = v ? OP_TRUE : OP_FALSE;
            a.a = 0;
        } else {
            a.a = add_constant(p, v, folded_type(l.type, r.type));
        }
        b.op = OP_NOP;
        op.op = OP_NOP;
        changed = true;
    }
    return changed;
}

int thread_jumps(Function &f)
{
    std::vector<Insn> &c = f.code;
    int changed = 0;
    for (size_t pc = 0; pc < c.size(); pc++) {
        Insn &in = c[pc];
        uint16_t fl = info(in.op).flags;
        if (!(fl & F_JUMP))
            continue;
        int dest;
        uint8_t op = in.op;
        if (fl & F_KEEP) {
            // The value tested here is the value that arrives at the target.
            KnownFlow k = follow_known(c, in.a, (fl & F_ON_TRUE) != 0);
            dest = k.dest;
            if (!k.keep)
                op = (fl & F_ON_TRUE) ? OP_JT : OP_JF;
        } else {
            dest = skip_jmps(c, in.a);
        }
        if (dest != in.a || op != in.op) {
            in.a = dest;
            in.op = op;
            changed++;
        }
    }
    return changed;
}

bool drop_jumps(Function &f)
{
    bool changed = false;
    for (size_t pc = 0; pc < f.code.size(); pc++) {
        Insn &in = f.code[pc];
        if (in.op == OP_JMP && in.a == static_cast<int>(pc) + 1) {
            in.op = OP_NOP;
            in.a = 0;
            changed = true;
        }
    }
    return changed;
}

uint8_t fused_jump(uint8_t cmp, bool on_true)
{
    switch (cmp) {
    case OP_EQ: return on_true ? OP_JEQ : OP_JNE;
    case OP_NE: return on_true ? OP_JNE : OP_JEQ;
    case OP_LT: return on_true ? OP_JLT : OP_JGE;
    case OP_LE: return on_true ? OP_JLE : OP_JGT;
    case OP_GT: return on_true ? OP_JGT : OP_JLE;
    case OP_GE: return on_true ? OP_JGE : OP_JLT;
    default: return OP_NOP;
    }
}

void fuse(Function &f)
{
    std::vector<Insn> &c = f.code;
    std::vector<char> target = jump_targets(c);
    for (size_t i = 0; i + 1 < c.size(); i++) {
        Insn &a = c[i];
        Insn &b = c[i + 1];
        if (target[i + 1])
            continue;
        if (i + 2 < c.size() && (a.op == OP_LOAD || a.op == OP_FIELD) && b.op == OP_CONST &&
            c[i + 2].op == OP_EQ && !target[i + 2]) {
            a.op = a.op == OP_LOAD ? OP_LOAD_EQK : OP_FIELD_EQK;
            a.b = b.a;
            b.op = OP_NOP;
            c[i + 2].op = OP_NOP;
            i += 2;
            continue;
        }
        if (b.op != OP_JF && b.op != OP_JT)
            continue;
        if (info(a.op).flags & F_CMP) {
            a.op = fused_jump(a.op, b.op == OP_JT);
            a.a = b.a;
        } else if (a.op == OP_NOT) {
            a.op = b.op == OP_JT ? OP_JF : OP_JT;
            a.a = b.a;
        } else {
            continue;
        }
        b.op = OP_NOP;
        b.a = 0;
        i++;
    }
}

void compact(Function &f)
{
    std::vector<Insn> &c = f.code;
    size_t n = c.size();
    std::vector<char> live(n, 0);
    std::vector<size_t> work;
    work.push_back(0);
    while (!work.empty()) {
        size_t pc = work.back();
        work.pop_back();
        if (pc >= n || live[pc])
            continue;
        live[pc] = 1;
        uint16_t fl = info(c[pc].op).flags;
        if (fl & F_JUMP)
            work.push_back(static_cast<size_t>(c[pc].a));
        if (!(fl & F_TERM))
            work.push_back(pc + 1);
    }

    std::vector<int> remap(n + 1);
    int out = 0;
    for (size_t i = 0; i < n; i++) {
        remap[i] = out;
        if (live[i] && c[i].op != OP_NOP)
            out++;
    }
    remap[n] = out;

    std::vector<Insn> res;
    res.reserve(out);
    for (size_t i = 0; i < n; i++) {
        if (!live[i] || c[i].op == OP_NOP)
            continue;
        Insn in = c[i];
        if (info(in.op).flags & F_JUMP)
            in.a = remap[in.a];
        res.push_back(in);
    }
    c.swap(res);
}

} // namespace

void optimize(Program &p, Function &f)
{
    for (int round = 0; round < kMaxRounds; round++) {
        bool changed = fold_constants(p, f);
        changed |= thread_jumps(f) != 0;
        changed |= drop_jumps(f);
        compact(f);
        if (!changed)
            break;
    }
    fuse(f);
    compact(f);
}

} // namespace trl
