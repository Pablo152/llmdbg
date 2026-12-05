# ldb: command reference for an LLM operator

`ldb` is the client of llmdbg, a Linux x86-64 debugger whose operator is an LLM agent.

## Quick reference (read this, then start)

This section is all you need to start debugging; `ldb help` prints the same text. The rest
of this file (sections 1 to 9) is reference material: the working model, the output rules,
every command and the known limits. Do not read it up front; look things up there when an
answer or a command needs explaining.

```text
ldb quick reference: enough to start debugging. docs/cli.md repeats it, then is reference material to consult only when needed.
Run every ldb command as its own shell call; a daemon keeps the session. Between commands every thread is stopped.
Answers fit a token budget (default 1500, --budget N); the last line is the status: [stopped e1 SIGSEGV in t1 | ...].
Errors print `error:` and `fix:` (a command that helps), exit code 1. Quote expressions and $registers for the shell.

START
  ldb open ./prog -- arg1 arg2      load symbols; arguments after -- go to the program
  ldb run --deadline 20             run to the first stop: crash, breakpoint, exit or deadline
  ldb break walk | prog.c:29 | '*0x401136'   set before run (or any time); tbreak: once
  ldb close                         end the session (kills the program)

AT A STOP (the report already shows the signal, faulting operand and instruction, stack, new output)
  ldb frame f1                      one frame: source lines around it, its variables
  ldb locals | ldb args [--frame f1]
  ldb print 'items[i]->next->key'   C/C++ expression in frame f0 (or --frame f1): a[i] *p &x
                                    p->m.n (T *)0x4052a0 *p@4 sizeof(T) $rax; no calls
                                    std::vector/array/deque/string v[i]; unique/shared_ptr, optional *p p->m
  ldb print/x n | ldb print/r v     hexadecimal; raw (members of std:: containers)
  ldb bt [--full] [--thread t2]     backtrace with arguments; ldb threads: every thread
  ldb regs [--frame f1] | ldb mem '$rsp' 64 | ldb disas [addr|function] [N] | ldb info <addr|function>
  ldb output                        the program's stdout and stderr

RUN CONTROL (each takes --deadline S, default 30: keep it below your tool's timeout)
  ldb continue [--signal none]      to the next stop; a crash signal is delivered unless none
  ldb stepi [N] | ldb finish | ldb until prog.c:40 | ldb run --restart
  ldb interrupt | ldb wait          stop or wait for a run started by another call
  ldb breaks | ldb delete b1 | ldb kill
  ldb experiment 'probe walk; if n > 3; capture it->key, n; bt 4; stop after 50 hits'
      -> one run, one table, no break/continue/print chains; ldb experiment show x1.37: one hit

CUT OUTPUT
  `... 40 more frames not shown (~900 tokens): ldb more h3 (or all at once: --budget 2400)`
      -> ldb more h3 for the next part, or repeat the command with --budget 2400
  values elide with handles: `...+4#v1` (4 more), `{...#v2}` (deeper), `...cut#v3` -> ldb more v1

