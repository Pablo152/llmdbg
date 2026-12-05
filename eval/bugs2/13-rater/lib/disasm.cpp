#include "disasm.h"

#include <cstdio>

namespace trl {

namespace {

std::string local_name(const Function &f, int slot)
{
    if (slot >= 0 && slot < static_cast<int>(f.local_names.size()))
        return f.local_names[slot];
    return "?";
}

std::string constant_text(const Program &p, int k)
{
    if (k < 0 || k >= static_cast<int>(p.consts.size()))
        return "#" + std::to_string(k) + " ?";
    const Constant &c = p.consts[k];
    return "#" + std::to_string(k) + " " + format_value(c.type, c.value, p.strings);
}

std::string field_name(const Program &p, int i)
{
    if (i >= 0 && i < static_cast<int>(p.fields.size()))
        return p.fields[i].name;
    return "?";
}

std::string operands(const Program &p, const Function &f, const Insn &in)
{
    const OpInfo &oi = info(in.op);
    if (oi.flags & F_JUMP)
        return "-> " + std::to_string(in.a);
    switch (in.op) {
    case OP_CONST:
        return constant_text(p, in.a);
    case OP_LOAD:
    case OP_STORE:
        return std::to_string(in.a) + " (" + local_name(f, in.a) + ")";
    case OP_FIELD:
        return field_name(p, in.a);
    case OP_LOAD_EQK:
        return std::to_string(in.a) + " (" + local_name(f, in.a) + "), " + constant_text(p, in.b);
    case OP_FIELD_EQK:
        return field_name(p, in.a) + ", " + constant_text(p, in.b);
    case OP_CALL:
        if (in.a >= 0 && in.a < static_cast<int>(p.funcs.size()))
            return p.funcs[in.a].name + "/" + std::to_string(in.b);
        return "?/" + std::to_string(in.b);
    case OP_BUILTIN:
        if (in.a >= 0 && in.a < static_cast<int>(p.builtins.size()))
            return p.builtins[in.a].name + "/" + std::to_string(in.b);
        return "?/" + std::to_string(in.b);
    default:
        return "";
    }
}

} // namespace

std::string disassemble(const Program &p, int fn)
{
    const Function &f = p.funcs[fn];
    std::string out = "fn " + f.name + " (params " + std::to_string(f.nparams) + ", locals " +
                      std::to_string(f.nlocals) + ", stack " + std::to_string(f.max_stack) + ")\n";
    char buf[256];
    for (size_t pc = 0; pc < f.code.size(); pc++) {
        const Insn &in = f.code[pc];
        const char *name = in.op < OP__COUNT ? info(in.op).name : "???";
        std::snprintf(buf, sizeof buf, "%5zu  %-10s %-34s ; line %d\n", pc, name,
                      operands(p, f, in).c_str(), in.line);
        out += buf;
    }
    return out;
}

void dump_function(const Program &p, int fn)
{
    if (fn >= 0) {
        std::fputs(disassemble(p, fn).c_str(), stderr);
        return;
    }
    for (size_t i = 0; i < p.funcs.size(); i++)
        std::fputs(disassemble(p, static_cast<int>(i)).c_str(), stderr);
}

} // namespace trl
