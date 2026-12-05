#include "parser.h"

#include "path.h"

#include <cctype>
#include <fstream>

namespace {

std::string trim(const std::string& s)
{
    size_t b = 0, e = s.size();
    while (b < e && std::isspace(static_cast<unsigned char>(s[b])))
        ++b;
    while (e > b && std::isspace(static_cast<unsigned char>(s[e - 1])))
        --e;
    return s.substr(b, e - b);
}

std::string stripComment(const std::string& s)
{
    for (size_t i = 0; i < s.size(); ++i) {
        if (s[i] == '\\' && i + 1 < s.size()) {
            ++i;
            continue;
        }
        if (s[i] == '#')
            return s.substr(0, i);
    }
    return s;
}

bool isName(const std::string& s)
{
    if (s.empty())
        return false;
    for (char c : s)
        if (!std::isalnum(static_cast<unsigned char>(c)) && c != '_' && c != '.')
            return false;
    return true;
}

// Splits "NAME op VALUE". Returns false if the line is not an assignment.
bool splitAssignment(const std::string& line, std::string& name, std::string& op,
                     std::string& value)
{
    size_t eq = line.find('=');
    if (eq == std::string::npos)
        return false;
    size_t colon = line.find(':');
    if (colon != std::string::npos && colon + 1 != eq)
        return false; // "a: b=c" is a rule
    size_t opStart = eq;
    if (eq > 0 && (line[eq - 1] == ':' || line[eq - 1] == '+' || line[eq - 1] == '?'))
        opStart = eq - 1;
    name = trim(line.substr(0, opStart));
    op = line.substr(opStart, eq + 1 - opStart);
    value = trim(line.substr(eq + 1));
    return isName(name);
}

bool startsWithWord(const std::string& line, const char* word, std::string& rest)
{
    size_t n = std::char_traits<char>::length(word);
    if (line.compare(0, n, word) != 0)
        return false;
    if (line.size() > n && !std::isspace(static_cast<unsigned char>(line[n])))
        return false;
    rest = trim(line.substr(n));
    return true;
}

} // namespace

bool Parser::readLines(const std::string& file, std::vector<Line>& lines, std::string& err)
{
    std::ifstream in(joinPath(root_, file));
    if (!in) {
        err = file + ": cannot open";
        return false;
    }
    std::string raw;
    int number = 0;
    Line cur;
    bool continuing = false;
    while (std::getline(in, raw)) {
        ++number;
        if (!raw.empty() && raw.back() == '\r')
            raw.pop_back();
        if (!continuing) {
            cur = Line();
            cur.number = number;
            cur.recipe = !raw.empty() && raw[0] == '\t';
        }
        bool more = !raw.empty() && raw.back() == '\\';
        if (more)
            raw.pop_back();
        cur.text += continuing ? trim(raw) : raw;
        if (more) {
            cur.text += ' ';
            continuing = true;
            continue;
        }
        continuing = false;
        lines.push_back(cur);
    }
    if (continuing)
        lines.push_back(cur);
    return true;
}

bool Parser::flushRule(std::string& err)
{
    if (!inRule_)
        return true;
    inRule_ = false;
    for (const std::string& t : ruleTargets_) {
        if (!graph_.addRule(t, ruleDir_, ruleDeps_, ruleRecipe_, ruleFile_, ruleLine_, err)) {
            err = ruleFile_ + ":" + std::to_string(ruleLine_) + ": " + err;
            return false;
        }
    }
    ruleTargets_.clear();
    ruleDeps_.clear();
    ruleRecipe_.clear();
    return true;
}

bool Parser::readFile(const std::string& file, const std::string& dir, std::string& err)
{
    if (active_.count(file)) {
        err = file + ": included recursively";
        return false;
    }
    std::vector<Line> lines;
    if (!readLines(file, lines, err))
        return false;
    active_.insert(file);
    ++filesRead_;

    auto fail = [&](int line, const std::string& msg) {
        err = file + ":" + std::to_string(line) + ": " + msg;
        active_.erase(file);
        return false;
    };

    for (const Line& ln : lines) {
        if (ln.recipe) {
            std::string body = trim(ln.text);
            if (body.empty() || body[0] == '#')
                continue;
            if (!inRule_)
                return fail(ln.number, "recipe line outside a rule");
            ruleRecipe_.push_back(body);
            continue;
        }

        std::string text = trim(stripComment(ln.text));
        if (text.empty())
            continue;
        if (!flushRule(err)) {
            active_.erase(file);
            return false;
        }

        std::string rest, name, op, value;
        if (startsWithWord(text, "include", rest)) {
            std::string expanded;
            if (!vars_.expand(rest, expanded, err))
                return fail(ln.number, err);
            for (const std::string& inc : splitWords(expanded)) {
                std::string path = canonicalPath(joinPath(dirName(file), inc));
                if (!readFile(path, dir, err)) {
                    active_.erase(file);
                    return false;
                }
            }
            continue;
        }
        if (startsWithWord(text, "subdir", rest)) {
            std::string expanded;
            if (!vars_.expand(rest, expanded, err))
                return fail(ln.number, err);
            for (const std::string& sub : splitWords(expanded)) {
                std::string subDir = canonicalPath(joinPath(dir, sub));
                if (!readFile(joinPath(subDir, "Buildfile"), subDir, err)) {
                    active_.erase(file);
                    return false;
                }
            }
            continue;
        }
        if (splitAssignment(text, name, op, value)) {
            vars_.set(name, op, value);
            continue;
        }

        size_t colon = text.find(':');
        if (colon == std::string::npos)
            return fail(ln.number, "missing separator");
        std::string left, right;
        if (!vars_.expand(text.substr(0, colon), left, err) ||
            !vars_.expand(text.substr(colon + 1), right, err))
            return fail(ln.number, err);

        std::vector<std::string> targets = splitWords(left);
        std::vector<std::string> deps = splitWords(right);
        if (targets.empty())
            return fail(ln.number, "rule without a target");

        if (targets.size() == 1 && targets[0] == ".PHONY") {
            for (const std::string& d : deps)
                graph_.markPhony(canonicalPath(joinPath(dir, d)));
            continue;
        }

        inRule_ = true;
        ruleDir_ = dir;
        ruleFile_ = file;
        ruleLine_ = ln.number;
        for (const std::string& t : targets)
            ruleTargets_.push_back(canonicalPath(joinPath(dir, t)));
        for (const std::string& d : deps)
            ruleDeps_.push_back(joinPath(dir, d));
    }

    bool ok = flushRule(err);
    active_.erase(file);
    return ok;
}
