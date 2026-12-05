# gdb side of the ldb-scope oracle (run as `gdb -batch -nx -x oracle.py BIN`).
# Reads requests from $LDB_REQ, writes plain-text answers to $LDB_OUT.
#
# Static mode ($LDB_MODE=static):
#   pc ADDR        -> the block chain at ADDR: "PC ADDR", then one
#                     "B kind start end function | A:name L:name ..." line per
#                     block from the innermost (kind F function, I inlined
#                     function, B lexical block), then "ENDPC"
#   line FILE N    -> "LINE FILE N ok|none ADDR:LINE..." (all locations of
#                     `break FILE:N`, with the line gdb chose)
#   func NAME      -> "FUNC NAME ok|none ADDR:LINE..." (all locations of
#                     `break NAME`)
# Live mode ($LDB_MODE=live): `break` on every requested `line FILE N` and
# `func NAME`, run, and at every stop (each location reported once) dump
# every frame: "STOP pc", "FRAME i I|N pc function", "SYM i A|L name 0|1|2"
# (1 optimized out, 2 error reading it), "ENDSTOP".
import gdb
import os

out = open(os.environ["LDB_OUT"], "w")
mode = os.environ.get("LDB_MODE", "static")
gdb.execute("set pagination off")
gdb.execute("set confirm off")
gdb.execute("set breakpoint pending off")
gdb.execute("set print thread-events off")
gdb.execute("set startup-with-shell off")


def keep(sym):
    return sym.is_argument or sym.is_variable or sym.is_constant


def tag(sym):
    return "A" if sym.is_argument else "L"


def block_kind(b):
    """F function, I inlined function, B lexical block. A function block
    inside another function's block is inlined if it lies within that
    function's extent; otherwise it is a nested function (gdb nests the
    blocks of C nested functions and GCC's C++ lambdas in their parent)."""
    if b.function is None:
        return "B"
    s = b.superblock
    while s is not None and not s.is_static and not s.is_global:
        if s.function is not None:
            if b.start >= s.start and b.end <= s.end:
                return "I"
            return "F"
        s = s.superblock
    return "F"


def dump_pc(pc):
    """The block chain at pc, up to the first (out-of-line) function."""
    out.write("PC %#x\n" % pc)
    try:
        b = gdb.block_for_pc(pc)
    except RuntimeError:
        b = None
    while b is not None and not b.is_static and not b.is_global:
        names = sorted("%s:%s" % (tag(s), s.name) for s in b if keep(s))
        fn = b.function.name if b.function is not None else "-"
        k = block_kind(b)
        out.write("B %s %#x %#x %s | %s\n" % (k, b.start, b.end, fn.replace(" ", "_"), " ".join(names)))
        if k == "F":
            break
        b = b.superblock
    out.write("ENDPC\n")


def locations(spec):
    try:
        bp = gdb.Breakpoint(spec, internal=True)
    except gdb.error:
        return None
    addrs = {}
    for loc in bp.locations:
        if loc.address is None:
            continue
        line = loc.source[1] if loc.source is not None else 0
        addrs[loc.address] = line
    bp.delete()
    return sorted(addrs.items())


def answer(kind, key, addrs):
    if addrs is None:
        out.write("%s %s none\n" % (kind, key))
    else:
        out.write("%s %s ok %s\n" % (kind, key, " ".join("%#x:%d" % a for a in addrs)))


def dump_frames():
    f = gdb.newest_frame()
    out.write("STOP %#x\n" % f.pc())
    i = 0
    while f is not None and i < 32:
        typ = "I" if f.type() == gdb.INLINE_FRAME else "N"
        fn = f.function().name if f.function() is not None else "-"
        out.write("FRAME %d %s %#x %s\n" % (i, typ, f.pc(), fn.replace(" ", "_")))
        try:
            b = f.block()
        except RuntimeError:
            b = None
        while b is not None and not b.is_static and not b.is_global:
            for s in b:
                if not keep(s):
                    continue
                try:
                    v = s.value(f)
                    v.fetch_lazy()
                    oo = 1 if v.is_optimized_out else 0
                except gdb.error:
                    oo = 2
                out.write("SYM %d %s %s %d\n" % (i, tag(s), s.name, oo))
            if b.function is not None:
                break
            b = b.superblock
        f = f.older()
        i += 1
    out.write("ENDSTOP\n")


reqs = [l.split() for l in open(os.environ["LDB_REQ"]) if l.strip()]
if mode == "static":
    for r in reqs:
        if r[0] == "pc":
            dump_pc(int(r[1], 16))
        elif r[0] == "line":
            answer("LINE", "%s %s" % (r[1], r[2]), locations("%s:%s" % (r[1], r[2])))
        elif r[0] == "func":
            answer("FUNC", r[1], locations(r[1]))
else:
    for r in reqs:
        spec = "%s:%s" % (r[1], r[2]) if r[0] == "line" else r[1]
        try:
            gdb.Breakpoint(spec)
        except gdb.error:
            pass
    seen = set()
    try:
        gdb.execute("run", to_string=True)
        turns = 0
        while gdb.selected_inferior().pid != 0 and turns < 2000:
            turns += 1
            pc = gdb.newest_frame().pc()
            if pc not in seen:
                seen.add(pc)
                dump_frames()
            for bp in gdb.breakpoints():
                for loc in bp.locations:
                    if loc.address == pc:
                        loc.enabled = False
            gdb.execute("continue", to_string=True)
    except gdb.error as e:
        out.write("ERROR %s\n" % str(e).replace("\n", " "))
out.write("DONE\n")
out.close()
