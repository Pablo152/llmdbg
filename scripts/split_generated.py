#!/usr/bin/env python3
"""Cut Aeneas's merged translation of the core crates into one Lean module per crate.

Usage: scripts/split_generated.py <merged .lean file> <output directory> [<module prefix>]

`scripts/check.sh` runs Aeneas once over all gated core crates (one merged crate,
`ldb_core`) and gives the single file it writes to this script, which writes
`<output directory>/<Crate>.lean` (Lean module `<prefix>.<Crate>`, prefix `Generated` by
default) for every crate, `ldb_bytes` -> `LdbBytes.lean`, and `Std.lean` for the
declarations Aeneas makes for standard-library items (a trait impl of `core`). The merged
translation stays the only source: nothing here translates, it only moves text.

- Declarations. Aeneas starts every declaration with a doc comment naming the Rust item,
  `/-- [ldb_fmt::render::step]` or `/-- Trait implementation: [ldb_cfi::{impl ..}]`; a block
  is that comment and everything up to the next one (a `mutual` ... `end` group is one block,
  with the undocumented accessors Aeneas writes after it). The crate in the bracket owns the
  block (`core`, `alloc`, `std`: the `Std` module).
- Imports. A block refers to the declarations whose names occur in it (outside comments and
  strings; `a.b.c` resolves to its longest prefix that is a declared name). Each module
  imports the modules owning what its blocks refer to (`public import`, sorted). The script
  fails if the modules' imports form a cycle.
- Order. Each module holds its blocks in a canonical order that depends only on that
  crate's own blocks: a topological sort of their references to each other, ties broken by
  declaration name. Aeneas orders declarations across the whole merged crate, so adding a
  crate can reorder another crate's declarations in the merged file; it does not change the
  other crate's module. Lean rejects a use before a declaration, so a wrong order cannot pass.
- `@[discriminant T]` / `@[discriminant T [v, ..]]` on an inductive is replaced by what the
  attribute generates (`Aeneas/Data/Discriminant.lean`): `<type>.read_discriminant` and an
  instance of `Aeneas.Std.Discriminant`, here named `<type>.instDiscriminant`. The attribute
  leaves the instance unnamed, at the root namespace and numbered per environment
  (`instDiscriminantErrorIsize_2`), so two sibling modules can choose the same name and a
  module importing both fails.

Deterministic: the output depends only on the input text. Fails (exit 1, message on stderr)
on anything it does not recognise, rather than guess. Tests: scripts/test_split_generated.py.
"""
import heapq
import os
import re
import sys

STD_CRATES = ("core", "alloc", "std")
STD_MODULE = "Std"
SELF = "scripts/split_generated.py"

IDENT_PART = r"(?:[A-Za-z_][A-Za-z0-9_'!?]*|«[^»]*»)"
IDENT = re.compile(IDENT_PART + r"(?:\." + IDENT_PART + r")*")
# A declaration at column 0 (in text without comments and strings): attributes, modifiers,
# keyword and name, possibly on several lines (`@[rust_fun\n  "..."]\naxiom\n  name`).
DECL = re.compile(
    r"^(?:@\[(?:[^\[\]]|\[[^\[\]]*\])*\]\s*)*(?:(?:private|protected|noncomputable|partial|unsafe|nonrec)\s+)*"
    r"(def|theorem|lemma|abbrev|structure|inductive|class|instance|opaque|axiom|impl_def)\s+("
    + IDENT.pattern + r")", re.M)
DOC_PATH = re.compile(r"^/-- (?:[A-Za-z ]+: )?\[([A-Za-z_][A-Za-z0-9_]*)(?:::|\])")
DISCR = re.compile(r"^@\[discriminant ([a-z0-9]+)(?: \[([0-9, ]*)\])?\]\s*$")
SCALARS = ("u8", "u16", "u32", "u64", "u128", "usize",
           "i8", "i16", "i32", "i64", "i128", "isize")
