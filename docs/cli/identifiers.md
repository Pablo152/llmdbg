# identifiers: t1 e1 b1 w1 f0 h1 v1 x1 and their lifetimes

| Id | Scope |
| --- | --- |
| `t1`, `t2`, ... | Threads, numbered at first sight (a new process's main thread first, whatever command started it), never reused in a session (a restarted program gets new numbers). |
| `b1`, `b2`, ... | Breakpoints; `b4.2` is location 2 of `b4` (display only). |
| `w1`, `w2`, ... | Watchpoints (`ldb watch`); `ldb delete w1`. |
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
carry it (`t3.f0`). The header states the canonical form (`ids e2.t3.fN`). In JSON, frame
ids are always canonical (`e1.f0`, `e1.t3.f2`).
