# ldb: the operator's manual (start here)

`ldb` is the client of llmdbg, a debugger for Linux x86-64 programs whose operator is an LLM
agent. Each `ldb` command is one shell call; a daemon keeps the session between calls, and
between commands every thread of the program is stopped. This page is enough to start; the
rest of the manual is one topic per call: `ldb help <topic>` (the same texts are in
[`docs/cli/`](cli/)).

## Quick reference

`ldb help` prints this block, then the list of topics.

```text
ldb quick reference: enough to start; the rest of the manual is in the topics (ldb help <topic>).
A daemon keeps the session; between commands every thread is stopped. Several commands, one call: ldb batch.
Answers fit a token budget (default 1500, --budget N); the last line is the status: [stopped e1 SIGSEGV in t1 | ...].
Errors print `error:` and `fix:` (a command that helps), exit code 1. Quote expressions and $registers for the shell.

START
  ldb open ./prog -- arg1 arg2  load symbols; arguments after -- go to the program
  ldb run --deadline 20  run to the first stop: crash, breakpoint, exit or deadline
  ldb break walk | prog.c:29 | '*0x401136'  set before run (or any time); tbreak: once
  ldb batch <<'EOF'  then one command per line, then EOF; answers follow `>>> ldb <cmd>` lines
  ldb close  end the session (kills the program)

AT A STOP (the report already shows signal, faulting instruction, stack, new output)
  ldb frame f1 | ldb locals | ldb args [--frame f1]  source lines, variables
  ldb print 'items[i]->next->key'  C/C++ expression in frame f0 (or --frame f1): a[i] *p &x
    p->m.n (T *)0x4052a0 *p@4 sizeof(T) $rax; never changes the program
    std::vector/array/deque/string v[i]; unique/shared_ptr, optional *p p->m
  ldb print/x n | ldb print/r v  hexadecimal; raw (members of std:: containers)
  ldb bt [--full] [--thread t2]  backtrace with arguments; ldb threads: every thread
  ldb regs [--frame f1] | ldb mem '$rsp' 64 | ldb disas [addr|function] [N] | ldb info <addr|function>
  ldb find 42 in [heap] | in libx.so | <start> <len>  search memory: value, '"text"', bytes:HEX
  ldb output  the program's stdout and stderr

RUN CONTROL (each takes --deadline S, default 30: keep it below your tool's timeout)
  ldb continue [--signal none]  to the next stop; a crash signal is delivered unless none
  ldb stepi [N] | ldb finish | ldb until prog.c:40 | ldb run --restart
  ldb watch 'p->refs' [--read|--access]  stop at each change of that object (hardware)
  ldb interrupt | ldb wait  stop or wait for a run started by another call
  ldb breaks | ldb delete b1 w1 | ldb kill
  ldb experiment 'probe walk; if n > 3; capture it->key, n; bt 4; stop after 50 hits'
      -> one run, one table, no break/continue/print chains; ldb experiment show x1.37: one hit
      probe watch g->refs: every write, by writer; set x = 1: apply a fix at each hit

CHANGE THE PROGRAM (the status line then says MODIFIED)
  ldb set 'depth = 5' | ldb call 'dump(prog, 3)'  write a value; run a function of the program

CUT OUTPUT  `... 40 more frames not shown (~900 tokens): ldb more h3 (or all at once: --budget 2400)`
  values: `...+4#v1` `{...#v2}` -> ldb more v1

IDS  threads t1, stops e1, breakpoints b1 w1, frames f0 (valid at their stop; e2.t3.f1), handles h1 v1
SESSION  ldb note "finding" (journal); after a context loss: ldb journal, ldb status
NOT YET  source stepping (next/step)
```

## How to work

What made sessions cheap in our evaluations (ldb against gdb on seeded bugs), in the order
you will need it:

- **Read the stop report before asking for more.** `ldb run` returns at the crash with the
  signal, the faulting instruction and the address it used, the top of the stack with
  arguments, and the program's new output; its `next:` line names the useful next
  commands. Ask for more only for what it does not say (`ldb help stops`).
- **Several commands, one call.** When you know the next few commands, send them together:
  `ldb batch <<'EOF'`, one command per line, `EOF`. Each answer follows a
  `>>> ldb <command>` line; the batch stops at the first error. A `tbreak main; run; watch
  ...` setup or a round of `print`s costs one tool call instead of five (`ldb help batch`).
- **Experiments instead of breakpoint loops.** To learn what happens across many hits of a
  location (which call gets the bad value, who passes it, how often), run one experiment:
  `ldb experiment 'probe parse; if len > 64; capture buf, len; backtrace 4; stop after 1
  hits'`. The daemon filters hits by the condition, aggregates the captured values (counts,
  min, max, outliers, first and last rows), groups hits by call path, and leaves the program
  stopped at the hit that met the `stop`, ready for `print` and `bt`. One call replaces a
  `break`/`continue`/`print` chain, conditional breakpoints and ignore counts; refine and
  run again (`ldb help experiments`).
