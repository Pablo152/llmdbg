# gdb batch script for the ldb-expr end-to-end test (tests/e2e.rs).
#
# Runs the program to every call of `marker`, and for the two frames above
# it (the tested function and its caller) writes: pc, CFA ("frame at" in
# `info frame`), function name and the DWARF registers 0-32 (x86-64
# numbering; xmm registers as their low 64 bits). For the tested function
# it writes every argument and local gdb can see: name, size, address if in
# memory, and the value's bytes (or "opt" / "err"). It also dumps the stack
# from below frame 0 to above frame 2. Output goes to $LDB_EXPR_OUT.

import os
import re

import gdb

DWARF_REGS = ["rax", "rdx", "rcx", "rbx", "rsi", "rdi", "rbp", "rsp"] + ["r%d" % i for i in range(8, 16)] + ["rip"] + [
    "xmm%d" % i for i in range(16)
]

out = open(os.environ["LDB_EXPR_OUT"], "w")


def cfa_of(frame):
    frame.select()
    text = gdb.execute("info frame", to_string=True)
    m = re.search(r"frame at (0x[0-9a-f]+)", text)
    return int(m.group(1), 16)


def reg(frame, n):
    name = DWARF_REGS[n]
    try:
        v = frame.read_register(name)
        if v.is_optimized_out:
            return None
        if name.startswith("xmm"):
            v = v["v2_int64"][0]
        return int(v) & 0xFFFFFFFFFFFFFFFF
    except gdb.error:
        return None


def write_frame(idx, frame):
    out.write("frame %d %x %x %s\n" % (idx, frame.pc(), cfa_of(frame), frame.name()))
    regs = []
    for n in range(len(DWARF_REGS)):
        v = reg(frame, n)
        regs.append("-" if v is None else "%x" % v)
    out.write("regs %s\n" % " ".join(regs))


def write_vars(frame):
    block = frame.block()
    seen = set()
    while block is not None:
        for sym in block:
            if not (sym.is_argument or sym.is_variable) or sym.name in seen:
                continue
            seen.add(sym.name)
            try:
                v = sym.value(frame)
                size = v.type.sizeof
                addr = "-" if v.address is None else "%x" % int(v.address)
                if v.is_optimized_out:
                    data = "opt"
                else:
                    data = bytes(v.bytes).hex()
            except Exception as e:
                size, addr, data = 0, "-", "err"
            out.write("var %s %d %s %s\n" % (sym.name, size, addr, data))
        if block.function is not None:
            break
        block = block.superblock


gdb.execute("set pagination off")
gdb.execute("set confirm off")
try:
    gdb.execute("set debuginfod enabled off")
except gdb.error:
    pass
gdb.execute("break marker")
gdb.execute("run")
main = int(gdb.parse_and_eval("(unsigned long)&main"))
out.write("main %x\n" % main)
while gdb.selected_inferior().pid != 0 and gdb.selected_inferior().threads():
    f0 = gdb.selected_frame()
    f1 = f0.older()
    f2 = f1.older()
    out.write("hit %d\n" % int(f0.read_var("id")))
    write_frame(1, f1)
    write_frame(2, f2)
    write_vars(f1)
    lo = reg(f0, 7) - 512
    hi = cfa_of(f2) + 512
    mem = gdb.selected_inferior().read_memory(lo, hi - lo)
    out.write("mem %x %s\n" % (lo, bytes(mem).hex()))
    out.write("end\n")
    gdb.execute("continue")
out.write("done\n")
out.close()
