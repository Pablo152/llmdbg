// Syntax tree of a tariff rule file.  The parser builds it, the semantic
// pass annotates it with types and storage, and the code generator walks it.
#pragma once

#include "diag.h"
#include "lexer.h"
#include "types.h"

#include <memory>
#include <string>
#include <vector>

namespace trl {

enum class ExprKind {
    IntLit, MoneyLit, DurationLit, TimeLit, StringLit, BoolLit,
    Name,       // local variable, parameter or const
    Field,      // call.number, cust.plan, ...
    Call,       // user function or host builtin
    Neg,        // -x
    Not,        // not x
    Binary,     // arithmetic and comparison
    And,
    Or,
};

// What a Name or Call refers to, filled in by Sema.
enum class RefKind { None, Local, Const, Function, Builtin, Field };

struct Expr {
    ExprKind kind;
    SrcLoc loc;
    Type type = Type::Error;

    int64_t value = 0;     // literals
    std::string name;      // Name, Field, Call, StringLit text
    Tok op = Tok::End;     // Binary operator

    std::unique_ptr<Expr> lhs;   // operand of Neg/Not; left operand
    std::unique_ptr<Expr> rhs;   // right operand
    std::vector<std::unique_ptr<Expr>> args;

    RefKind ref = RefKind::None;
    int index = -1;        // local slot, const, function, builtin or field index

    Expr(ExprKind k, SrcLoc l) : kind(k), loc(l) {}
};

using ExprPtr = std::unique_ptr<Expr>;

enum class StmtKind { Let, Var, Assign, If, Return, ExprStmt };

struct Stmt {
    StmtKind kind;
    SrcLoc loc;
    std::string name;            // Let, Var, Assign
    bool has_type = false;       // Let, Var: explicit type annotation
    Type decl_type = Type::Error;
    ExprPtr expr;                // initializer, value, condition, return value
    std::vector<std::unique_ptr<Stmt>> then_body;
    std::vector<std::unique_ptr<Stmt>> else_body;
    bool has_else = false;
    int slot = -1;               // Let, Var, Assign: local slot

    Stmt(StmtKind k, SrcLoc l) : kind(k), loc(l) {}
};

using StmtPtr = std::unique_ptr<Stmt>;
using Block = std::vector<StmtPtr>;

struct Param {
    std::string name;
    Type type;
};

struct FnDecl {
    std::string name;
    SrcLoc loc;
    std::vector<Param> params;
    Type ret = Type::Void;
    Block body;
    int nlocals = 0;
    std::vector<std::string> local_names;
};

struct ConstDecl {
    std::string name;
    SrcLoc loc;
    bool has_type = false;
    Type decl_type = Type::Error;
    ExprPtr expr;
};

struct HolidayDecl {
    int64_t day;
    std::string name;
    SrcLoc loc;
};

struct CapDecl {
    std::string plan;
    std::string bucket;
    int64_t amount;
    SrcLoc loc;
};

struct Module {
    std::string tariff;
    std::vector<ConstDecl> consts;
    std::vector<HolidayDecl> holidays;
    std::vector<CapDecl> caps;
    std::vector<FnDecl> fns;
};

} // namespace trl
