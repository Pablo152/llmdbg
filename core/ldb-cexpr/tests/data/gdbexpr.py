# gdb batch script for the ldb-cexpr oracle (tests/oracle.rs).
#
# Stops at `marker`, goes up one frame (the function under test), and for
# every expression of $LDB_CEXPR_EXPRS (a file, one per line) writes gdb's
# `output` of it or its error. Then writes the frame's pc, CFA and
# registers (as gdb unwound them; `-` if not saved) and dumps the memory of
# the program's own mappings, the heap and the stack. Output: $LDB_CEXPR_OUT.

import os

import gdb

out = open(os.environ["LDB_CEXPR_OUT"], "w")
exprs = [l.rstrip("\n") for l in open(os.environ["LDB_CEXPR_EXPRS"]) if l.strip()]

for s in [
    "set pagination off",
    "set confirm off",
    "set width 0",
    "set print pretty off",
    "set print elements unlimited",
    "set print repeats 10",
    "set print null-stop off",
    "set print symbol off",
    "set print static-members off",
    "set print vtbl off",
    "set print object off",
    "set print union on",
    "set print max-depth unlimited",
    "set debuginfod enabled off",
]:
    try:
        gdb.execute(s)
    except gdb.error:
        pass

gdb.execute("break marker")
gdb.execute("run")
gdb.execute("up")


def esc(t):
    return t.replace("\\", "\\\\").replace("\n", "\\n")


for e in exprs:
    try:
        text = gdb.execute("output " + e, to_string=True)
        out.write("ok %s\n" % esc(text))
    except Exception as x:
        out.write("err %s\n" % esc(str(x)))

f = gdb.selected_frame()
out.write("pc %x\n" % int(f.pc()))
info = gdb.execute("info frame", to_string=True)
for line in info.splitlines():
    if line.startswith("Stack level") and "frame at " in line:
        out.write("cfa %s\n" % line.split("frame at ")[1].rstrip(":").strip())
names = ["rax", "rdx", "rcx", "rbx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10",
         "r11", "r12", "r13", "r14", "r15", "rip"]
for i, n in enumerate(names):
    try:
        v = f.read_register(n)
        if v.is_optimized_out:
            out.write("reg %d -\n" % i)
        else:
            out.write("reg %d %x\n" % (i, int(v) & 0xffffffffffffffff))
    except Exception:
        out.write("reg %d -\n" % i)
for i, n in [(49, "eflags"), (58, "fs_base")]:
    try:
        v = f.read_register(n)
        out.write("reg %d %x\n" % (i, int(v) & 0xffffffffffffffff))
    except Exception:
        out.write("reg %d -\n" % i)

inf = gdb.selected_inferior()
exe = os.path.realpath(gdb.current_progspace().filename)
for line in open("/proc/%d/maps" % inf.pid).read().splitlines():
    parts = line.split()
    lo, hi = [int(x, 16) for x in parts[0].split("-")]
    path = parts[5] if len(parts) > 5 else ""
    if path not in ("[heap]", "[stack]") and os.path.realpath(path) != exe:
        continue
    if hi - lo > (8 << 20):
        continue
    try:
        data = bytes(inf.read_memory(lo, hi - lo))
    except gdb.MemoryError:
        continue
    out.write("region %x %s\n" % (lo, data.hex()))
out.close()
gdb.execute("kill")
