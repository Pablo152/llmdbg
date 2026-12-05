// parser.cpp - turns the token stream of a manifest into a Manifest.
#include "lexer.h"
#include "manifest.h"
#include "strutil.h"

#include <cerrno>
#include <cstdio>
#include <cstring>
#include <set>

namespace kiln {

namespace {

class Parser {
public:
    Parser(const std::string& text, const std::string& path) : lex_(text, path), path_(path)
    {
        m_.path = path;
    }

    Manifest run()
    {
        LogicalLine ll;
        while (lex_.next(ll)) {
            line_ = ll.line;
            statement(ll.tokens);
        }
        if (m_.project.empty())
            fail("manifest has no 'project' statement");
        return std::move(m_);
    }

private:
    [[noreturn]] void fail(const std::string& msg) const { throw ManifestError(path_, line_, msg); }

    void statement(const std::vector<Token>& t)
    {
        if (t[0].kind != TokenKind::Word)
            fail("expected a statement keyword");
        const std::string& kw = t[0].text;
        if (kw == "project")
            project(t);
        else if (kw == "version")
            version(t);
        else if (kw == "pool")
            pool(t);
        else if (kw == "rule")
            rule(t);
        else if (kw == "source")
            source(t);
        else if (kw == "build")
            build(t);
        else if (kw == "default")
            defaults(t);
        else
            fail("unknown statement '" + kw + "'");
    }

    const std::string& word(const std::vector<Token>& t, std::size_t i, const char* what) const
    {
        if (i >= t.size() || t[i].kind != TokenKind::Word)
            fail(std::string("expected ") + what);
        return t[i].text;
    }

    std::uint64_t number(const Token& a) const
    {
        std::uint64_t v;
        bool ok = starts_with(a.value, "0x") ? parse_hex64(a.value, v) : parse_u64(a.value, v);
        if (!ok)
            fail("'" + a.text + "' needs a number, got '" + a.value + "'");
        return v;
    }

    std::uint32_t number32(const Token& a) const
    {
        std::uint64_t v = number(a);
        if (v > UINT32_MAX)
            fail("'" + a.text + "' is out of range");
        return static_cast<std::uint32_t>(v);
    }

    void project(const std::vector<Token>& t)
    {
        if (!m_.project.empty())
            fail("duplicate 'project' statement");
        m_.project = word(t, 1, "a project name");
        if (t.size() != 2)
            fail("'project' takes one name");
    }

    void version(const std::vector<Token>& t)
    {
        std::uint64_t v;
        if (t.size() != 2 || t[1].kind != TokenKind::Word || !parse_u64(t[1].text, v) || v > 1000)
            fail("'version' takes a small number");
        m_.version = static_cast<std::uint32_t>(v);
    }

    void pool(const std::vector<Token>& t)
    {
        PoolDecl p;
        p.line = line_;
        p.name = word(t, 1, "a pool name");
        if (!pool_names_.insert(p.name).second)
            fail("duplicate pool '" + p.name + "'");
        for (std::size_t i = 2; i < t.size(); ++i) {
            if (t[i].kind != TokenKind::Assign)
                fail("expected key=value in pool");
            if (t[i].text == "depth")
                p.depth = number32(t[i]);
            else
                fail("unknown pool attribute '" + t[i].text + "'");
        }
        if (p.depth == 0)
            fail("pool depth must be at least 1");
        m_.pools.push_back(std::move(p));
    }

    void rule(const std::vector<Token>& t)
    {
        RuleDecl r;
        r.line = line_;
        r.name = word(t, 1, "a rule name");
        if (!rule_names_.insert(r.name).second)
            fail("duplicate rule '" + r.name + "'");
        for (std::size_t i = 2; i < t.size(); ++i) {
            if (t[i].kind != TokenKind::Assign)
                fail("expected key=value in rule");
            const std::string& k = t[i].text;
            if (k == "kind")
                r.kind = t[i].value;
            else if (k == "cost")
                r.cost = number32(t[i]);
            else if (k == "cmd")
                r.command = t[i].value;
            else if (k == "pool")
                r.pool = t[i].value;
            else if (k == "desc")
                r.description = t[i].value;
            else
                fail("unknown rule attribute '" + k + "'");
        }
        if (r.kind.empty())
            fail("rule '" + r.name + "' has no kind");
        m_.rules.push_back(std::move(r));
    }

    void source(const std::vector<Token>& t)
    {
        SourceDecl s;
        s.line = line_;
        s.path = word(t, 1, "a source path");
        bool have_size = false;
        for (std::size_t i = 2; i < t.size(); ++i) {
            if (t[i].kind != TokenKind::Assign)
                fail("expected key=value in source");
            if (t[i].text == "size") {
                s.size = number(t[i]);
                have_size = true;
            } else if (t[i].text == "seed") {
                s.seed = number(t[i]);
            } else {
                fail("unknown source attribute '" + t[i].text + "'");
            }
        }
        if (!have_size)
            fail("source '" + s.path + "' has no size");
        m_.sources.push_back(std::move(s));
    }

    void build(const std::vector<Token>& t)
    {
        BuildDecl b;
        b.line = line_;
        b.output = word(t, 1, "an output path");
        if (t.size() < 3 || t[2].kind != TokenKind::Colon)
            fail("expected ':' after the output of a build statement");
        b.rule = word(t, 3, "a rule name after ':'");
        enum { Explicit, Implicit, OrderOnly } part = Explicit;
        for (std::size_t i = 4; i < t.size(); ++i) {
            const Token& k = t[i];
            switch (k.kind) {
            case TokenKind::Pipe:
                if (part != Explicit)
                    fail("'|' must come before '||'");
                part = Implicit;
                break;
            case TokenKind::Pipe2:
                if (part == OrderOnly)
                    fail("duplicate '||'");
                part = OrderOnly;
                break;
            case TokenKind::Colon:
                fail("unexpected ':'");
            case TokenKind::Assign:
                if (k.text == "pool")
                    b.pool = k.value;
                else if (k.text == "cost")
                    b.cost = number32(k);
                else
                    b.vars.emplace_back(k.text, k.value);
                break;
            case TokenKind::Word:
                if (part == Explicit)
                    b.inputs.push_back(k.text);
                else if (part == Implicit)
                    b.implicit.push_back(k.text);
                else
                    b.order_only.push_back(k.text);
                break;
            }
        }
        m_.builds.push_back(std::move(b));
    }

    void defaults(const std::vector<Token>& t)
    {
        if (t.size() < 2)
            fail("'default' needs at least one target");
        for (std::size_t i = 1; i < t.size(); ++i)
            m_.defaults.push_back(word(t, i, "a target"));
    }

    Lexer lex_;
    std::string path_;
    Manifest m_;
    int line_ = 0;
    std::set<std::string> pool_names_;
    std::set<std::string> rule_names_;
};

} // namespace

Manifest parse_manifest(const std::string& text, const std::string& path)
{
    Parser p(text, path);
    return p.run();
}

Manifest load_manifest(const std::string& path)
{
    std::FILE* f = std::fopen(path.c_str(), "rb");
    if (!f)
        throw ManifestError(path, 0, std::strerror(errno));
    std::string text;
    char buf[65536];
    std::size_t n;
    while ((n = std::fread(buf, 1, sizeof buf, f)) > 0)
        text.append(buf, n);
    bool bad = std::ferror(f) != 0;
    std::fclose(f);
    if (bad)
        throw ManifestError(path, 0, "read error");
    return parse_manifest(text, path);
}

} // namespace kiln
