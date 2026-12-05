# clients: several clients: read-only vs control, busy

Any number of clients (you, subagents) may use one session.

- **Read-only commands** (`status`, `bt`, `frame`, `regs`, `mem`, `find`, `threads`, `info`,
  `disas`, `args`, `locals`, `print`, `breaks`, `modules`, `output`, `more`, `note`,
  `journal`, `help`, `experiment show`) run while a run command
  is in progress. They answer from the snapshot of the last stop (every thread's registers,
  backtraces computed at that stop) and add
  `note: the target is running (`ldb continue --deadline 5`); this is the state captured at e1`.
  `mem`, `find`, `args`, `locals`, `print` and `more vN` need the stopped process and fail
  with `busy` during a run; backtraces then come without arguments.
- **Control commands** (`open`, `attach`, `run`, `continue`, `stepi`, `finish`, `until`,
  `experiment`, `kill`, `detach`, `break`, `tbreak`, `delete`, `watch`, `set`, `call`) run
  one at a time; another one gets:

```
error: busy: `ldb continue --deadline 5` is running (for 0.4s, deadline in 4.6s); read-only commands (bt, threads, regs, status, journal) still work
fix: ldb wait (for its result) or ldb interrupt (stop it now)
```

- `ldb interrupt` stops a run now; `ldb wait` blocks until it ends and prints its report;
  `ldb close` interrupts it and ends the session.
- If your shell call is killed while a run is waiting, the run continues to its deadline in
  the daemon; `ldb wait` or `ldb status` shows the outcome.
- To debug several programs in parallel, use one session each (`--session NAME`,
  `ldb help session`).
