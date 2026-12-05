# experiments: probes: filtered hits, captures, call paths

**`experiment '<spec>' [--deadline S] [--restart] [--max-hits N]` (exp)** — run the program
while probes record what happens at chosen locations, and get one bounded report: one call
instead of a chain of `break` / `continue` / `print`. Without a process the program is
started (as `run`); with one it continues from the current stop; `--restart` kills it and
starts again. `ldb help experiments` prints the essentials, down to `Reference`; `--full`
adds the detail below it, which you rarely need.

## The spec

Statements separated by newlines or `;` (`#` starts a comment). `if`, `capture`, `set`,
`backtrace` and `limit` belong to the `probe` above them; `stop` is global.

| Statement | Meaning |
| --- | --- |
| `probe [at] LOCATION [as NAME]` | A location as for `break`: a function, `file:line`, `*address-expr`. Probes are `p1`, `p2`, ... in order, or `NAME`. |
| `probe watch EXPR [as NAME]` | Every write to the object EXPR names (a hardware watchpoint, as `ldb watch`). Each hit is a write; its captures and conditions are evaluated in the writing function, and its call path (default `backtrace 4`) names the writer: one experiment lists every writer of a field with counts. |
| `if EXPR` (or `where`) | Record only hits where EXPR holds; the others are counted (`false N`). |
| `capture EXPR[, EXPR...]` | Values to aggregate (C/C++ expressions as for `print`). Several lines add up. |
| `backtrace [N]` (or `bt`) | Group hits by their N innermost frames (default 8): call paths with counts. |
| `set LVALUE = EXPR` | At each recorded hit of the probe, after its captures, write the value (as `ldb set`: C's conversion rules; a register `$rsi`, or a variable kept in one, writes that register). Emulates a fix across every hit without stopping; the session is marked `MODIFIED`. |
| `limit N` | Disable the probe (remove its breakpoint) after N recorded hits. |
| `stop after N [hits] [of PROBE]` | End after N recorded hits in all, or of one probe. |
| `stop when EXPR [at PROBE]` | End at the first recorded hit where EXPR holds (evaluated at every probe, or at PROBE). |
| `stop at exit` / `stop at crash` | Keep running after every probe reached its `limit` (by default the experiment then ends). |

Parts of one `stop` join with `or`: `stop after 50 hits of w or when total < 0 at p2`. An
experiment always ends at a crash (any reported signal), when the program exits, at the
deadline (`--deadline`, default 30 s), and after `--max-hits` probe hits in all (default
100,000; recorded or not). A conditional breakpoint is `probe f; if n > 3; stop after 1
hits`; an ignore count is `stop after N hits`.

**At the end** the program is left where the experiment ended, with a normal stop report:
at the hit that met the stop condition (status `[stopped e4 probe x1.p1 in t1 | ...]`, so
`print`, `bt`, `frame` work there), at the crash, at the deadline, or exited. `#N` in the
tables is hit `xK.N`; `ldb experiment show x1.23` prints one of them in full.

```sh
ldb experiment 'probe parse; if len > 64; capture buf, len; backtrace 4; stop after 1 hits'
ldb experiment --restart 'probe stops.cpp:20; set timers.firing_ = 1'   # does the crash go away?
```

A `watch` probe over a reference count written from two threads and from `main`
(`tests/inferiors/gaps.c threads`, from a stop after `g_head` is set: `ldb tbreak
stop_here`, `ldb run`):

```
$ ldb experiment 'probe watch g_head->refs; capture g_head->refs'
x1 experiment: 1 probe, 15 hits (15 recorded) in 0.01 s; ended: the program exited with code 0; #N is hit x1.N
p1 writes to g_head->refs (4 bytes at 0x404014): 15 hits
  g_head->refs = 1 ×7 #2, 2 ×5 #1, 3 ×2 #5, 0 ×1 #15 (4 distinct of 15); min 0 #15, median 1, max 3 #5
  threads: t2 ×6 #1, t3 ×6 #6, t1 ×3 #13
  call paths (4 frames, 5 distinct):
    ×6 #1: __GI___clone3 > start_thread > worker:121 > hold:43
    ×6 #2: __GI___clone3 > start_thread > worker:122 > release:47
    ×1 #13: main:167 > hold:43
    ×1 #14: main:168 > release:47
    ×1 #15: main:169 > release:47
```

## Reference

**The spec in detail.** Several arguments of the command are several lines. At most 8
probes, 10 captures and 4 `set` each, 4 `stop when`, `backtrace` 64 frames, 16,384 bytes of
text (one expression: 432 bytes); `--max-hits` at most 100,000,000. `probe syscall NAME` and `probe signal NAME` are
reserved, not supported yet. A `watch` probe counts the write of the same value too; its
expression is evaluated at the current stop's frame 0 (when the experiment starts the
program: globals and fixed addresses only, a heap address too, watched before it is
mapped). When the experiment starts the program, `probe *sym+off` in a library not loaded
yet is placed when it loads, as function probes are. Captures are evaluated in the scope a
stop there would have: at a function probe, after its prologue. A `set` reports how many
writes were made.