INDUCTIVE = re.compile(r"^inductive (" + IDENT.pattern + r")((?:\s+\([^()]*\))*)\s+where\s*$")
BINDER = re.compile(r"\(([^():]+):([^()]+)\)")
CTOR = re.compile(r"^\| (" + IDENT_PART + r")")
# Commands that would change the meaning of the blocks after them (Aeneas writes none inside
# the namespace; if it starts to, cutting the file needs more than moving blocks).
TOP_COMMAND = re.compile(r"^(namespace|section|end|open|export|set_option|noncomputable section"
                         r"|universe|variable|attribute|local|scoped)\b")


class SplitError(Exception):
    pass


def camel(crate):
    return "".join(p[:1].upper() + p[1:] for p in crate.split("_"))


def code_only(text):
    """The text without comments and string literals (for finding references)."""
    text = re.sub(r"/-.*?-/", " ", text, flags=re.S)
    text = re.sub(r'"(?:[^"\\\n]|\\.)*"', " ", text)
    return re.sub(r"--[^\n]*", " ", text)


class Block:
    def __init__(self, lines):
        while lines and lines[-1].strip() == "":
            lines = lines[:-1]
        self.lines = lines
        self.text = "\n".join(lines)
        m = next((DOC_PATH.match(l) for l in lines if DOC_PATH.match(l)), None)
        if m is None:
            raise SplitError("no `/-- [crate::...]` doc comment in the block starting\n  "
                             + "\n  ".join(lines[:4]))
        self.crate = m.group(1)
        self.owner = STD_MODULE if self.crate in STD_CRATES else camel(self.crate)
        code = code_only(self.text)
        self.names = [m.group(2) for m in DECL.finditer(code)]
        if not self.names:
            raise SplitError("no declaration in the block starting\n  " + "\n  ".join(lines[:4]))
        self.name = self.names[0]
        self.tokens = sorted(set(IDENT.findall(code)))


def parse(text):
    """(header lines, namespace, blocks) of a file written by Aeneas."""
    lines = text.split("\n")
    ns_at = next((i for i, l in enumerate(lines) if re.match(r"^namespace \S+$", l)), None)
    if ns_at is None:
        raise SplitError("no `namespace` line")
    ns = lines[ns_at].split()[1]
    header, rest = lines[:ns_at], lines[ns_at + 1:]
    while rest and rest[-1].strip() == "":
        rest.pop()
    if not rest or rest[-1] != "end " + ns:
        raise SplitError("the file does not end with `end %s`" % ns)
    body = rest[:-1]
    if not any(l.startswith("public import ") for l in header):
        raise SplitError("no `public import` in the header (not a `module` file?)")
    if "module" not in header:
        raise SplitError("no `module` line in the header")
    blocks, cur, in_mutual = [], [], False
    for l in body:
        if l == "mutual" and not in_mutual:
            if cur:
                blocks.append(cur)
            cur, in_mutual = [l], True
            continue
        if in_mutual:
            cur.append(l)
            if l == "end":
                in_mutual = False
            continue
        if l.startswith("/--") and cur:
            blocks.append(cur)
            cur = []
        if not cur and l.strip() == "":
            continue
        if not cur and not l.startswith("/--"):
            raise SplitError("text outside a declaration block: " + l)
        if TOP_COMMAND.match(l):
            raise SplitError("unexpected command at the top level of the namespace: " + l)
        cur.append(l)
    if in_mutual:
        raise SplitError("`mutual` without `end`")
    if cur:
        blocks.append(cur)
    return header, ns, [Block(b) for b in blocks]


