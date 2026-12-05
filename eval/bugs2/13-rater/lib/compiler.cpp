#include "compiler.h"
#include "codegen.h"
#include "disasm.h"
#include "lexer.h"
#include "opt.h"
#include "parser.h"
#include "sema.h"
#include "verify.h"

namespace trl {

std::unique_ptr<Program> compile_rules(const std::string &source, const HostSpec &host,
                                       StrPool &pool, const CompileOptions &opts)
{
    Lexer lexer(source);
    Parser parser(lexer.run());
    Module m = parser.parse_module();
    check_module(m, host);

    auto prog = std::make_unique<Program>();
    generate(m, host, pool, *prog);

    for (size_t i = 0; i < prog->funcs.size(); i++) {
        Function &f = prog->funcs[i];
        if (opts.optimize)
            optimize(*prog, f);
        std::string err;
        if (!verify_function(*prog, f, &err)) {
            dump_function(*prog, static_cast<int>(i));
            throw CompileError(SrcLoc{}, "internal error: bad bytecode in function '" + f.name +
                                             "': " + err);
        }
    }
    return prog;
}

} // namespace trl