IDS  threads t1, stops e1, breakpoints b1, frames f0 (valid at their stop; e2.t3.f1), handles h1 v1
SESSION  ldb note "finding" (journal); after a context loss: ldb journal, ldb status
NOT YET  source stepping (next/step), watchpoints, calls in expressions
MORE  ldb help <command> (syntax); docs/cli.md sections 1-9 (output rules, every command, limits)
```

## 1. Working model

- **One daemon per session.** The first `ldb` command that needs it starts `ldbd` in the
  background; it holds the program, the process, breakpoints, stop history and the
  journal. `ldb` itself is stateless: it sends one command, prints the answer, exits.
- **The world is frozen between commands.** When a command returns, every thread of the
  process is stopped (or the process is gone). Nothing runs until you run it.
- **Every run has a deadline.** `run`, `continue`, `stepi`, `finish`, `until` return at the
  first stop event or when `--deadline S` seconds pass (default 30, maximum 3600), with all
  threads stopped either way. Keep the deadline below your shell tool's timeout (Claude
  Code: 120 s by default), so a hung program never hangs your tool call.
- **The session outlives your context.** Every command and its result digest go into a
  journal; `ldb note` adds your own findings. After a context loss or in a subagent, run
  `ldb journal` and `ldb status` to pick up where the session is.
- **Prefer few, informative calls.** A stop report already contains the reason, the top of
  the stack and the program's new output. Read it before asking for more.

## 2. Quick start: crash triage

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

Real output of `ldb run` on a null-list dereference:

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

Every stop report ends with such a `next:` line: the three or four commands most useful at
that kind of stop (a crash, a breakpoint, a step, an exit, a deadline). When frame 0 has no
source (a crash inside libc), it names the innermost frame that has.

To stop somewhere first: `ldb break walk` (or `ldb break prog.c:29`) before `ldb run`,
then `ldb continue` from stop to stop.

## 3. Global flags, environment, exit codes

Global flags may appear anywhere before `--`:

| Flag | Meaning |
| --- | --- |
| `--json` | Answer as one JSON object instead of text (same content). |
| `--budget N` | Token budget of this answer (default 1500, minimum 1). |
| `--session NAME` | Session to talk to (default `default`, or `$LDB_SESSION`). Names: 1-64 of `A-Za-z0-9_.-`, not starting with `.`. Use one session per program you debug in parallel. |

| Environment | Meaning |
| --- | --- |
| `LDB_SESSION` | Default session name. |
| `LDB_DIR` | Base directory of sessions (default `$XDG_RUNTIME_DIR/llmdbg`, else `/tmp/llmdbg-<uid>`, mode 0700). |
| `LDB_IDLE_TIMEOUT` | Seconds after which a daemon with no process and no commands exits (default 1800). A daemon debugging a live process never times out: `ldb close` it. |
| `LDB_DAEMON` | Path of `ldbd` (default: next to `ldb`, else `PATH`). |
| `LDB_VIZ` | Path of the viewer hub `ldb-viz` for `ldb viz` (default: next to `ldb`, else `PATH`). |
| `LDB_INDEX_CACHE` | Directory of the symbol index cache (default `$XDG_CACHE_HOME/llmdbg/index`, else `~/.cache/llmdbg/index`); `off` disables it. One file per binary build ID (and split DWARF files), about 1 GB for d8. |
| `LDB_INDEX_MEM_MB` | Records an index build may hold in memory before spilling sorted runs to disk (default 2048). |
| `LDB_INDEX_THREADS` | Threads that build an index (default: all CPUs). |
| `LDB_INDEX_VERIFY` | `1`: check every table's checksum and order when a cached index is opened (slow for large binaries; the header, bounds, build ID and split files are always checked). |

Session files live in `<base>/<NAME>/`: `sock`, `lock`, `pid`, `journal.jsonl`,
`journal.prev.jsonl` (the previous daemon's journal), `output.log` (the program's stdout
and stderr, one `--- ldb: prog started at HH:MM:SSZ ---` line per run), `output.prev.log`
(the previous daemon's), `daemon.log`.

| Exit code | Meaning |
| --- | --- |
| 0 | Success. A crash, an exit or a deadline is a successful run: read the report. |
| 1 | The debugger answered with an error (`error:` / `fix:` lines). |
| 2 | The daemon could not be reached or the protocol failed (see `daemon.log`). |

`help` (the quick reference above; `help <command>` gives one command's syntax),
`journal`, `status`, `close`, `wait` and `interrupt` never start a daemon;
`help`, `journal` and `status` answer from disk when none is running (a cut journal then
says to read the file, as no daemon keeps `more` handles). A daemon that died
leaves a stale socket; the next `ldb` command detects it (the session lock is free),
removes it, says so in a `note:` line, and starts a fresh daemon.

## 4. Output rules

Every answer has the same shape, in text and in JSON.

**Text.** A header line (what this is), then items one per line, then notes, then exactly
one status line:

```
bt t1 at e1: 5 frames, 3 below main hidden (--full shows them); ids e1.fN   <- header
f0 0x401275 walk (prog.c:29)                                                <- items
f1 0x401433 main (prog.c:68)
note: ...                                                                   <- notes
[stopped e1 SIGSEGV in t1 | 1 thread | pid 73659 | prog-gcc-O0]            <- status
```

**Status line** (last line of every answer), one of:

| Text | JSON `status.state` |
| --- | --- |
| `[stopped e3 SIGSEGV in t1 \| 4 threads \| pid 4242 \| prog]` (reason: `breakpoint b2`, `probe x1.p1` (an experiment's stop), `step`, `finish`, `until`, `deadline`, `interrupted`, `attached`, a signal name) | `stopped` |
| `[busy: \`continue --deadline 30\` running for 2.1s, deadline in 27.9s \| last stop e3 \| prog]` | `running` (a run) or `busy` (`open`, ...) |
| `[exited 0 at e5 \| prog]`, `[killed by SIGSEGV at e5 \| prog]` | `exited` |
| `[not started \| prog]` | `loaded` |
| `[no program (ldb open <binary>)]` | `none` |
| `[no daemon: session NAME is not running]` | `no-daemon` |

JSON status also has `event`, `reason`, `thread`, `threads`, `pid`, `program`,
`breakpoints` when they apply.

**Errors** say what failed and the command that fixes it, exit code 1:

```
error: the program is not running
fix: ldb run
[not started | prog-gcc-O0]
```

JSON: `{"ok":false,"error":{"code":"no-process","message":"...","fix":"ldb run"},"status":{...}}`.
Codes: `usage`, `no-program`, `no-process`, `already-running`, `busy`, `not-found`,
`stale`, `target`, `symbols`, `io`, `unavailable`, `timeout`, `no-thread`, `no-daemon`,
`daemon`, `protocol`, `internal`.

**JSON answers**: `{"ok":true,"cmd":KIND,"head":{...},ITEMS:[...],"more":{...}?,"notes":[...]?,"status":{...}}`.
`KIND` is the document kind: the command name, except that every run command (`run`,
`continue`, `stepi`, `finish`, `until`, `attach`, `wait`) answers with a stop report of
kind `stop`. `ITEMS` is named per kind: `frames` (bt, stop), `threads` (threads; a stop
report at a deadline/interrupt/attach), `registers`, `lines` (mem, frame, output, help),
`instructions` (disas), `breakpoints` (breaks), `locations` (break), `variables` (args,
locals), `matches` / `facts` (info; `facts` also for print), `modules`, `entries` (journal), else `items`. Addresses are hex
strings (`"0x401275"`); unknown values are `null`. Each JSON item carries the same facts
as its text line; frame ids in JSON are always canonical (`e1.f0`, `e1.t3.f2`).

### Budget

- Tokens are **estimated as ceil(bytes / 3)** of the rendered answer (text or JSON,
  whichever you asked for). That is conservative for prose and code; hex-dense output
  (memory dumps, registers) can tokenize at about 2.5 bytes per token, so real use there
  may exceed the estimate by about 20%.
- The budget is enforced in one place, the renderer (`out::render`), for every command.
  The header, the notes, the truncation line and the status line are always printed;
  items are added in order while they fit; at least one item is always shown.
- When items are cut, the last line before the status line says how many and how to get
  them, and which budget would have shown everything at once:
  `... 296 more frames not shown (~3322 tokens): ldb more h3 (or all at once: --budget 4800)`
  (JSON: `"more":{"handle":"h3","remaining":296,"tokens":3322,"which":"later","next":"ldb more h3","budget_all":5400}`,
  the budget for the JSON answer). `ldb more h3` returns the next part under its own
  budget, with a new handle if it is cut again; repeating the command with that
  `--budget` returns all of it.
- `journal` and `output` keep the **newest** items: the cut line comes first,
  `... 13 earlier entries not shown (~387 tokens): ldb more h1 (or all at once: --budget 1900)`.
- Handles (`h1`, `h2`, ...) are kept for the session (the last 256); an older one answers
  `handle h7 has expired`.
- Raise `--budget` for one call when you need the whole thing at once; lower it to keep a
  call cheap.

### Backtrace display

- **Recursion is collapsed**: a block of 1 to 4 frames repeated at least 3 times shows its
  first occurrence, then one marker with its own handle:
  `f3-f301: 299 frames repeating f2: recurse (prog.c:40) (recursion); list them: ldb more h2`.
- **Frames below `main`** (`__libc_start_call_main`, `_start`) are hidden; the header says
  how many; `bt --full` shows them.
- **Arguments** follow the function name, rendered by type as gdb shows them in a
  backtrace (no pointer types, shallow aggregates, strings of `char *` followed):
  `f0 0x401275 walk(it=0x18) (prog.c:29)`. A value the code no longer holds at this pc
  is `<optimized out>` (`args --frame F` says why). `bt --no-args` leaves them out;
  while another client's run is in progress they are not shown.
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

### Identifiers

| Id | Scope |
| --- | --- |
| `t1`, `t2`, ... | Threads, numbered at first sight, never reused in a session (a restarted program gets new numbers). |
| `b1`, `b2`, ... | Breakpoints; `b4.2` is location 2 of `b4` (display only). |
| `e1`, `e2`, ... | Stop events, one per run command that stopped (crash, breakpoint, step, deadline, exit). |
| `f3`, `t2.f3`, `e7.f3`, `e7.t2.f3` | Frames, valid only at their stop. `f3` = frame 3 of the thread that stopped (or of `--thread`); `t2.f3` = of thread t2; the `e7.` prefix pins the stop. |
| `h1`, `h2`, ... | Handles of cut output, for `ldb more`. |
| `v1`, `v2`, ... | Handles of elided parts of values (`#v3` in a value), for `ldb more` / `print --from`. |
| `x1`, `x2`, ... | Experiments (the last 16 kept); `x1.37` is hit 37 of `x1` (`#37` in its tables), for `ldb experiment show`. Probes of an experiment are `p1`, `p2`, ... |

A frame id of an older stop is refused rather than reinterpreted:

```
error: frame e2.f0 belongs to stop e2, but the target has moved on to e4; frame numbers are only valid at their stop
fix: ldb bt (frames of the current stop)
```

In a backtrace of the thread that stopped, ids are short (`f0`); of another thread they
carry it (`t3.f0`). The header states the canonical form (`ids e2.t3.fN`).

## 5. Commands

Aliases are in parentheses. `S` is seconds (fractions allowed, `30` or `0.5`).

### Session and execution

**`open <binary> [--stdin FILE] [--cwd DIR] [-- args...]`** — load a program's symbols; does
not start it. A name without `/` is searched in the current directory, then `PATH`. The
program later runs with your shell's environment and current directory (or `--cwd`),
stdin from `FILE` or `/dev/null`, stdout and stderr into `output.log`. Breakpoints set
before stay and are resolved again. Refused while a process exists (`ldb kill` first).

```
opened /work/prog (executable, DWARF: 1 units, 63 functions+types, 2 inlined calls; indexed in 2 ms (1 threads)); not started
args: segv
next: ldb run [--deadline S] (to a crash or breakpoint) | ldb break <function|file:line> | ldb help (quick reference)
```

The symbol index is cached on disk by build ID (`LDB_INDEX_CACHE`): a later `open` of the
same binary reads it in place (`index loaded from cache in 12 ms (1001 MB)`). Split DWARF
(`-gsplit-dwarf`) is read from the `.dwo` files (found from each skeleton unit's name and
compilation directory, else next to the binary) or from a `<binary>.dwp` package:

```
opened /v8/out/d8/d8 (PIE executable, DWARF: 1823 units, 1378419 functions+types, 3235989 inlined calls, split DWARF: 1627/1627 skeleton units resolved; indexed in 3141 ms (32 threads)); not started
```

A `.dwo` file that is missing or holds another unit (its DWO id differs: rebuilt since) is
reported, with up to two examples; that code is then named from the ELF symbol table:

```
warning: 1 of 1 split-DWARF units have no usable .dwo file (1 not found): their code is named from the ELF symbol table, without inlined frames or variables (file:line still works)
  e.g. p1-prog.dwo: not found (tried /work/p1-prog.dwo)
```

**`attach <pid>`** — attach to a running process (yours) and stop all its threads; reports
event `attached` with every thread's position. `detach` lets it run on.

**`run [--deadline S] [--restart]` (r)** — start the program and run to the first stop.
Address randomisation is off. If the program is already running: error, use `continue`,
or `run --restart` to kill it and start over.

**`continue [--deadline S] [--signal SIG|none]` (c, cont)** — resume all threads. A signal
that stopped the program is delivered on resume (a SIGSEGV then usually kills it);
`--signal none` discards it, `--signal SIGUSR1` (or a number) replaces it.

**`stepi [N] [--thread tN] [--deadline S]` (si)** — execute N instructions (default 1) of one
thread while the others stay stopped. The report ends with the next instruction:

```
e4 stepped 2 instructions in t1 at 0x401220 add (prog.c:23)
f0 0x401220 add (prog.c:23)
...
next instruction: 0x401220 <add+0xa> mov eax,DWORD PTR [rbp-0x4]
next: ldb stepi [N] | ldb disas | ldb regs
```

**`finish [--frame F] [--deadline S]`** — run until frame F (default `f0`) returns to its
caller; reports `rax` (the raw return register; no typed value yet). For an inlined frame
it runs to the return of the real frame containing it. A breakpoint or signal on the way
stops it first.

```
e5 returned from add in t1 at 0x40125e target_fn (prog.c:25); rax=0x64
```

**`until <location> [--deadline S]` (advance)** — run until the location (same syntax as
`break`) is reached, or the current function returns, whichever first; the report says
which.

**`interrupt`** — stop the run command in progress (sent from another call or client); it
returns at once with every thread stopped (event `interrupted`).

**`wait [--deadline S]`** — wait (default 30 s) for a command started by another client to
finish and print its stop report; useful when your own call timed out while the run went
on. With nothing running, it prints the current stop's report.

**`kill`** — kill the process; breakpoints are kept for the next `run`.

**`detach`** — detach from an attached process, which keeps running. A process started by
`run` cannot be detached (use `kill`).

**`close` (quit)** — end the session: interrupt any run, kill (or detach) the process,
stop the daemon. The journal and output stay on disk.

**`status`** — the current stop headline, then program, args, symbols summary, process,
busy command, breakpoints, modules, session directory, journal and output files.

### Breakpoints

**`break <location> [--temp]` (b)**, **`tbreak <location>`** — set a breakpoint at every
matching location. Location syntax:

| Location | Meaning |
| --- | --- |
| `walk`, `area` | Every function with that name or last component (`geo::Rect::area` matches `area`, as do `ns::f` and a top-level `f`). |
| `geo::Rect::area`, `Rect::area` | Qualified name, or a suffix of it at a `::`. |
| `total`, `geo::total` | Template functions without their arguments (`total<int>`, `total<long>`, ...); `total<int>` for one. |
| `_ZN3geo4Rect4areaEv` | Linkage (mangled) or ELF symbol name. |
| `v8::internal::Heap::CollectGarbage` | Also where DWARF lacks namespaces and classes (line-tables-only builds: `-gmlt`, Chromium's `symbol_level=1`): a qualified name then matches the nested name of mangled ELF symbols (plain names; not templates, constructors or operators). |
| `prog.c:29`, `src/a.c:29` | File (matched by path suffix) and line; a line without code moves to the next line that has code (`line 22 has no code; using 23`). One location per function containing the line (inlined copies included). |
| `*0x401136`, `*add+4`, `*$pc` | An address expression (section 7). |

A function breakpoint is placed after the prologue as gdb places it (ldb-scope: the
`prologue_end` row, else the function's second line; at the entry itself for GCC code with
location lists); inlined copies of the function get one location each, at their first
instruction. When a name has a real function somewhere (libc's `free`), inlined copies of
another module's private helper with the same name are not used. A `file:line` between two
functions gets no location (as in gdb); a line without code inside a function moves to the
next line that has code. Before `run`, only the
program itself is searched; a name not found there stays **pending** and is resolved when a
library that has it is loaded (the debugger stops briefly at each library load, invisibly).
`--temp`/`tbreak`: deleted at its first hit. Every hit counts (`hits N`).

```
b1 target_fn at 0x401233 target_fn (prog.c:25) hits 0
b4 lib_compute pending: no location yet (resolved when a library that has it loads) hits 0
b5 main [temp] at 0x40139f main (prog.c:64) hits 0
```

A breakpoint stop:

```
e2 breakpoint b1 (hit 1) in t1 at 0x401233 target_fn (prog.c:25)
f0 0x401233 target_fn (prog.c:25)
f1 0x4014f7 main (prog.c:75)
```

**`delete <bN...|all>` (d)** — delete breakpoints. **`breaks` (breakpoints)** — list them
with locations (`b4.1`, `b4.2`, ...), hit counts, pending state and insertion errors. A PIE
program's locations show `link 0x... (placed at run)` until it runs.

### Experiments

**`experiment '<spec>' [--deadline S] [--restart] [--max-hits N]` (exp)** — run the program
while probes record what happens at chosen locations, and get one bounded report: the
experiment of PRD section 5.4, one call instead of a chain of `break` / `continue` /
`print`. At every hit the daemon itself (all threads stopped) evaluates the probe's
condition and captures and resumes; nothing goes back to the client until the experiment
ends. A run command: it takes `--deadline` (default 30 s), answers `busy` to other control
commands meanwhile, and `ldb interrupt` ends it.

The spec is text: statements separated by newlines or `;` (several arguments are several
lines; `#` starts a comment). `if`, `capture`, `backtrace` and `limit` belong to the
`probe` above them; `stop` is global. At most 8 probes, 6 captures each, 4 `stop when`.

| Statement | Meaning |
| --- | --- |
| `probe [at] LOCATION [as NAME]` | A location as for `break`: a function, `file:line`, `*address-expr`. Probes are `p1`, `p2`, ... in order, or `NAME`. (`syscall NAME`, `signal NAME`: reserved, not supported yet.) |
| `if EXPR` (or `where`) | Record only hits where EXPR holds; the others are counted (`false N`). |
| `capture EXPR[, EXPR...]` | Values to aggregate (C/C++ expressions as for `print`, in the scope a stop there would have: at a function probe, after its prologue). Several lines add up. |
| `backtrace [N]` (or `bt`) | Group hits by their N innermost frames (default 8): call paths with counts. |
| `limit N` | Disable the probe (remove its breakpoint) after N recorded hits. |
| `stop after N [hits] [of PROBE]` | End after N recorded hits in all, or of one probe. |
| `stop when EXPR [at PROBE]` | End at the first recorded hit where EXPR holds (evaluated at every probe, or at PROBE). |
| `stop at exit` / `stop at crash` | Keep running after every probe reached its `limit` (by default the experiment then ends). |

Parts of one `stop` join with `or`: `stop after 50 hits of w or when total < 0 at p2`. An
experiment always ends at a crash (any reported signal), when the program exits, at the
deadline, and after `--max-hits` probe hits in all (default 100,000, recorded or not).

- **Where it runs.** Without a process the program is started (as `run`); with one it
  continues from the current stop; `--restart` kills it and starts again. Probes in a
  library not loaded yet are placed when it loads.
- **Before running**, every condition and capture is compiled at each probe location; one
  that compiles nowhere is refused with `print`'s error (`There is no member named
  nosuch.`) and the program is not run. One that fails only at some hits gives an error
  value there (`<Cannot access memory at address 0x8>`), counted as such.
- **Breakpoints** set with `ldb break` do not stop an experiment (a note counts how often
  they were passed). Probe breakpoints are removed at the end.
- **At the end** the program is left where the experiment ended, with a normal stop
  report: at the hit that met the stop condition (status `[stopped e4 probe x1.p1 in t1
  | ...]`, so `print`, `bt`, `frame` work there), at the crash, at the deadline, or exited.

```
$ ldb experiment 'probe dates.c:35; capture s, d.month, d.day; stop when d.day < 1 || d.month > 12'   # docs/examples/dates.c
x1 experiment: 1 probe, 23 hits (23 recorded) in 0.08 s; ended: stop when d.day < 1 || d.month > 12; #N is hit x1.N
e1 experiment x1 stopped at p1 hit x1.23 (stop when d.day < 1 || d.month > 12) in t1 at 0x401187 parse_date (dates.c:35)
p1 parse_date (dates.c:35): 23 hits
  s = all 23 values distinct (the rows show them); min 0x400500 #1, max 0x4005f2 #23
  d.month = 2 ×3 #3, 3 ×3 #6, 5 ×3 #11, 7 ×3 #16, 9 ×3 #21, +4 more (9 distinct of 23); min 1 #1, median 5, max 9 #21
  d.day = 19 ×2 #2, 2 ×2 #3, 5 ×1 #1, 11 ×1 #4, 27 ×1 #5, +16 more (21 distinct of 23); min 0 #23, median 13, max 31 #18
rows p1 (first 8, last 8 of 23):
  #1 t1 s=0x400500 "2024-01-05" d.month=1 d.day=5
  ...
  #23 t1 s=0x4005f2 "2024-9-30" d.month=9 d.day=0
f0 0x401187 parse_date(s=0x4005f2 "2024-9-30") (dates.c:35)
f1 0x40120b main() (dates.c:47)
note: started the program
next: ldb experiment show x1.23 (one hit: every value in full, its frames) | ldb frame f0 | ldb continue | ldb experiment '...' (another run: refine probes, captures, stop)
[stopped e1 probe x1.p1 in t1 | 1 thread | pid 4242 | dates]
```

The tables (fixed size whatever the number of hits; the same hits give the same report):

- **Probe line**: hits, recorded hits, the condition's false and failed counts, where a
  `limit` disabled it. `#N` is the experiment's N-th recorded hit, `xK.N`.
- **Capture line**: the most frequent values with their counts and first hit (32 counted
  per capture: exact while at most 32 distinct values were seen, else counts are marked
  `~` and may be too high by their overcount, given in JSON), the number of distinct
  values (exact below 32, then estimated: `~`), and for numbers the minimum and maximum
  with their hits, the median (exact up to 256 numbers, then a range `~lo..hi` from a
  log-scale histogram, within a factor 1.5) and outliers (integers and pointers, at least
  8 numbers: beyond 3 interquartile ranges from the quartiles). Values are rendered as in
  backtraces (compact: no pointer types, 4 elements, 48 characters of a string); a failed
  evaluation is a value `<message>` and is counted (`3 failed: ...`).
- **threads** (when several threads hit the probe), **call paths** (with `backtrace`):
  counts and the first hit of each, `caller:line > ... > function:line`, outermost first.
- **rows**: the first 8 and last 8 recorded hits of each probe, values cut to 40 bytes.
- The stop report's top frames and output lines follow; the `next:` line suggests a hit
  to look at (an outlier, else the last).

**`experiment show [xN | xN.H]`** — the tables of an experiment again (default: the
last), or one hit in full: every captured value (160 bytes each), thread, pc, the probe's
hit number (conditions false included) and its call path with files and lines. Kept are
the details of the hits the tables name: the rows, the extremes, the first hit of each
frequent value, call path and thread; another hit answers `not-found` with the list. The
last 16 experiments are kept; each one's summary also goes to the journal (`ldb journal`)
and to the live viewer (its call paths add hit counts to the explored-paths tree). A
read-only command: it runs during another client's run.

**JSON.** Input: a spec starting with `{` is JSON:
`{"probes":[{"at":"walk","as":"w","if":"n > 3","capture":["it->key","n"],"backtrace":6,"limit":100}],"stop":["after 50 hits of w","when total < 0"]}`
(`stop` may be one string). Output (`--json`): `head` has `experiment`, `hits`,
`recorded`, `seconds`, `debugger_us_per_hit`, `reason` (`after`, `after_of`, `when`,
`budget`, `limits`, `exited`, `signal`, `deadline`, `interrupted`), `ended`, `stop_hit`
and the stop report as `stop`; `items` are objects with `probe` and one of: `hits` (the
probe line), `capture` (`top` with `value`, `count`, `overcount`, `hit`; `distinct`,
`distinct_exact`, `min`, `median`, `max`, `outliers`, `errors`), `threads`, `frames` (a
call path), `row` (`values` by capture), or a stop-report frame.

**Cost.** Each hit stops the program once (a debug-register breakpoint, for the first
four probe locations) or twice (a software breakpoint: the trap, then a step over the
original instruction). Measured on the development host (WSL2, 100,000 hits of a
function in a loop, the program's own time negligible): 44 µs per hit for a probe
without condition or capture, 49 µs with a condition, 52 µs with one capture, 60 µs with
three, 60 µs with one capture and a 4-frame call path; of that, the debugger's own work is
0.3, 6, 9, 17 and 16 µs, and the rest is the ptrace stop itself (37 µs for a bare
debug-register stop and resume in C on this host; 74 µs with a software breakpoint's step).
`--json` gives `debugger_us_per_hit` for each experiment.

### Inspection

All of these are read-only: they work while another client's run is in progress (section 6).

**`bt [--thread tN] [--full] [--max N] [--no-args]` (backtrace, where)** — backtrace of the
thread that stopped (or `--thread`), with each frame's arguments, unwinding at most N
frames (default 10000; the header and a note say when the limit cut it). `--full` adds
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

```
regs e1.f1 (main prog.c:68): 8 of 17 recovered by the unwinder (eh_frame); ? = unknown in this frame (not saved by the callee)
rax ?  rbx 0x0  rcx ?  rdx ?
rsi ?  rdi ?  rbp 0x7fffffffd9e0  rsp 0x7fffffffd910
```

**`mem <address-expr> [length]` (x)** — memory as 16-byte hex + ASCII lines (default 64
bytes, at most 1 MiB; length may be an expression). Unreadable bytes show as `??` and the
header lists the unreadable ranges. Needs the stopped process.

```
mem 0x7fffffffd900 32 bytes (??)
0x7fffffffd900: e0 d9 ff ff ff 7f 00 00  33 14 40 00 00 00 00 00  ........3.@.....
```

**`threads`** — every thread: id (`*` = the one that stopped), tid, name, pc and where; for a
thread waiting in libc, the innermost frame with source is appended (`< ... < f4 worker (prog.c:54)`).

**`info <address-expr|function>` (symbol)** — what an address is: module and link-time
address, function and offset (from DWARF or the ELF symbol table), file:line:column with the
full path, the inline chain with call sites, breakpoints there. Given a function name with
several locations (or before `run`), lists them, inlined copies marked
`[inlined copy in <function>]`.

```
0x401250: inl_leaf [inlined in use_inline] (prog.c:33)
function use_inline+0x0 (from DWARF)
line prog.c:33 column 51 (/work/src/prog.c)
inline[0] inl_leaf (inlined), called at prog.c:34
inline[1] inl_mid (inlined), called at prog.c:36
inline[2] use_inline (the function)
```

**`disas [address-expr|function] [N]` (disassemble)** — N instructions (default 16, at most
2000) from the address, in Intel syntax (the core disassembler ldb-disasm: objdump's
`-M intel` text, with single spaces). Without an address: from up to 4 instructions before
the pc (decoded from the function's start), so the instructions that computed the
operands are there. Each line: address, `<function+offset>` (the function named on its
first line, `<+offset>` after), the instruction; branch targets and RIP-relative addresses
are followed by the symbol they name (`<add>`, `<counter>`). `=>` marks the pc; `[b1]` a
breakpoint. Bytes that do not decode show as `(bad) [0f ff]`. Code is read from the
process (breakpoint bytes hidden) or, without one, from the file. JSON instructions also
carry the raw `bytes`, `len` and control-flow class `flow` (`seq`, `jmp`, `jcc`, `call`,
`call-indirect`, `jmp-indirect`, `ret`, `syscall`, `int3`, `ud`, `hlt`, ...).

```
disas 0x401233 (target_fn (prog.c:25)), 16 instructions (Intel syntax)
   0x401233 <target_fn> push rbp
   0x401234 <+0x1> mov rbp,rsp
   0x401237 <+0x4> sub rsp,0x8
   0x40123b <+0x8> mov DWORD PTR [rbp-0x4],edi
=> 0x40123e <+0xb> mov edx,DWORD PTR [rip+0x1f40] # 0x403184 <counter> [b1]
   0x401244 <+0x11> mov eax,DWORD PTR [rbp-0x4]
   ...
   0x401259 <+0x26> call 0x401216 <add>
```

**`modules` (sharedlibrary)** — loaded modules: range, load bias, what symbols they have
(DWARF, ELF symbols only, split-DWARF units resolved and missing) and index time (or the
time to load the cached index).

**`output [--tail N]`** — the program's stdout and stderr (last N lines, default 40), from
every run of this daemon (a separator line starts each run). Stop reports already show the
lines written since the last run command (at most 8; for a sanitizer report, its first
lines). The program's stdout and stderr are a pseudo-terminal, so the C library
line-buffers them as on a terminal and lines printed just before a crash are not lost.

### Variables

**`args [--frame F]`**, **`locals [--frame F]`** — the frame's arguments or local variables,
one per line, `name = value`, rendered by their DWARF type in gdb's notation: structures
`{a = 1, p = 0x4052a0}`, the pointer type shown only at the top (`it = (struct item *)
0xdd...`), at most 16 members/elements, 64 characters of a string, 3 levels deep. Pointers
are not followed, except that a `char *` shows its string. For an inlined frame, the
variables of that inlined call. Each variable gets a share of the budget.

**`print <expression> [--frame F]` (p)** — a C or C++ expression evaluated in the frame
(default `f0`), rendered by its type; the value may use the whole budget. Quote it for the
shell (`ldb print 'items[i]->next'`); unquoted words are joined with spaces.

- **A name** (`counter`, `geo::g_scale`) is shown as before expressions existed: the
  frame's own variable (innermost scope first), else a global (static address) of that
  name in any loaded module, with its location (`memory 0x...`, `register rdi`,
  `constant`). A name that is not a variable (an enumerator, a function, a member of
  `this` in a C++ method) is evaluated as an expression.
- **Expressions** (ldb-cexpr, checked against the DWARF types): `a[i]`, `*p`, `&x`,
  `p->m.n`, `p - q`, arithmetic, comparisons, `&&`, `||`, `?:`, casts `(struct item *)0x4052a0`,
  `static_cast<int>(x)`, `sizeof x`, `sizeof(T)`, character and number literals,
  registers of the frame (`$rax`, `$pc`, `$sp`, `$eflags`), enumerators, `this` and its
  members, and gdb's artificial array `*p@4` (4 elements from `p`). Identifiers are looked
  up as names are: the frame's variables, then globals, then functions. Integer arithmetic
  follows C (LP64, as gdb); pointers scale by their target's size.
- **C++ standard-library objects** (libstdc++, recognised by their layout as for printing):
  `v[i]` on `std::vector` (also `vector<bool>`), `std::array`, `std::span`, `std::deque`,
  `std::string` and `std::string_view` (a character); `*p`, `p->m`, `p[i]` on
  `std::unique_ptr` and `std::shared_ptr`; `*o`, `o->m` on `std::optional`, as gdb's
  libstdc++ xmethods give them. The element is an object in memory, so `v[i].m`, `&v[i]`,
  `v[i]->m`, `items[i].v[j]` and `v[i]@n` work (`@` not on a deque, whose elements are not
  contiguous). The index is checked against the length (gdb does not): `index 7 out of
  range: std::vector of length 5`, also for `v[2]@4`; a container whose fields are
  inconsistent is an error with its marker (`std::vector <corrupt:order>: ...`; `print/r v`
  shows the members); a null smart pointer or an empty optional says so.
- **Not supported**: calls (`v.size()`, `f(x)`; print `v`: a container shows its length
  and elements), assignment, `++`/`--` (nothing ever changes the target), the comma
  operator, floating-point `+ - * /` (comparisons and casts are fine), other C++ operator
  overloading (lookup by key `m[k]` in a map: print `m` to list its entries; `[]` on lists
  and sets), virtual base classes, string literals.
- The answer is `EXPR = value` and, for a value in memory, `location memory 0x403090
  (recent+0x10)`; JSON `head` has `name` (the expression), `kind` (`expression`, or
  `param`, `local`, `static`, `global` for a name), `value`, `location` (null for a
  computed value) and `truncated`.
- **`print/x`** shows integers, pointers, booleans and characters in hexadecimal (other
  values as usual, with a note); **`print/r`** shows C++ standard-library types raw (their
  members, gdb's `print/r`); `/xr` both. `p/x` works too.
- **Errors** give gdb's message, the expression with the offending part marked, and a
  `fix:` (error codes `not-found` for unknown names, types and members, `usage` for syntax
  and type errors and indexes out of range, `target` for unreadable memory and corrupt
  containers, `unavailable` for optimized-out values, null smart pointers and empty
  optionals):

```
$ ldb print 'items[2]->nam'
error: There is no member named nam.
  items[2]->nam
            ^^^
fix: ldb print '*items[2]' (shows its members)
```

C++ standard-library types (`std::vector`, `std::string`, `std::map`, `std::set`,
`std::unordered_map`, `std::list`, `std::deque`, smart pointers, `std::optional`,
`std::variant`, `std::tuple`, ...) are shown as gdb's libstdc++ printers show them, in
`print`, `args`, `locals`, `frame`, `bt` and stop reports: `v = std::vector of length 3,
capacity 3 = {0x7fffffffd93c, 0x7fffffffd938, 0x0}`, `std::map with 2 elements = {[1] =
"a", [2] = "b"}`. A container whose fields are inconsistent shows as `std::vector
<corrupt:order> = {...}` with its members.

**Elided parts have handles.** What was left out of a value is marked with a value handle
`#vN`: `...+N#vK` (N more members, elements or characters), `{...#vK}` (an aggregate
deeper than the limit), `...cut#vK` (the budget cut the value). An `elided:` note names
the command for each (up to four). **`ldb more vK`** (or `ldb print --from vK`) renders
that part, under its own budget, with new handles for what it elides in turn. Value
handles stay valid while the process is stopped at the same place (the last 512 are
kept); memory is read again, so after the program ran they show the current contents.

```
$ ldb print initial
initial = {{name = 0x4005d4 "anchors", count = 40}, ..., {name = 0x40063f "pins", count = 900}, ...+4#v1}
location memory 0x400660 (inventory)
elided: ldb more v1 (4 more)
$ ldb more v1
v1 = {..., {name = 0x400644 "rivets", count = 1200}, {name = 0x40064b "springs", count = 80}, {name = 0x4005f6 "bolts", count = 120}, {name = 0x400653 "washers", count = 75}}
$ ldb locals
locals of e1.f0 total (inventory.c:63): 3
it = (struct item *) 0xdddddddddddddddd
i = 2
sum = -572661301
```

Arguments in backtraces (`bt`, stop reports) use a shorter style: no pointer types, 4
elements, 1 level (a reference counts as none, so a `const std::vector<T> &` argument
shows its elements), 32 characters (`report(title=0x4005bf "recent total")`), with
handles for what they elide.

How a value is found: ldb-scope gives the variables in scope at the frame's pc (the return
address minus one for callers) and their location there; the location expression runs
against the registers the unwinder recovered for that frame, its CFA and frame base, and
process memory. When it needs something not recovered, the value says so instead of
guessing: `<register rcx not recovered in this frame>` (a caller-saved register in a
caller frame), `<optimized out: needs entry value>` (the value on entry to the function,
which needs call-site information not used yet; gdb sometimes recovers these),
`<optimized out>`. A function whose unit was built with line tables only (`-gmlt`, `-g1`,
Chromium's `symbol_level=1`) has no variables at all: `args`/`locals` say so (error
`unavailable`).

### Output control and journal

**`more <hN|vN>`** — the next part of a cut answer (`hN`), or an elided part of a value
(`vN`, see Variables).

**`note <text...>`** — append a note to the journal (everything after `note` is the text,
including words starting with `--`). Write down conclusions as you reach them.

**`journal [--prev]`** — the session's journal, oldest first, newest kept when cut: every
command with the first line of its answer (or its error), the stop event it saw, and the
notes. `--prev` reads the previous daemon's journal. Works without a daemon.

```
#16 21:13:30Z ldb finish -> e5 returned from add in t1 at 0x40125e target_fn (prog.c:25); rax=0x64
#17 21:13:30Z note: target_fn returns add(i, 100)
```

**`help [command]`** — the quick reference (the opening section of this file), or one
command's syntax. JSON: the quick reference's `lines`, and every command's `usage` and
`help` in `head.commands`.

### Live viewer

**`viz [--port N]`** — print the URL of the live viewer, a read-only browser view of every
session on this machine (PRD section 5.8): registers, code, source, stack, backtrace and
variables at each stop, and every command an agent ran with the exact text it received.
Starts the viewer's hub, `ldb-viz`, if it is not running (found next to `ldb`, else on
`PATH`, or `$LDB_VIZ`), on 127.0.0.1 only; the URL carries a random access token, so keep
it private. The viewer cannot send commands or change the target, and costs a session
nothing when nobody watches; while someone does, each daemon builds a snapshot of every
stop after answering, and gives it up as soon as your next command arrives. Runs in the
client: no session or daemon is involved.

```
viewer: http://127.0.0.1:7319/?token=9f86d081884c7d659a2feaa0c55ad015
hub pid 4242 started now (log /run/user/1000/llmdbg/hub.log); it shows every session under /run/user/1000/llmdbg
read-only: the viewer shows what each session publishes and cannot send commands; the URL holds the access token, keep it private
[viz | hub pid 4242 | 127.0.0.1:7319]
```

Without `ldb-viz` installed: `error: the viewer hub ldb-viz is not installed (looked in
DIR and PATH)` with `fix: cargo build --release -p ldb-viz ...`. The protocol between the
daemons and the hub is in `docs/viz-protocol.md`.

## 6. Several clients at once

Any number of clients (you, subagents) may use one session.

- **Read-only commands** (`status`, `bt`, `frame`, `regs`, `mem`, `threads`, `info`, `disas`,
  `args`, `locals`, `print`, `breaks`, `modules`, `output`, `more`, `note`, `journal`,
  `help`, `experiment show`) run while a run command
  is in progress. They answer from the snapshot of the last stop (every thread's registers,
  backtraces computed at that stop) and add
  `note: the target is running (`ldb continue --deadline 5`); this is the state captured at e1`.
  `mem`, `args`, `locals` and `print` need the stopped process and fail with `busy` during
  a run; backtraces then come without arguments.
- **Control commands** (`open`, `attach`, `run`, `continue`, `stepi`, `finish`, `until`,
  `experiment`, `kill`, `detach`, `break`, `tbreak`, `delete`) run one at a time; another one gets:

```
error: busy: `ldb continue --deadline 5` is running (for 0.4s, deadline in 4.6s); read-only commands (bt, threads, regs, status, journal) still work
fix: ldb wait (for its result) or ldb interrupt (stop it now)
```

- `ldb interrupt` stops a run now; `ldb wait` blocks until it ends and prints its report;
  `ldb close` interrupts it and ends the session.
- If your shell call is killed while a run is waiting, the run continues to its deadline in
  the daemon; `ldb wait` or `ldb status` shows the outcome.

## 7. Address expressions

Used by `mem`, `info`, `disas`, `break *...`: terms joined with `+` and `-`.

| Term | Value |
| --- | --- |
| `4096`, `0x7ffe0010` | Numbers (decimal or hex; `_` allowed). |
| `$rax` ... `$r15`, `$rip`/`$pc`, `$rsp`/`$sp`, `$rbp`/`$fp`, `$eflags`, `$fs_base`, `$gs_base`, `$orig_rax` | Registers of frame 0 of the stopped thread (or `--thread`). |
| `walk`, `geo::Rect::area` | A function's entry (its first location when several; real functions before inlined copies). |
| `counter` | A global variable's address (ELF symbol). |

Quote `$` in the shell: `ldb mem '$rsp+16' 32`. Before `run`, addresses of a PIE program
are link-time addresses.

## 8. Signals and sanitizers

- Every signal stops the program and is reported, except those programs use routinely
  (SIGCHLD, SIGALRM, SIGURG, SIGWINCH, SIGPROF, SIGVTALRM, SIGIO, SIGCONT, glibc's
  internal real-time signals), which are passed silently.
- The report gives the signal, the meaning of its code (`SEGV_MAPERR: address not mapped`,
  `sent by tkill/tgkill (raise, abort)`, ...) and the fault address when the kernel gives
  one. A general-protection fault (non-canonical pointer) has code 128 and no fault address.
- For SIGSEGV and SIGBUS the second line names the faulting instruction's memory operand
  (decoded by ldb-disasm, with its size) and the address it computed from the registers,
  and says where that address is: `not canonical`, `unmapped`, or the mapping and its
  permissions. This gives the address even for a general-protection fault, which reports
  none. The third line is the instruction itself (also for SIGILL and SIGFPE):

  ```
  e1 SIGSEGV (general protection fault (...; fault address not reported)) in t1 at 0x401420 total (inventory.c:63)
  fault: read DWORD PTR [rax+0x18] = 0xddddddddddddddf5 (not canonical)
  insn: add edx,DWORD PTR [rax+0x18]
  ```

  Other forms: `write QWORD PTR [rbx+rcx*8-0x8] = 0x7ffff7ff0000 (libc.so.6 r--)`,
  `write [rsp-0x8]` (a push or call: the stack overflowed), `execute = 0x18 (unmapped)` (a
  call through a bad pointer: the pc itself is the bad address; no `insn:` line). With two
  memory operands (`movs`, `cmps`) the one that cannot be accessed is named. When the
  kernel's fault address differs from the computed one, `; the kernel reported 0x...`
  follows. JSON: `head.insn` and `head.fault` with the operand's parts (`access`,
  `operand`, `base`, `index`, `scale`, `disp`, `address`, `canonical`, `mapped`,
  `kernel_addr`, `text`, `insn_text`).
- On `continue`, the reported signal is delivered (pass `--signal none` to discard it).
- AddressSanitizer programs (they define `__asan_init`) are started with
  `ASAN_OPTIONS=abort_on_error=1:detect_leaks=0` added (your own settings win), so an ASan
  report ends in a SIGABRT stop inside the report with the faulting frame below it; the
  report text is in `ldb output`.

## 9. Known limitations

- No source-level stepping (`next`/`step`); use breakpoints, `until`, `finish`, `stepi`.
- Expressions: no function calls, assignment or C++ operator overloading beyond `[]`,
  `*` and `->` on the standard containers, smart pointers and `std::optional` (no `m[k]`
  on a map), no floating-point arithmetic, no integer arithmetic wider than 64 bits; an
  expression cannot combine the frame's variables with a global of another module or
  split-DWARF file (print them separately).
- Variables: entry values and call-site parameters are not used (gdb recovers some
  optimized-out values that way); no vector/x87 registers; thread-local variables are not
  read yet.
- `disas`: instructions of APX EVEX map 4 and a few rare extensions show as `(bad)`
  (ldb-disasm's coverage).
- Split DWARF: type units in a `.dwp` package and `DW_FORM_ref_addr` references between
  units of a package are not resolved; a `.dwo` file changed after indexing makes that
  unit's variables unavailable until the next `open` (which re-indexes). Split units keep
  only the declarations and types their functions and variables refer to, so a cast to a
  type no function or variable of that unit uses is not found by name.
- Compressed debug sections: zlib only; zstd sections are skipped with a warning.
- The program's stdout/stderr are a pseudo-terminal (it sees a terminal: `isatty` is
  true); stdin is `/dev/null` or `open --stdin FILE`. No way to type input yet.
- Calls through the PLT are not symbolized (`call 0x... <prog+0x10a0>`).
- Forked children are not followed (they run on, detached); `exec` re-resolves breakpoints
  in the new program and continues.
- No watchpoints. Conditional breakpoints and ignore counts: an experiment does both
  (`probe f; if n > 3; stop after 1 hits` stops at the first hit where `n > 3`; `stop after
  N hits` at the N-th).
- Experiments: no probes on system calls or signals yet; values are compared by their
  text (two different structures that render the same in 160 bytes count as one value);
  every hit costs a ptrace stop (about 40-60 µs on the development host, section 5), so
  a probe on a function called millions of times needs `limit`, a `stop`, or a short
  deadline.
- C++ names known only from ELF symbols (libraries without debug info) are shown as their
  nested name when the mangling is a plain one (`v8::internal::Heap::CollectGarbage`);
  others (templates, constructors, operators) stay mangled. No full demangler yet.
- File:line breakpoints scan the line-table headers of every unit (about 0.1 s on d8 and
  on a kernel).
- The first `open` of a binary builds its index (d8: 2-3 s on 32 threads; a 1.2 GB kernel:
  1.5 s) and caches it; later opens read it in place (10-40 ms).