def expand_discriminants(block):
    """The block's lines with each `@[discriminant ..]` replaced by the definitions it
    generates, with the instance named. The new definitions go after the inductive (after
    `end` in a `mutual` group)."""
    lines, extra = [], []
    i = 0
    src = block.lines
    while i < len(src):
        l = src[i]
        if "discriminant" in l and l.startswith("@["):
            m = DISCR.match(l)
            if m is None or i + 1 >= len(src):
                raise SplitError("unrecognised discriminant attribute: " + l)
            ty = m.group(1)
            if ty not in SCALARS:
                raise SplitError("unknown discriminant type: " + l)
            ind = INDUCTIVE.match(src[i + 1])
            if ind is None:
                raise SplitError("`%s` is not followed by `inductive <name> (params) where`: %s"
                                 % (l, src[i + 1]))
            name, params = ind.group(1), ind.group(2).strip()
            binders, args = [], []
            if params:
                groups = BINDER.findall(params)
                if "".join("(%s:%s)" % g for g in groups).replace(" ", "") != params.replace(" ", ""):
                    raise SplitError("unrecognised parameters of " + name + ": " + params)
                for vs, t in groups:
                    binders.append("{%s : %s}" % (vs.strip(), t.strip()))
                    args += vs.split()
            # Constructors: `| C : ..` lines, each possibly continued on indented lines.
            ctors, j = [], i + 2
            while j < len(src) and (src[j].startswith("|")
                                    or (ctors and src[j][:1] in (" ", "\t") and src[j].strip())):
                if src[j].startswith("|"):
                    c = CTOR.match(src[j])
                    if c is None:
                        raise SplitError("unrecognised constructor of " + name + ": " + src[j])
                    ctors.append(c.group(1))
                j += 1
            if not ctors:
                raise SplitError("discriminant on " + name + ", which has no constructors")
            if m.group(2) is not None:
                values = [v.strip() for v in m.group(2).split(",")]
                if len(values) != len(ctors) or not all(v.isdigit() for v in values):
                    raise SplitError("discriminant values do not fit the constructors of " + name)
            else:
                values = [str(n) for n in range(len(ctors))]
            target = " ".join([name] + args)
            target_p = "(%s)" % target if args else target
            scalar = "Std." + ty[:1].upper() + ty[1:]
            b = " ".join(binders)
            gen = ["",
                   "def %s.read_discriminant%s (x : %s) : %s :=" % (name, " " + b if b else "", target_p, scalar),
                   "  match x with"]
            gen += ["  | .%s .. => %s#%s" % (c, v, ty) for c, v in zip(ctors, values)]
            gen += ["",
                    "instance %s.instDiscriminant%s : Aeneas.Std.Discriminant %s %s where"
                    % (name, " " + b if b else "", target_p, scalar),
                    "  read_discriminant := %s.read_discriminant" % name]
            lines += src[i + 1:j]
            if src[0] == "mutual":
                extra += gen
            else:
                lines += gen
            i = j
            continue
        lines.append(l)
        if l == "end" and src[0] == "mutual":
            lines += extra
            extra = []
        i += 1
    if extra:
        raise SplitError("internal: discriminant definitions not placed in " + block.name)
    return lines


def resolve(blocks):
    """deps[i]: indices of the other blocks that block i refers to."""
    by_name = {}
    for i, b in enumerate(blocks):
        for n in b.names:
            if n in by_name and by_name[n] != i:
                raise SplitError("declared twice: " + n)
            by_name[n] = i
    deps = []
    for i, b in enumerate(blocks):
        d = set()
        for tok in b.tokens:
            parts = tok.split(".")
            for k in range(len(parts), 0, -1):
                j = by_name.get(".".join(parts[:k]))
                if j is not None:
                    if j != i:
                        d.add(j)
                    break
        deps.append(d)
    return deps


