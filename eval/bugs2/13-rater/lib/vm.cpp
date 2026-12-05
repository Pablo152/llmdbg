#include "vm.h"

#include <algorithm>

namespace trl {

namespace {
constexpr size_t kMaxFrames = 64;
}

VM::VM(const Program &p) : p_(p)
{
    int frame = 0;
    for (const Function &f : p.funcs)
        frame = std::max(frame, f.nlocals + f.max_stack);
    stack_.assign(static_cast<size_t>(frame + 1) * (kMaxFrames + 1), 0);
    frames_.reserve(kMaxFrames);
}

void VM::fail(const Frame &fr, const std::string &msg) const
{
    const Function &f = p_.funcs[fr.fn];
    int pc = fr.pc > 0 ? fr.pc - 1 : 0;
    int line = pc < static_cast<int>(f.code.size()) ? f.code[pc].line : 0;
    throw RuntimeError(f.name, line, msg);
}

int64_t VM::call(int fn, const int64_t *args, int nargs, Host &host)
{
    const Function *f = &p_.funcs[fn];
    Frame fr{fn, 0, 0};
    if (nargs != f->nparams)
        fail(fr, "wrong number of arguments");
    frames_.clear();

    int64_t *s = stack_.data();
    for (int i = 0; i < nargs; i++)
        s[i] = args[i];
    for (int i = nargs; i < f->nlocals; i++)
        s[i] = 0;
    int sp = f->nlocals;
    const Insn *code = f->code.data();

    for (;;) {
        const Insn &in = code[fr.pc++];
        executed_++;
        switch (in.op) {
        case OP_NOP:
            break;
        case OP_CONST:
            s[sp++] = p_.consts[in.a].value;
            break;
        case OP_TRUE:
            s[sp++] = 1;
            break;
        case OP_FALSE:
            s[sp++] = 0;
            break;
        case OP_LOAD:
            s[sp++] = s[fr.base + in.a];
            break;
        case OP_STORE:
            s[fr.base + in.a] = s[--sp];
            break;
        case OP_FIELD:
            s[sp++] = host.field(in.a);
            break;
        case OP_POP:
            sp--;
            break;
        case OP_DUP:
            s[sp] = s[sp - 1];
            sp++;
            break;
        case OP_ADD:
            sp--;
            s[sp - 1] += s[sp];
            break;
        case OP_SUB:
            sp--;
            s[sp - 1] -= s[sp];
            break;
        case OP_MUL:
            sp--;
            s[sp - 1] *= s[sp];
            break;
        case OP_DIV:
            sp--;
            if (s[sp] == 0)
                fail(fr, "division by zero");
            s[sp - 1] /= s[sp];
            break;
        case OP_NEG:
            s[sp - 1] = -s[sp - 1];
            break;
        case OP_EQ:
            sp--;
            s[sp - 1] = s[sp - 1] == s[sp];
            break;
        case OP_NE:
            sp--;
            s[sp - 1] = s[sp - 1] != s[sp];
            break;
        case OP_LT:
            sp--;
            s[sp - 1] = s[sp - 1] < s[sp];
            break;
        case OP_LE:
            sp--;
            s[sp - 1] = s[sp - 1] <= s[sp];
            break;
        case OP_GT:
            sp--;
            s[sp - 1] = s[sp - 1] > s[sp];
            break;
        case OP_GE:
            sp--;
            s[sp - 1] = s[sp - 1] >= s[sp];
            break;
        case OP_NOT:
            s[sp - 1] = !s[sp - 1];
            break;
        case OP_JMP:
            fr.pc = in.a;
            break;
        case OP_JF:
            if (!s[--sp])
                fr.pc = in.a;
            break;
        case OP_JT:
            if (s[--sp])
                fr.pc = in.a;
            break;
        case OP_JFK:
            if (!s[sp - 1])
                fr.pc = in.a;
            else
                sp--;
            break;
        case OP_JTK:
            if (s[sp - 1])
                fr.pc = in.a;
            else
                sp--;
            break;
        case OP_JEQ:
            sp -= 2;
            if (s[sp] == s[sp + 1])
                fr.pc = in.a;
            break;
        case OP_JNE:
            sp -= 2;
            if (s[sp] != s[sp + 1])
                fr.pc = in.a;
            break;
        case OP_JLT:
            sp -= 2;
            if (s[sp] < s[sp + 1])
                fr.pc = in.a;
            break;
        case OP_JLE:
            sp -= 2;
            if (s[sp] <= s[sp + 1])
                fr.pc = in.a;
            break;
        case OP_JGT:
            sp -= 2;
            if (s[sp] > s[sp + 1])
                fr.pc = in.a;
            break;
        case OP_JGE:
            sp -= 2;
            if (s[sp] >= s[sp + 1])
                fr.pc = in.a;
            break;
        case OP_LOAD_EQK:
            s[sp++] = s[fr.base + in.a] == p_.consts[in.b].value;
            break;
        case OP_FIELD_EQK:
            s[sp++] = host.field(in.a) == p_.consts[in.b].value;
            break;
        case OP_CALL: {
            const Function &callee = p_.funcs[in.a];
            if (frames_.size() >= kMaxFrames)
                fail(fr, "calls nested too deeply in " + callee.name);
            int base = sp - in.b;
            if (static_cast<size_t>(base + callee.nlocals + callee.max_stack) > stack_.size())
                fail(fr, "VM stack exhausted");
            for (int i = base + in.b; i < base + callee.nlocals; i++)
                s[i] = 0;
            frames_.push_back(fr);
            fr = Frame{in.a, 0, base};
            sp = base + callee.nlocals;
            f = &callee;
            code = f->code.data();
            break;
        }
        case OP_BUILTIN: {
            sp -= in.b;
            int64_t r = host.builtin(in.a, s + sp, in.b);
            if (p_.builtins[in.a].ret != Type::Void)
                s[sp++] = r;
            break;
        }
        case OP_RET: {
            int64_t r = s[sp - 1];
            if (frames_.empty())
                return r;
            sp = fr.base;
            fr = frames_.back();
            frames_.pop_back();
            f = &p_.funcs[fr.fn];
            code = f->code.data();
            s[sp++] = r;
            break;
        }
        default:
            fail(fr, "bad opcode " + std::to_string(in.op));
        }
    }
}

} // namespace trl
