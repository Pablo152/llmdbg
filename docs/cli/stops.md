# stops: the stop report, next: line, status line

## Crash triage

```sh
ldb open ./prog -- arg1 arg2      # load symbols; args after -- go to the program
ldb run --deadline 20             # start; returns at the crash (or the deadline)
ldb bt                            # backtrace with arguments (inlined frames, recursion collapsed)
ldb frame f1                      # one frame: source lines, variables, CFA, return address
ldb locals                        # f0's locals (`args`, `--frame F`)
ldb print 'it->next->key'         # a C/C++ expression in f0 (`--frame F` for another)
ldb regs                          # registers of f0 (all); `regs --frame f1` for a caller
ldb mem '$rdi' 64                 # memory as hex + ASCII
ldb disas                         # the instructions around the pc
ldb note "walk() gets it=0x18 from main: list head never initialised"
ldb close                         # kill the program, stop the daemon
```

To stop somewhere first: `ldb break walk` (or `ldb break prog.c:29`) before `ldb run`,
then `ldb continue` from stop to stop (`ldb help breakpoints`).

## The stop report

Every run command answers with a stop report. Real output of `ldb run` on a null-list
dereference:

```
e1 SIGSEGV (SEGV_MAPERR: address not mapped) fault address 0x18 in t1 at 0x401275 walk (prog.c:29)
fault: read DWORD PTR [rax] = 0x18 (unmapped)
insn: mov eax,DWORD PTR [rax]
f0 0x401275 walk(it=0x18) (prog.c:29)
f1 0x401433 main(argc=2, argv=0x7fffffffdb18) (prog.c:68)
note: loaded at 0.02s: libc.so.6, libdemo.so
program output: 1 new line (last 1 below; all: ldb output)
| prog segv 3
next: ldb frame f0 (source and variables) | ldb print '<expr>' (e.g. 'p->next->key', 'a[i]') | ldb disas | ldb continue (delivers SIGSEGV; --signal none to discard)
[stopped e1 SIGSEGV in t1 | 1 thread | pid 73659 | prog-gcc-O0]
```

The headline gives the event, what stopped the program and where; for a crash the
`fault:` and `insn:` lines decode the faulting access (`ldb help signals`). The top frames
follow with their arguments (`ldb help stack`), then the program's output since the last
run command (`ldb help running`). Every stop report ends with a `next:` line: the three or
four commands most useful at that kind of stop (a crash, a breakpoint, a step, an exit, a
deadline). When frame 0 has no source (a crash inside libc), it names the innermost frame
that has.

## The status line

The last line of every answer, one of:

| Text | JSON `status.state` |
| --- | --- |
| `[stopped e3 SIGSEGV in t1 \| 4 threads \| pid 4242 \| prog]` (reason: `breakpoint b2`, `watchpoint w1`, `watchpoint w1 out of scope`, `probe x1.p1` (an experiment's stop), `step`, `finish`, `until`, `deadline`, `interrupted`, `attached`, a signal name) | `stopped` |
| `[stopped e3 breakpoint b1 in t1 \| 1 thread \| pid 4242 \| MODIFIED by 1 set, 2 calls \| prog]`: `ldb set`/`ldb call` (or an experiment's `set`) changed this process; what it does from now on is not the unmodified program's behaviour (`ldb status` lists the changes) | `stopped`, with `modified: {"set":1,"call":2}` |
| `[busy: \`continue --deadline 30\` running for 2.1s, deadline in 27.9s \| last stop e3 \| prog]` | `running` (a run) or `busy` (`open`, ...) |
| `[exited 0 at e5 \| prog]`, `[killed by SIGSEGV at e5 \| prog]` | `exited` |
| `[not started \| prog]` | `loaded` |
| `[no program (ldb open <binary>)]` | `none` |
| `[no daemon: session NAME is not running]` (an answer from disk), `[no daemon for session NAME]` (the daemon could not be reached: exit code 2) | `no-daemon` |
| `[batch: nothing was run]` (a batch refused before running) | `batch-not-run` |
| `[viz \| hub pid 4242 \| 127.0.0.1:7319]`, `[viz \| no hub]` | `viz` |

JSON status also has `event`, `reason`, `thread`, `threads`, `pid`, `program`,
`breakpoints` when they apply.
