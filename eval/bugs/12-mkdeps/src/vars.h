#pragma once

#include <map>
#include <string>
#include <vector>

// Make-style variables. "=" defines a recursively expanded variable, ":="
// expands the value at definition time, "+=" appends, "?=" defines only if
// unset. References are $(NAME) or ${NAME}; "$$" is a literal dollar.
class VarTable {
public:
    void set(const std::string& name, const std::string& op, const std::string& value);
    bool defined(const std::string& name) const { return vars_.count(name) != 0; }

    // Expands references in text. `locals` (automatic variables such as @,
    // < and ^) are consulted before the table. Fails on runaway recursion.
    bool expand(const std::string& text, std::string& out, std::string& err,
                const std::map<std::string, std::string>* locals = nullptr) const;

private:
    struct Var {
        std::string value;
        bool recursive = true;
    };
    bool expandInto(const std::string& text, std::string& out, std::string& err,
                    const std::map<std::string, std::string>* locals, int depth) const;

    std::map<std::string, Var> vars_;
};

std::vector<std::string> splitWords(const std::string& text);