def canonical_order(idx, blocks, deps):
    """Topological order of the blocks idx (references within idx), ties by name."""
    inside = set(idx)
    succ = {i: [] for i in idx}
    indeg = {i: 0 for i in idx}
    for i in idx:
        for j in deps[i]:
            if j in inside:
                succ[j].append(i)
                indeg[i] += 1
    heap = [(blocks[i].name, i) for i in idx if indeg[i] == 0]
    heapq.heapify(heap)
    res = []
    while heap:
        _, i = heapq.heappop(heap)
        res.append(i)
        for j in succ[i]:
            indeg[j] -= 1
            if indeg[j] == 0:
                heapq.heappush(heap, (blocks[j].name, j))
    if len(res) != len(idx):
        left = sorted(blocks[i].name for i in idx if indeg[i] > 0)
        raise SplitError("cyclic references among declarations: " + ", ".join(left[:10]))
    return res


def module_graph(blocks, deps):
    mods = sorted(set(b.owner for b in blocks))
    imports = {m: set() for m in mods}
    for i, b in enumerate(blocks):
        for j in deps[i]:
            if blocks[j].owner != b.owner:
                imports[b.owner].add(blocks[j].owner)
    state = {}

    def visit(m, stack):
        if state.get(m) == 1:
            raise SplitError("the crates' modules import each other: "
                             + " -> ".join(stack[stack.index(m):] + [m]))
        if state.get(m) == 2:
            return
        state[m] = 1
        for d in sorted(imports[m]):
            visit(d, stack + [m])
        state[m] = 2

    for m in mods:
        visit(m, [])
    return mods, imports


def split(text, prefix="Generated"):
    """{file name: contents} for the merged translation `text`."""
    header, ns, blocks = parse(text)
    deps = resolve(blocks)
    mods, imports = module_graph(blocks, deps)
    crates = {}
    for b in blocks:
        if b.owner != STD_MODULE and crates.setdefault(b.owner, b.crate) != b.crate:
            raise SplitError("crates %s and %s would share the module %s"
                             % (crates[b.owner], b.crate, b.owner))
    last_import = max(i for i, l in enumerate(header) if l.startswith("public import "))
    title = next((i for i, l in enumerate(header) if l.startswith("-- [")), None)
    out = {}
    emitted = []
    for m in mods:
        what = ("crate " + crates[m]) if m != STD_MODULE else \
            "standard-library items (%s)" % ", ".join(STD_CRATES)
        note = "-- %s: cut from the merged translation by %s; do not edit" % (what, SELF)
        h = list(header)
        h = h[:last_import + 1] + ["public import %s.%s" % (prefix, d) for d in sorted(imports[m])] \
            + h[last_import + 1:]
        h.insert(title + 1 if title is not None else 0, note)
        idx = canonical_order([i for i, b in enumerate(blocks) if b.owner == m], blocks, deps)
        body = []
        for i in idx:
            emitted.append(blocks[i].text)
            body += expand_discriminants(blocks[i]) + [""]
        out[m + ".lean"] = "\n".join(h + ["namespace " + ns, ""] + body + ["end " + ns, ""])
    if sorted(emitted) != sorted(b.text for b in blocks):
        raise SplitError("internal: the modules do not hold every block exactly once")
    return out


def main(argv):
    if len(argv) not in (2, 3):
        sys.stderr.write("usage: %s <merged .lean file> <output directory> [<module prefix>]\n"
                         % SELF)
        return 2
    src, dest = argv[0], argv[1]
    prefix = argv[2] if len(argv) == 3 else "Generated"
    with open(src, encoding="utf-8") as f:
        text = f.read()
    try:
        files = split(text, prefix)
    except SplitError as e:
        sys.stderr.write("split_generated: %s: %s\n" % (src, e))
        return 1
    os.makedirs(dest, exist_ok=True)
    for name in sorted(files):
        with open(os.path.join(dest, name), "w", encoding="utf-8", newline="\n") as f:
            f.write(files[name])
        deps = [l.split()[-1].split(".")[-1] for l in files[name].split("\n")
                if l.startswith("public import %s." % prefix)]
        print("  %-14s %6d lines  imports %s" % (name, files[name].count("\n"),
                                                 " ".join(deps) or "-"))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
