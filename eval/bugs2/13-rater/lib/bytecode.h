// Compiled form of a tariff: constants, functions of stack bytecode, and the
// declarative parts (holidays, caps) the host applies itself.
#pragma once

#include "opcodes.h"
#include "strpool.h"
#include "types.h"

#include <cstdint>
#include <string>
#include <vector>

namespace trl {

struct Insn {
    uint8_t op = OP_NOP;
    int32_t a = 0;
    int32_t b = 0;
    int32_t line = 0;    // rules file line, for diagnostics
};

struct Function {
    std::string name;
    int nparams = 0;
    int nlocals = 0;     // including the parameters
    Type ret = Type::Void;
    std::vector<Type> param_types;
    std::vector<std::string> local_names;
    std::vector<Insn> code;
    int max_stack = 0;   // set by the verifier
};

struct Constant {
    int64_t value;
    Type type;
};

struct Holiday {
    int64_t day;         // caltime day number
    std::string name;
};

struct Cap {
    std::string plan;
    std::string bucket;
    int64_t amount;      // money
};

// What the host offers to rule code.  The index of an entry is the operand
// of OP_BUILTIN / OP_FIELD.
struct BuiltinSpec {
    std::string name;
    Type ret;
    std::vector<Type> params;
};

struct FieldSpec {
    std::string name;    // "call.number"
    Type type;
};

struct HostSpec {
    std::vector<BuiltinSpec> builtins;
    std::vector<FieldSpec> fields;
};

struct Program {
    std::string tariff;
    const StrPool *strings = nullptr;
    std::vector<Constant> consts;
    std::vector<Function> funcs;
    std::vector<BuiltinSpec> builtins;
    std::vector<FieldSpec> fields;
    std::vector<Holiday> holidays;
    std::vector<Cap> caps;

    int find_function(const std::string &name) const;
};

} // namespace trl
