# running: run, continue, stepi, finish, until, deadlines

Aliases are in parentheses. `S` is seconds (fractions allowed, `30` or `0.5`).

## Deadlines

Every run has a deadline. `run`, `continue`, `stepi`, `finish`, `until` and `experiment`
return at the first stop event or when `--deadline S` seconds pass (default 30, maximum
3600; `call`: default 10), with all threads stopped either way. Keep the deadline below your shell
tool's timeout (Claude Code: 120 s by default), so a hung program never hangs your tool
call. A program that never ends is found this way: the deadline stop shows where every
thread is (`ldb help threads`). If your shell call is killed while a run is waiting, the
run continues to its deadline in the daemon; `ldb wait` or `ldb status` shows the outcome.

## How the program runs

- With your shell's environment and current directory (or `open --cwd`), stdin from
  `/dev/null` or `open --stdin FILE`. There is no way to type input yet.
- Address randomisation is off, so addresses are the same from run to run.
- Its stdout and stderr are a pseudo-terminal (it sees a terminal: `isatty` is true), so
  the C library line-buffers them as on a terminal and lines printed just before a crash
  are not lost. They are kept in the session's `output.log`.
- Forked children are not followed (they run on, detached); `exec` re-resolves breakpoints
  in the new program and continues.
- AddressSanitizer programs get `abort_on_error=1` (`ldb help signals`).

## Commands

**`run [--deadline S] [--restart]` (r)** — start the program and run to the first stop.
If the program is already running: error, use `continue`, or `run --restart` to kill it
and start over.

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

There is no source-level stepping (`next`/`step`) yet: use breakpoints, `until`, `finish`,
`stepi`, or an experiment.

**`interrupt`** — stop the run command in progress (sent from another call or client); it
returns at once with every thread stopped (event `interrupted`).

**`wait [--deadline S]`** — wait (default 30 s) for a command started by another client to
finish and print its stop report; useful when your own call timed out while the run went
on. With nothing running, it prints the current stop's report.

**`kill`** — kill the process; breakpoints are kept for the next `run`.

**`output [--tail N] [--all] [--raw]`** — the program's stdout and stderr of the last run
(from its `--- ldb: ... started` line), each line after `| ` and cut to 200 characters: as
many of the last lines as the budget allows (`--budget N` for more; the rest: `ldb more
hN`), or the last N. `--all`: every run of this daemon (a separator line starts each run).
`--raw`: the program's text alone, whole and unprefixed, with no header or status line,
for a file to diff: `ldb output --raw > fixed.txt`. Stop reports already show the
lines written since the last run command (at most 8 lines and 900 bytes, each cut to 200
characters; for a sanitizer report, its first lines).
