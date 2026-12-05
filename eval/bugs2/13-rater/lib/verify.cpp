#include "verify.h"

#include <algorithm>

namespace trl {

namespace {

std::string at(int pc, const std::string &msg)
{
    return "pc " + std::to_string(pc) + ": " + msg;
}

} // namespace

bool verify_function(const Program &p, Function &f, std::string *err)
{
    const std::vector<Insn> &c = f.code;
    int n = static_cast<int>(c.size());
    if (n == 0) {
        *err = "function has no code";
        return false;
    }
    if (f.nlocals < f.nparams) {
        *err = "fewer locals than parameters";
        return false;
    }

    std::vector<int> depth(n, -1);
    std::vector<int> work;
    int max_depth = 0;

    auto flow = [&](int from, int to, int d) {
        if (to < 0 || to >= n) {
            *err = at(from, to == n ? "control runs off the end of the function"
                                    : "jump target " + std::to_string(to) + " out of range");
            return false;
        }
        if (depth[to] < 0) {
            depth[to] = d;
            work.push_back(to);
            return true;
        }
        if (depth[to] != d) {
            *err = at(from, "reaches pc " + std::to_string(to) + " with stack depth " +
                                std::to_string(d) + ", expected " + std::to_string(depth[to]));
            return false;
        }
        return true;
    };

    depth[0] = 0;
    work.push_back(0);
    while (!work.empty()) {
        int pc = work.back();
        work.pop_back();
        const Insn &in = c[pc];
        if (in.op >= OP__COUNT) {
            *err = at(pc, "bad opcode " + std::to_string(in.op));
            return false;
        }
        const OpInfo &oi = info(in.op);
        int d = depth[pc];
        int pops = oi.pops;
        int pushes = oi.pushes;

        switch (in.op) {
        case OP_CONST:
            if (in.a < 0 || in.a >= static_cast<int>(p.consts.size())) {
                *err = at(pc, "constant index out of range");
                return false;
            }
            break;
        case OP_LOAD:
        case OP_STORE:
        case OP_LOAD_EQK:
            if (in.a < 0 || in.a >= f.nlocals) {
                *err = at(pc, "local slot out of range");
                return false;
            }
            if (in.op == OP_LOAD_EQK && (in.b < 0 || in.b >= static_cast<int>(p.consts.size()))) {
                *err = at(pc, "constant index out of range");
                return false;
            }
            break;
        case OP_FIELD:
        case OP_FIELD_EQK:
            if (in.a < 0 || in.a >= static_cast<int>(p.fields.size())) {
                *err = at(pc, "field index out of range");
                return false;
            }
            if (in.op == OP_FIELD_EQK && (in.b < 0 || in.b >= static_cast<int>(p.consts.size()))) {
                *err = at(pc, "constant index out of range");
                return false;
            }
            break;
        case OP_CALL:
            if (in.a < 0 || in.a >= static_cast<int>(p.funcs.size()) ||
                in.b != p.funcs[in.a].nparams) {
                *err = at(pc, "bad call");
                return false;
            }
            pops = in.b;
            break;
        case OP_BUILTIN:
            if (in.a < 0 || in.a >= static_cast<int>(p.builtins.size()) ||
                in.b != static_cast<int>(p.builtins[in.a].params.size())) {
                *err = at(pc, "bad builtin call");
                return false;
            }
            pops = in.b;
            pushes = p.builtins[in.a].ret == Type::Void ? 0 : 1;
            break;
        case OP_RET:
            if (d != 1) {
                *err = at(pc, "return with stack depth " + std::to_string(d));
                return false;
            }
            break;
        default:
            break;
        }

        if (d < pops) {
            *err = at(pc, std::string(oi.name) + " needs " + std::to_string(pops) +
                              " value(s), stack has " + std::to_string(d));
            return false;
        }
        int after = d - pops + pushes;
        max_depth = std::max(max_depth, std::max(d, after));

        if (oi.flags & F_JUMP) {
            int jd = (oi.flags & F_KEEP) ? d : after;
            if (!flow(pc, in.a, jd))
                return false;
        }
        if (!(oi.flags & F_TERM) && !flow(pc, pc + 1, after))
            return false;
    }
    f.max_stack = max_depth;
    return true;
}

} // namespace trl
