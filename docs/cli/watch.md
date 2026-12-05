# watch: watchpoints: who changes this object

**`watch <expr> [--read|--access] [--temp] [--frame F]`** — stop when the object an
lvalue names changes: `ldb watch 'p->refs'`, `g_table[3]`, `((struct node *)0x4ace20)->refs`,
`*(long *)0x7ffff7fb6010`. The expression is evaluated once, as `print` evaluates it, in
frame `f0` (or `--frame F`), and its address and size are watched (gdb's `watch -l`): if
`p` later points elsewhere, the watchpoint stays on the object it named. It uses the CPU's
debug registers: four, each 1, 2, 4 or 8 aligned bytes; a larger or misaligned object takes
several (a 16-byte structure two), and one that needs more than are free is refused with
the advice to watch a member. Needs the stopped program (`ldb tbreak main`, `ldb run`
first; one call with `ldb batch`). `ldb delete w1` removes it; `ldb breaks` lists it.

To list every writer over a whole run instead of stopping at each, use an experiment's
`probe watch EXPR` (`ldb help experiments`). For data in code without debug information,
find its address first with `ldb find` (`ldb help find`), then watch `*(int *)ADDR`.

- **What stops.** Default: a write that changes the value (a write of the same value is
  counted, not reported: `(2 writes of the same value passed before)`). `--access`: every
  read and every write. `--read`: reads (x86 has no read-only watchpoints: reads and
  writes trap, and the writes, which change the value, are passed). `--temp`: deleted at
  its first report.
- **The report** gives the old and the new value rendered by type, the instruction that
  made the access with its line, the thread, and the top of the stack with arguments:

```
$ ldb watch 'g_head->refs'
w1 watch g_head->refs (write): 4 bytes at 0x404014, 1 debug register [kept across runs] hits 0
value 1
note: no frame variable in the expression: kept and re-armed at the same address when the program is run again
$ ldb continue
e2 watchpoint w1 (hit 1) in t1 at 0x40120c hold (gaps.c:43): g_head->refs changed 1 -> 2
written by 0x401209 <hold+0x16> mov DWORD PTR [rax+0x4],edx (gaps.c:42)
f0 0x40120c hold(n=0x404010) (gaps.c:43)
f1 0x4014cd main(argc=1, argv=0x7fffffffdaa8) (gaps.c:134)
next: ldb frame f0 (source and variables) | ... | ldb continue (to the next change) | ldb delete w1
[stopped e2 watchpoint w1 in t1 | 1 thread | pid 1510133 | gaps]
```

  The pc (and frame 0's line) is after the access, as in gdb; `written by` names the
  instruction before it. A value too long for the headline is given whole on `old` and
  `new` lines. JSON: `head.stop` has `watch`, `expr`, `hit`, `addr`, `size`, `access`,
  `what` (`changed`, `read`, `accessed`), `old`, `new`, `insn_addr`, `insn`, `insn_line`,
  `passed`, `deleted`.

## Reference

- **Lifetime.** An expression with no frame variable and no register (a global, a fixed
  address, `g_head->refs`) is kept when the process ends and re-armed at the same address
  by the next `run` (address randomisation is off, so the address is the same; a note
  says so). One found through the frame's variables lives with the process (deleted when
  it ends, with a note giving the address to watch instead). If its object is on a stack
  (a local), it belongs to that frame: when the frame returns, the watchpoint is deleted
  and the program stops there (`e5 watchpoint w2 (acc) deleted in t1 at 0x40152a main
  (gaps.c:143): local_watch returned, the frame holding it is gone`; reason
  `watchpoint-scope`). An `exec` deletes every watchpoint.
- Watchpoints trigger in every thread; experiments do not stop at them (they are passed
  and counted). `stepi` reports one when the stepped instruction triggers it.
- **Limits.** Hardware only (4 debug registers of 1-8 aligned bytes: at most 32 bytes in
  all), no software watchpoints on larger objects or on expressions re-evaluated as their
  pointers change (gdb's `watch` without `-l`); a frame that ends by `longjmp` or an
  exception does not delete a watchpoint on its locals. Re-arming after a restart assumes
  the same addresses (address randomisation off).
