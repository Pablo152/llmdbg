# gdb batch script for the ldb-unwind end-to-end test (tests/e2e.rs).
# (The approach is that of ldb-expr's tests/data/gdbdump.py.)
#
# Runs the program to its breakpoints (every call of bp_here, the first
# instruction of `pressure`, libc's `write`, the PLT stub of `write`), and at
# each stop writes: the module map (/proc/pid/maps), every frame of gdb's
# backtrace (level, pc, CFA from "frame at" in `info frame`, frame type,
# name, and DWARF registers 0-16, "-" where gdb has no value), why the
# backtrace ends, and the stack memory from below frame 0's sp to the end of
# its mapping. Output goes to $LDB_UNWIND_OUT.

import os
import re

import gdb

DWARF_REGS = ["rax", "rdx", "rcx", "rbx", "rsi", "rdi", "rbp", "rsp"] + ["r%d" % i for i in range(8, 16)] + ["rip"]

out = open(os.environ["LDB_UNWIND_OUT"], "w")


def cfa_of(frame):
    frame.select()
    text = gdb.execute("info frame", to_string=True)
    m = re.search(r"frame at (0x[0-9a-f]+)", text)
    return int(m.group(1), 16) if m else 0


def reg(frame, name):
    try:
        v = frame.read_register(name)
        if v.is_optimized_out:
            return None
        return int(v) & 0xFFFFFFFFFFFFFFFF
    except gdb.error:
        return None


def dump():
    pid = gdb.selected_inferior().pid
    out.write("stop\n")
    with open("/proc/%d/maps" % pid) as f:
        for line in f:
            out.write("map %s\n" % " ".join(line.split()))
    frame = gdb.newest_frame()
    level = 0
    last = None
    while frame is not None and level < 400:
        name = frame.name() or "?"
        out.write("frame %d %x %x %d %s\n" % (level, frame.pc(), cfa_of(frame), frame.type(), name.replace(" ", "_")))
        vals = []
        for n in DWARF_REGS:
            v = reg(frame, n)
            vals.append("-" if v is None else "%x" % v)
        out.write("regs %s\n" % " ".join(vals))
        last = frame
        try:
            frame = frame.older()
        except gdb.error as e:
            out.write("older-error %s\n" % str(e).replace("\n", " "))
            frame = None
        level += 1
    out.write("why %s\n" % gdb.frame_stop_reason_string(last.unwind_stop_reason()).replace(" ", "_"))
    sp = int(gdb.newest_frame().read_register("rsp"))
    with open("/proc/%d/maps" % pid) as f:
        for line in f:
            lo, hi = [int(x, 16) for x in line.split()[0].split("-")]
            if lo <= sp < hi:
                start = max(lo, sp - 1024)
                mem = gdb.selected_inferior().read_memory(start, hi - start)
                out.write("mem %x %s\n" % (start, bytes(mem).hex()))
    out.write("end\n")


gdb.execute("set pagination off")
gdb.execute("set confirm off")
gdb.execute("set breakpoint pending on")
gdb.execute("set backtrace past-main on")
gdb.execute("set backtrace past-entry on")
try:
    gdb.execute("set debuginfod enabled off")
except gdb.error:
    pass
gdb.execute("break bp_here")
gdb.execute("break *pressure")
gdb.execute("starti")
# Now the dynamic loader has mapped libc? Not yet: run to main first.
gdb.execute("tbreak main")
gdb.execute("continue")
gdb.execute("break write")
try:
    plt = gdb.parse_and_eval("(unsigned long)&'write@plt'")
    gdb.execute("break *%d" % int(plt))
except gdb.error:
    out.write("note no-plt-symbol\n")
gdb.execute("continue")
while gdb.selected_inferior().pid != 0 and gdb.selected_inferior().threads():
    dump()
    gdb.execute("continue")
out.write("done\n")
out.close()
