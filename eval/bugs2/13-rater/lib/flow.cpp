#include "flow.h"

namespace trl {

namespace {

// Chains in generated code are short; the limit only guards against
// malformed input.
constexpr int kMaxHops = 16;

// What a single instruction does with a known bool on top of the stack.
enum class Step {
    Stop,       // something else happens here
    Goto,       // control moves to |next|, the value stays
    Drop,       // the value is popped, control continues at |next|
};

Step step(const std::vector<Insn> &c, int t, bool *v, int *next)
{
    const Insn &in = c[t];
    uint16_t fl = info(in.op).flags;
    switch (in.op) {
    case OP_NOP:
        *next = t + 1;
        return Step::Goto;
    case OP_JMP:
        *next = in.a;
        return Step::Goto;
    case OP_POP:
        *next = t + 1;
        return Step::Drop;
    case OP_NOT:
        // A negation that feeds a test: the test sees the negated value.
        if (t + 1 < static_cast<int>(c.size()) && (info(c[t + 1].op).flags & F_TEST)) {
            *v = !*v;
            *next = t + 1;
            return Step::Goto;
        }
        return Step::Stop;
    default:
        break;
    }
    if (!(fl & F_TEST))
        return Step::Stop;
    bool taken = *v == ((fl & F_ON_TRUE) != 0);
    if (!taken) {
        *next = t + 1;
        return Step::Drop;
    }
    *next = in.a;
    return (fl & F_KEEP) ? Step::Goto : Step::Drop;
}

} // namespace

KnownFlow follow_known(const std::vector<Insn> &c, int t, bool v)
{
    for (int hops = 0; hops < kMaxHops; hops++) {
        int next = t;
        switch (step(c, t, &v, &next)) {
        case Step::Stop:
            return KnownFlow{t, true};
        case Step::Goto:
            t = next;
            break;
        case Step::Drop:
            return KnownFlow{next, false};
        }
    }
    return KnownFlow{t, true};
}

int skip_jmps(const std::vector<Insn> &c, int t)
{
    for (int hops = 0; hops < kMaxHops && c[t].op == OP_JMP; hops++)
        t = c[t].a;
    return t;
}

} // namespace trl
