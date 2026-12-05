#include "vars.h"

#include <cctype>

namespace {

const int kMaxDepth = 32;

} // namespace

std::vector<std::string> splitWords(const std::string& text)
{
    std::vector<std::string> words;
    size_t i = 0;
    while (i < text.size()) {
        while (i < text.size() && std::isspace(static_cast<unsigned char>(text[i])))
            ++i;
        size_t j = i;
        while (j < text.size() && !std::isspace(static_cast<unsigned char>(text[j])))
            ++j;
        if (j > i)
            words.push_back(text.substr(i, j - i));
        i = j;
    }
    return words;
}

void VarTable::set(const std::string& name, const std::string& op, const std::string& value)
{
    std::string err;
    if (op == "?=") {
        if (defined(name))
            return;
        vars_[name] = Var{value, true};
    } else if (op == ":=") {
        std::string expanded;
        if (!expand(value, expanded, err))
            expanded = value;
        vars_[name] = Var{expanded, false};
    } else if (op == "+=") {
        auto it = vars_.find(name);
        if (it == vars_.end()) {
            vars_[name] = Var{value, true};
        } else if (it->second.recursive) {
            it->second.value += (it->second.value.empty() ? "" : " ") + value;
        } else {
            std::string expanded;
            if (!expand(value, expanded, err))
                expanded = value;
            it->second.value += (it->second.value.empty() ? "" : " ") + expanded;
        }
    } else {
        vars_[name] = Var{value, true};
    }
}

bool VarTable::expand(const std::string& text, std::string& out, std::string& err,
                      const std::map<std::string, std::string>* locals) const
{
    out.clear();
    return expandInto(text, out, err, locals, 0);
}

bool VarTable::expandInto(const std::string& text, std::string& out, std::string& err,
                          const std::map<std::string, std::string>* locals, int depth) const
{
    if (depth > kMaxDepth) {
        err = "variable expansion nested too deeply (recursive variable?)";
        return false;
    }
    for (size_t i = 0; i < text.size(); ++i) {
        char c = text[i];
        if (c != '$') {
            out.push_back(c);
            continue;
        }
        if (i + 1 >= text.size()) {
            out.push_back('$');
            break;
        }
        char n = text[i + 1];
        std::string name;
        if (n == '$') {
            out.push_back('$');
            ++i;
            continue;
        }
        if (n == '(' || n == '{') {
            char close = n == '(' ? ')' : '}';
            size_t end = text.find(close, i + 2);
            if (end == std::string::npos) {
                err = "unterminated variable reference";
                return false;
            }
            std::string inner;
            if (!expandInto(text.substr(i + 2, end - i - 2), inner, err, locals, depth + 1))
                return false;
            name = inner;
            i = end;
        } else {
            name = std::string(1, n);
            ++i;
        }

        if (locals) {
            auto l = locals->find(name);
            if (l != locals->end()) {
                out += l->second;
                continue;
            }
        }
        auto it = vars_.find(name);
        if (it == vars_.end())
            continue; // undefined variables expand to nothing
        if (it->second.recursive) {
            if (!expandInto(it->second.value, out, err, locals, depth + 1))
                return false;
        } else {
            out += it->second.value;
        }
    }
    return true;
}
