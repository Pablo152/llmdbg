# stack: bt, frame, regs, how backtraces are shown

These are read-only: they work while another client's run is in progress
(`ldb help clients`). Aliases are in parentheses.

**`bt [--thread tN] [--full] [--max N] [--no-args]` (backtrace, where)** — backtrace of the
thread that stopped (or `--thread`), with each frame's arguments, unwinding at most N
frames (default 10000, at most 1,000,000; the header and a note say when the limit cut it). `--full` adds
full path, module, CFA, sp and the unwind strategy of every frame, and shows the frames
below `main`.

```
bt t3 at e2: 7 frames; ids e2.t3.fN
t3.f0 0x7ffff7e9d332 __syscall_cancel_arch (libc.so.6)
t3.f1 0x7ffff7ee0c9d clock_nanosleep (libc.so.6)
...
t3.f4 0x401590 worker (prog.c:54)
t3.f5 0x7ffff7e94c42 start_thread (libc.so.6)
```

Frames without debug information show the module instead of file:line.

**`frame [F] [--thread tN]` (f)** — one frame (default `f0`): module and load bias, full
source path, unwind strategy, CFA and sp, return address, inline chain, the source lines
around the current line (when the file is readable here) and the frame's variables
(`var name = value`).

```
frame e1.f0: 0x401275 walk (prog.c:29)
module /work/prog (load bias 0x0, link address 0x401275)
source /work/src/prog.c:29
unwind context cfa 0x7fffffffd910 sp 0x7fffffffd900
returns to 0x401433
    28 |     int s = 0;
>   29 |     while (it) { s += it->key; it = it->next; }
    30 |     return s;
var it = (struct item *) 0x18
var s = 0
```

**`regs [--frame F] [--thread tN]` (registers)** — frame 0: every register (general, rip,
eflags decoded, fs_base, gs_base, orig_rax, segment registers). A caller frame: the 17
registers the unwinder tracks, `?` where unknown (caller-saved registers are not recovered).
No vector or x87 registers.

```
regs e1.f1 (main prog.c:68): 8 of 17 recovered by the unwinder (eh_frame); ? = unknown in this frame (not saved by the callee)
rax ?  rbx 0x0  rcx ?  rdx ?
rsi ?  rdi ?  rbp 0x7fffffffd9e0  rsp 0x7fffffffd910
```

## How backtraces are shown

- **Recursion is collapsed**: a block of 1 to 4 frames repeated at least 3 times shows its
  first occurrence, then one marker with its own handle:
  `f3-f301: 299 frames repeating f2: recurse (prog.c:40) (recursion); list them: ldb more h2`.
- **Frames below `main`** (`__libc_start_call_main`, `_start`) are hidden; the header says
  how many; `bt --full` shows them.
- **Arguments** follow the function name, rendered by type as gdb shows them in a
  backtrace (no pointer types, shallow aggregates, strings of `char *` followed):
  `f0 0x401275 walk(it=0x18) (prog.c:29)`. A value the code no longer holds at this pc
  is `<optimized out>` (`args --frame F` says why). `bt --no-args` leaves them out
  (`--args`, the default, keeps them);
  while another client's run is in progress they are not shown. The style is in
  `ldb help values`.
- **Inlined frames** are listed as frames of their own, marked `[inlined]`, sharing the pc
  of the real frame that contains them; their file:line is where the next outer level was
  executing (the call site). As gdb does, at the stop pc an inlined call whose code starts
  exactly there is shown as not entered yet: the frame is its caller at the call site. A
  breakpoint on the inlined function itself keeps it visible (`break restock` stops in
  `restock`, not in a call `restock` makes at its first instruction). Every answer that
  says where a stopped thread is follows this one rule: the stop report's headline, `bt`,
  `regs`, `threads`, `frame` and the live viewer. `ldb info '$pc'` describes the address
  itself and lists every inline level (`inline[0] inl_leaf (inlined), ...`).
- Frames found without unwind information are marked `[frame-pointer heuristic]` or
  `[return-address-at-sp heuristic]`: they may be wrong.
- Code generated at run time (a JIT, such as V8's baseline and optimized code) lies in an
  anonymous executable mapping: its frames are `?? ([jit])`, always unwound by a heuristic
  (`frame F` shows the mapping). V8's builtins embedded in d8 are named by their ELF
  symbols (`Builtins_JSEntry (d8)`).
- Files are shown relative to the compilation directory, else by file name; `frame`,
  `info` and `bt --full` give the full path.
- Frame ids (`f0`, `t3.f0`, `e2.t3.f1`) are valid only at their stop: `ldb help identifiers`.
