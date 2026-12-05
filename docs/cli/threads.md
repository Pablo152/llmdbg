# threads: threads, --thread, hangs and deadlocks

All threads stop together: whenever a command returns, every thread of the process is
stopped. Threads are `t1`, `t2`, ... (numbered at first sight; `ldb help identifiers`).

**`threads`** — every thread: id (`*` = the one that stopped), tid, name, pc and where; for a
thread waiting in libc, the innermost frame with source is appended (`< ... < f4 worker (prog.c:54)`).

**`--thread tN`** picks the thread of `bt`, `frame`, `regs`, `args`, `locals`, `print`,
`set`, `watch`, `stepi`, `call`, and of the registers in an address expression (`mem`,
`info`, `disas`, `find`); without it they use the thread that stopped. Frame ids of
another thread carry it: `t3.f2` (`ldb frame t3.f2`, `--frame t3.f2`).

- `stepi` executes instructions of one thread while the others stay stopped; `call` runs
  the function in one thread only (`ldb help call`).
- `continue` resumes every thread; watchpoints trigger in every thread; an experiment's
  report has a `threads` line when several threads hit a probe.

## Hangs and deadlocks

A program that never ends returns at the deadline with every thread stopped, and the
report shows where each one is:

```
$ ldb run --deadline 2
e1 deadline passed after 2.0s; all 3 threads stopped
t1 0x7ffff7ea1332 __syscall_cancel_arch+0x32 (libc.so.6) < ... < f3 main (deadlock.c:37)
t2 0x7ffff7e95aae __lll_lock_wait+0x2e (libc.so.6) < ... < f2 transfer (deadlock.c:14)
t3 0x7ffff7e95aae __lll_lock_wait+0x2e (libc.so.6) < ... < f2 auditor (deadlock.c:26)
note: loaded at 0.03s: libc.so.6
next: ldb bt --thread tN | ldb continue --deadline S | ldb threads
[stopped e1 deadline | 3 threads | pid 837732 | deadlock]
```

Then `ldb frame t2.f2` and `ldb frame t3.f2` show the source line each thread waits at (two
threads each holding the lock the other wants: a lock-order deadlock). For a busy loop,
`ldb continue --deadline 1` twice and compare where the threads are. The whole session is
`docs/examples/hang-triage.txt`.
