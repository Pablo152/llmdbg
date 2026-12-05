# call: run a function of the program (modifies it)

> **Warning: `ldb call` runs the program's code; afterwards it is no longer the unmodified program (the status line says `MODIFIED`).**

Every other command (`print` included) only reads, except `ldb set` (`ldb help set`). The
marker stays until the process ends; `ldb status` lists the changes; `ldb run --restart`
starts an unmodified process. Typical use: ask the program itself (a checker, a dump or
lookup function) to test a hypothesis before answering.

**`call '<function>(<args>)' [--frame F] [--thread tN] [--deadline S]`** — run a function of
the program in the stopped thread and print its return value rendered by its DWARF type,
with what it printed. A control command (refused while the target runs).

- **What can be called**: a function named by DWARF (its parameters and return type are
  checked: the argument count, an argument converted to its parameter's type) or by an
  ELF symbol only (integer arguments; the result is `rax`). Arguments are C expressions
  evaluated in frame `f0` (or `--frame F`): integers, pointers, enumerations, arrays and
  functions (their address), at most six. Refused before anything runs: floating-point
  and structure arguments, structure and `long double` returns, GNU indirect functions
  (`strlen` in libc is a resolver: call the implementation by name). No C++ member-call
  syntax (pass `this` explicitly to a qualified name), no string literals as arguments.
- **Afterwards, always**: every register (general, x87/SSE/AVX state), the 64 KiB below
  the stack pointer and the thread's pending signal (a crash being looked at is still
  delivered by the next `continue`) are restored, so the stop is as it was (same `eN`,
  same frames). Memory the function wrote (globals, heap, output) stays written: the
  answer says so and the session is marked `MODIFIED`.
- **When it does not return** — a signal (a crash in the function), a breakpoint or
  watchpoint inside it, the deadline (`--deadline`, default 10 s: a loop), `ldb interrupt`
  — the call is abandoned, the thread restored as above, and the answer is an error
  (exit code 1) saying what stopped it, where, with the call's frames up to `(the call made
  by ldb)`. If the program exits during the call, the process is gone.

```
$ ldb call 'make_node(g_counter + 100)'
call make_node(g_counter + 100) = (struct node *) 0x404450
returned after 163 us in t3
program output during the call: 1 line (last 1 below; all: ldb output)
| made node 101
warning: the call ran the program's code: memory it wrote stays written (registers, signal state and stack were restored)
next: ldb print '*(struct node *)0x404450' (what it points to)
[stopped e23 watchpoint w6 in t3 | 1 thread | pid 1511146 | MODIFIED by 2 calls | gaps]
$ ldb call 'crash_it(0)'
error: the call crash_it(0) did not return: stopped by SIGSEGV (SEGV_MAPERR: address not mapped) fault address 0x0 at 0x4012c8 crash_it (gaps.c:64); it was abandoned and the thread put back where it was (e23)
  #0 0x4012c8 crash_it (gaps.c:64)
  #1 (the call made by ldb)
warning: the call ran the program's code: memory it wrote stays written (registers, signal state and stack were restored)
fix: ldb break crash_it then call again to stop inside it, or check its arguments with ldb print
```

## Reference

- **How it runs** (the System V x86-64 call, as gdb makes it): arguments in rdi, rsi, rdx,
  rcx, r8, r9, rax = 0, the stack pointer 16-byte aligned below the 128-byte red zone, the
  return address the program's entry point with a temporary breakpoint there. Only that
  thread runs; every other thread stays stopped (a function that waits for another
  thread therefore waits until the deadline). It ends when the function returns there
  (same thread, stack pointer just above the return address).

Output the function printed without a newline may still sit in the program's stdio
buffer (its stdout is a terminal, line-buffered). JSON: `head` has `function`, `addr`,
`thread`, `args` (each `text`, `value`, `register`), `returned`, `value`, `rax`,
`seconds`, `output_lines`, `modified`.