- **"Who writes this?"** `ldb watch 'p->refs'` stops at the next write that changes it, with
  the old and new value, the writing instruction and its line, and the stack. To see every
  writer over a whole run with counts: `ldb experiment 'probe watch g->refs; capture
  g->refs'` (`ldb help watch`).
- **Data in code without debug information.** `ldb find 0x5eed1234 in libstats.so` (or a
  string `'"text"'`, or `bytes:HEX`; `in [heap]`, `in [stack]`) gives the addresses where a
  known value lives, with the symbol or region of each; then `ldb watch '*(int *)ADDR'`
  finds the code that writes it (`ldb help find`).
- **Test the hypothesis, or the fix, before answering.** `ldb set 'depth = 5'` writes a
  value and `ldb call 'check(tbl)'` runs one of the program's functions; `continue` then
  shows whether the symptom goes away. An experiment's `set x = 1` applies a candidate fix
  at every hit of a probe. These modify the target: the status line says `MODIFIED` until
  the process ends, and what it does afterwards is not the unmodified program's behaviour;
  `ldb run --restart` starts a clean one (`ldb help set`, `ldb help call`).
- **Hangs: let the deadline stop it.** `ldb run --deadline 5` returns after 5 s with every
  thread stopped and lists where each one is; `ldb bt --thread t2` and `ldb frame t2.f2`
  show what a thread waits for. Keep every deadline below your shell tool's timeout
  (`ldb help threads`).
- **Keep notes.** `ldb note "..."` records a finding in the session's journal; after a
  context loss, `ldb journal` and `ldb status` show where the session is.
- **Cut output.** An answer cut to its budget ends with `ldb more hN`; ask for the rest only
  if you need it (`ldb help output-budget`).

## Topics

`ldb help <topic>` prints one topic whole (each at most 12 KB); `ldb help <command>` gives a
command's syntax and names its topic; an unknown name lists the closest ones.

| Topic | What it covers |
| --- | --- |
| [`session`](cli/session.md) | daemon, open, attach, status, journal, flags |
| [`running`](cli/running.md) | run, continue, stepi, finish, until, deadlines |
| [`stops`](cli/stops.md) | the stop report, next: line, status line |
| [`signals`](cli/signals.md) | crash reports, the faulting access, ASan |
| [`breakpoints`](cli/breakpoints.md) | break, tbreak, delete, breaks, locations |
| [`watch`](cli/watch.md) | watchpoints: who changes this object |
| [`experiments`](cli/experiments.md) | probes: filtered hits, captures, call paths |
| [`stack`](cli/stack.md) | bt, frame, regs, how backtraces are shown |
| [`threads`](cli/threads.md) | threads, --thread, hangs and deadlocks |
| [`values`](cli/values.md) | args, locals, rendering, #vN, optimized out |
| [`expressions`](cli/expressions.md) | print: C/C++ expressions, std::, /x, /r |
| [`memory`](cli/memory.md) | mem, address expressions |
| [`find`](cli/find.md) | search memory for a value, string or bytes |
| [`code`](cli/code.md) | disas, info (what an address is) |
| [`set`](cli/set.md) | write a variable or register (modifies it) |
| [`call`](cli/call.md) | run a function of the program (modifies it) |
| [`batch`](cli/batch.md) | several ldb commands in one shell call |
| [`output-budget`](cli/output-budget.md) | answer shape, token budget, cut output, more |
| [`identifiers`](cli/identifiers.md) | t1 e1 b1 w1 f0 h1 v1 x1 and their lifetimes |
| [`errors`](cli/errors.md) | error: and fix: lines, error codes, exit codes |
| [`json`](cli/json.md) | --json answers and their item keys |
| [`clients`](cli/clients.md) | several clients: read-only vs control, busy |
| [`symbols`](cli/symbols.md) | index cache, split DWARF, code without DWARF |
| [`viewer`](cli/viewer.md) | ldb viz: the live viewer for a person |
| [`limits`](cli/limits.md) | what ldb cannot do yet, and what instead |
