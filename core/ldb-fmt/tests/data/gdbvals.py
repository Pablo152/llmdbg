# gdb batch script for the ldb-fmt oracle test (tests/oracle.rs).
#
# Stops at the call of `marker`, selects the caller's frame, and for every
# variable named in $LDB_FMT_VARS (comma-separated) writes its address, size
# and gdb's `output` of it (one line, newlines escaped). Then dumps the
# memory of the program's own mappings, the heap and the stack, so that the
# test can answer the renderer's memory requests. Output: $LDB_FMT_OUT.

import os

import gdb

out = open(os.environ["LDB_FMT_OUT"], "w")
names = [n for n in os.environ["LDB_FMT_VARS"].split(",") if n]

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

for n in names:
    try:
        v = gdb.parse_and_eval(n)
        a = "-" if v.address is None else "%x" % int(v.address)
        text = gdb.execute("output " + n, to_string=True)
        # gdb's address of a reference is that of the object referred to:
        # the test renders the reference from that value.
        is_ref = v.type.strip_typedefs().code in (gdb.TYPE_CODE_REF, gdb.TYPE_CODE_RVALUE_REF)
        out.write("var %s %s %d%s\n" % (n, a, v.type.sizeof, " ref" if is_ref else ""))
        out.write("text %s\n" % text.replace("\\", "\\\\").replace("\n", "\\n"))
    except Exception as e:
        out.write("var %s - 0\n" % n)
        out.write("err %s\n" % str(e).replace("\n", " "))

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