- **How it runs.** At every hit the daemon itself (all threads stopped) evaluates the
  probe's condition and captures and resumes; nothing goes back to the client until the
  experiment ends (the experiment of docs/PRD.md section 5.4). A run command: it answers
  `busy` to other control commands meanwhile, and `ldb interrupt` ends it. Probes in a
  library not loaded yet are placed when it loads.
- **Before running**, every condition and capture is compiled at each probe location; one
  that compiles nowhere is refused with `print`'s error (`There is no member named
  nosuch.`) and the program is not run. One that fails only at some hits gives an error
  value there (`<Cannot access memory at address 0x8>`), counted as such.
- **Breakpoints** set with `ldb break` (and watchpoints set with `ldb watch`) do not stop
  an experiment (a note counts how often they were passed). Probe breakpoints and
  watchpoints are removed at the end.

A whole report, stopped by `stop when`:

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

### The report

The tables (fixed size whatever the number of hits; the same hits give the same report):

- **Probe line**: hits, recorded hits, the condition's false and failed counts, where a
  `limit` disabled it. `#N` is the experiment's N-th recorded hit, `xK.N`. A function that
  a helper it tail-jumped to jumps back into, with the same stack and return address, is
  still in the same call: such a re-entry is not a hit but counted apart (`1 hit (and 1
  re-entry by a tail call from tcache_free_init: the same call, not counted)`: glibc
  2.44's `free` on the first free of a thread; a breakpoint there stops twice).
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
  counts and the first hit of each, `caller:line > ... > function:line`, outermost first
  (`std::` frames with their template arguments as `<…>`);
  frames below `main` are left out, as `bt` hides them.
- **rows**: the first 8 and last 8 recorded hits of each probe, values cut to 40 bytes
  (a probe without captures: its hit numbers on one line).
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

### JSON

Input: a spec starting with `{` is JSON:
`{"probes":[{"at":"walk","as":"w","if":"n > 3","capture":["it->key","n"],"backtrace":6,"limit":100}],"stop":["after 50 hits of w","when total < 0"]}`
(`stop` may be one string). Output (`--json`): `head` has `experiment`, `hits`,
`recorded`, `seconds`, `debugger_us_per_hit`, `probes`, `reason` (`after`, `after_of`,
`when`, `budget`, `limits`, `exited`, `signal`, `deadline`, `interrupted`, `error`: an
unexpected stop), `ended`, `stop_hit`, `stop_probe`, `event` and the stop report as `stop`; `items` are objects with `probe` and one of: `hits` (the
probe line; with `reentries` and `reentered_from` when there were any), `capture` (`top` with `value`, `count`, `overcount`, `hit`; `distinct`,
`distinct_exact`, `min`, `median`, `max`, `outliers`, `errors`), `threads`, `frames` (a
call path), `row` (`values` by capture), or a stop-report frame.

### Cost and limits

Each hit stops the program once (a debug-register breakpoint, for the first
four probe locations) or twice (a software breakpoint: the trap, then a step over the
original instruction). Measured on the development host (WSL2, 100,000 hits of a
function in a loop, the program's own time negligible): 44 µs per hit for a probe
without condition or capture, 49 µs with a condition, 52 µs with one capture, 60 µs with
three, 60 µs with one capture and a 4-frame call path; of that, the debugger's own work is
0.3, 6, 9, 17 and 16 µs, and the rest is the ptrace stop itself (37 µs for a bare
debug-register stop and resume in C on this host; 74 µs with a software breakpoint's step).
`--json` gives `debugger_us_per_hit` for each experiment. So a probe on a function called
millions of times needs `limit`, a `stop`, or a short deadline.

No probes on system calls or signals yet. Values are compared by their text (two
different structures that render the same in 160 bytes count as one value).
