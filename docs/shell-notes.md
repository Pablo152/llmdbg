# Shell notes: `ldb-sys` and `ldb-target`

Status: 2026-12-02. These two crates are the first of the unverified shell (PRD 7.1, 7.2).
They are not translated by Aeneas and are not listed in `core/GATED`. Their only evidence
of correctness is their tests; this file records the design those tests exercise.

## Crates

| Crate | Contents | `unsafe` |
| --- | --- | --- |
| `shell/ldb-sys` | Hand-declared glibc symbols, `#[repr(C)]` kernel structs, safe wrappers returning `Result<_, Errno>` | yes: 26 blocks, the only crate allowed (own `[lints]`, does not inherit `unsafe_code = "forbid"`) |
| `shell/ldb-target` | ptrace backend for one Linux x86-64 process, all-stop | none (inherits the workspace lints) |

`ldb-target` depends on `ldb-sys` and on the core crate `ldb-x86` (instruction length and
call recognition for step-over-call); tests also use `ldb-elf` for symbol addresses.

## System-call approach (D1)

No external crates. `ldb-sys` declares the glibc functions it needs in an `extern "C"` block
(`src/ffi.rs`); the standard library already links glibc. Raw `syscall` instructions via
`asm!` were rejected because `fork` must go through glibc (its at-fork handlers keep
glibc's own locks consistent in the child of a multi-threaded process) and the glibc
wrappers already provide errno handling and the variadic `ptrace` ABI. Where `std` has a
safe API it is used instead: files and `/proc` (including `/proc/<pid>/mem` via
`FileExt::read_at`/`write_at`), pipes (`std::io::pipe`), threads, channels.

Every wrapper is safe to call: requests that make the kernel write into our memory
(`GETREGSET`, `GETSIGINFO`, `GETEVENTMSG`, `wait4`, `process_vm_readv`) always get a pointer
to a correctly sized local or a Rust slice whose length bounds the transfer.

### `unsafe` inventory (26 blocks, each with a `// SAFETY:` comment; clippy's
`undocumented_unsafe_blocks` is `deny` in this crate)

| Count | Purpose |
| --- | --- |
| 2 | read / clear `errno` (`__errno_location`) |
| 1 | `ptrace` with integer-only arguments (SEIZE, INTERRUPT, ATTACH, DETACH, CONT, SINGLESTEP, LISTEN, KILL, SETOPTIONS, PEEKUSER, POKEUSER) |
| 4 | `ptrace` with an out-pointer: GETEVENTMSG, GETSIGINFO, GETREGSET, SETREGSET |
| 2 | byte views of `UserRegs`/`UserFpRegs` for the regset iovec (bounded by a private marker trait for padding-free integer structs) |
| 1 | `wait4` |
| 4 | `kill`, `tgkill`, `gettid`, `personality` |
| 2 | `process_vm_readv`, `process_vm_writev` |
| 1 | `fork` |
| 9 | the child between `fork` and `execve`: `read` (go byte), `_exit`, `sigprocmask`, `signal` (reset dispositions), `personality` (ASLR), `chdir`, `dup2`, `execve`, and `write`+`_exit` of the error report |

### Launch: fork, wait to be seized, exec

`spawn_paused` forks; the child blocks reading a pipe; the parent `PTRACE_SEIZE`s it (with
`PTRACE_O_EXITKILL` and the tracing options) and writes the go byte; the child resets its
signal mask and dispositions (the Rust runtime ignores SIGPIPE, and ignored signals survive
`execve`), applies `ADDR_NO_RANDOMIZE` if asked, changes directory, installs stdio and
`execve`s. The first stop is `PTRACE_EVENT_EXEC`. An `execve` failure is written (errno) to a
close-on-exec pipe and the child `_exit(127)`s.

Why not `PTRACE_TRACEME`: a TRACEME tracee is not "seized", so `PTRACE_INTERRUPT` and
`PTRACE_LISTEN` would not work and stopping threads would need SIGSTOP and its bookkeeping.
Why not `vfork`/`CLONE_VM|CLONE_VFORK`: the parent is suspended until the child execs, so the
child cannot wait to be seized. The child of a multi-threaded parent may only call
async-signal-safe functions: everything (paths, argv/envp pointer arrays) is prepared before
the fork, and the child code allocates nothing, cannot panic and never returns.

## Threading model: one tracer thread per target

Linux accepts ptrace requests on a tracee only from the thread that attached it. Each
`Target` therefore owns a dedicated tracer thread; every public method sends a closure to
it over a channel and waits for the reply (bounded: deadline + 120 s for run calls, 120 s
otherwise, after which the call fails with `TracerHung`). `Target` is `Send`.

The tracer thread waits with `waitpid(-1, __WALL | __WNOTHREAD | WNOHANG)`. `__WNOTHREAD`
restricts the wait to children and tracees of the calling thread, so a target never reaps
another target's events or the host program's own children (the tests run many targets
and `gcc` concurrently in one process). One known gap: if another thread of the host process
exits, Linux reparents its children to a sibling thread, possibly the tracer thread, which
could then reap them.

## Wait loop and deadlines

The tracer thread polls `waitpid(..., WNOHANG)` with a back-off: about 50 `sched_yield`s
(stops after a single step or an interrupt arrive within microseconds), then sleeps of
10 µs doubling to 1 ms, never past the deadline. When the deadline passes it sends
`PTRACE_INTERRUPT` to every running thread and collects the stops for at most the stop grace
(default 1 s, settable). The call therefore returns at most deadline + grace (+ scheduling
noise) after it started, whatever the inferior does: tight loops, `pause()`, all signals
blocked (`PTRACE_INTERRUPT` is not a signal), threads blocked in system calls (interrupted
and transparently restarted), threads being created (their initial stop is awaited) or
exiting (their exit status counts as stopped; zombies are detected through `/proc`).

Alternatives considered:

- A waiter thread blocked in `waitpid` plus a channel: a blocked `waitpid` cannot be
  cancelled without a signal handler (process-global state a library should not install),
  and only the tracer thread may send `PTRACE_INTERRUPT`, so it cannot be the one blocked.
  `waitpid(-pgid)` scoping fails once the inferior calls `setsid`/`setpgid`.
- `pidfd` + `poll`: a pidfd becomes readable on exit only, not on ptrace stops.
- SIGCHLD + `signalfd`/`sigtimedwait`: requires SIGCHLD blocked in every thread of the host
  process; not something a library can guarantee.

Polling costs at most ~1000 cheap system calls per second while the inferior runs freely,
and adds at most 1 ms of latency to a stop after a quiet period. Measured on the
development host: a 300 ms deadline returns after 300.2-300.4 ms when idle, and after
300.1-324 ms (median 304, 45 samples) with 48 busy-looping processes on 32 cores.

## All-stop bookkeeping

Thread states: `Running`, `Stopped`, `NewPending` (created, initial stop not yet seen),
`Listening` (restarted with `PTRACE_LISTEN` in job-control group-stop), `Zombie` (a leader that
called `pthread_exit`). Engine modes: `Running` (internal stops restart the thread at once),
`Stopping` (every stop stays stopped), `Stepping(tid)` (internal stops of `tid` re-issue the
step), `Killing`.

- **Reporting**: the first reportable event leaves its thread stopped; the engine then
  reaps already-pending statuses, interrupts every other running thread and collects one stop
  from each. Further reportable events found meanwhile (breakpoint hits of other threads,
  signals, exits) go to a queue; `resume` returns queued events one at a time without
  running. On a process exit, queued `ThreadExited` events stay and `Exited` follows them;
  everything else queued is dropped.
- **Breakpoint hits**: SIGTRAP with `si_code == SI_KERNEL` and one of our sites at `pc - 1`.
  The pc is rewound immediately, so a queued hit whose breakpoint is removed is simply
  dropped (the thread re-executes the original instruction).
- **Stale SIGTRAPs**: a thread may report the interrupt stop while the SIGTRAP of an `int3`
  it just executed is still queued (pc already past the `int3`). After every stop-all, each
  thread whose last stop was an interrupt and whose `/proc/<pid>/task/<tid>/status` `SigPnd`
  has SIGTRAP is continued once so the SIGTRAP is taken (no user instruction runs before a
  pending signal is dequeued) and classified while the breakpoint table still matches.
  Measured: 2 occurrences in 300 runs of the "remove the breakpoint while hits are queued"
  test; with this step disabled the same test failed with a stray SIGTRAP (si_code 128).
- **Leftover interrupts**: `PTRACE_INTERRUPT` sent to a thread that is already trapped (not
  yet reaped) stays pending and produces an extra `PTRACE_EVENT_STOP` after the next restart.
  Such stops are recognised (no interrupt outstanding) and swallowed: the thread is
  restarted, or its single step re-issued. Reaping pending statuses before interrupting cut
  them from about 100 to about 0 per 120 hits in the 8-thread test.
- **Step-over**: when resuming, every stopped thread sitting on a site is stepped over it
  alone (int3 lifted, other threads stopped), then the int3 is rewritten. A pending fault of
  that instruction (synchronous SIGSEGV etc.) is delivered with the step; asynchronous
  signals arriving during or pending before the step-over are deferred to the following
  restart, because entering a handler with the instruction unexecuted would make the
  handler's return hit the breakpoint a second time (a test catches that double report when
  the deferral is disabled). Extra deferred signals are re-sent with `tgkill` (their siginfo
  is then that of a `tgkill`).
- **SIGTRAP classification** (`model::classify_sigtrap`): `SI_KERNEL` + site → breakpoint; the
  `#DB` codes read DR6 (then clear it): an occupied slot's bit → hardware breakpoint or
  watchpoint (also when it coincides with a single step), DR6.BS or `TRAP_TRACE`/`TRAP_BRKPT`
  (the step-into-handler report) while stepping → step done, otherwise a stale step trap
  (swallowed); anything else is a genuine SIGTRAP subject to the signal policy.
- **Signal policy**: per signal `stop` and `pass`. Default: stop and pass, except SIGTRAP (stop,
  not passed) and SIGCHLD, SIGALRM, SIGURG, SIGWINCH, SIGPROF, SIGVTALRM, SIGIO, SIGCONT and
  glibc's 32/33 (passed silently). A reported signal becomes the thread's pending signal if
  passed; `set_pending_signal` overrides it.
- **New threads**: `PTRACE_O_TRACECLONE`; a new thread's initial stop may arrive before its
  creator's clone event (kept in an `early` map). The debug registers are written to each new
  thread at its initial stop (clone does not inherit ptrace breakpoints).
- **Group-stop**: a `PTRACE_EVENT_STOP` with a stop signal marks job control; the thread is
  restarted with `PTRACE_LISTEN`, so the process stays stopped until SIGCONT while the
  debugger can still interrupt it.
- **Exec**: the surviving thread takes the leader's id; the thread table, queue, breakpoint
  table and `/proc/<pid>/mem` handle are reset (the kernel flushes ptrace debug registers on
  exec). Breakpoints must be re-inserted by the caller.
- **Fork/vfork**: the auto-attached child's initial stop is collected, our `int3`s are
  removed from its memory (fork), and it is detached; for vfork (shared memory) the
  breakpoints are lifted until `PTRACE_EVENT_VFORK_DONE`. `Forked` is reported.
- **External SIGKILL**: a failure in a run operation (memory or register access vanishing) is
  turned into the process's exit event if the exit status arrives within the grace period.

## Memory

Reads: `process_vm_readv` with one iovec per page (at most 1024 per call), so a fault is
located to the page; unreadable pages are zero-filled and listed in `MemRead::unreadable`.
Falls back to `/proc/<pid>/mem` if `process_vm_readv` is refused. Breakpoint bytes are
replaced by the saved original bytes. Writes: `process_vm_writev`, falling back to
`/proc/<pid>/mem`, which can write read-only pages (code) of a tracee; bytes under a site
update the saved original and the `int3` stays.

## Teardown

`Target::kill` and `Drop` of a launched target: SIGKILL, reap until the leader's exit
(stray stops of unknown ids, such as an unreleased fork child, get SIGKILL too). `detach` and
`Drop` of an attached target: restore every site, clear DR7, `PTRACE_DETACH` every thread
with its pending signal. A launched process cannot be detached (it would remain an unreaped
child of the debugger). If the tracer thread panics, the job loop catches it and runs the
same cleanup; if the tracer thread dies anyway, `PTRACE_O_EXITKILL` kills launched tracees
and the kernel detaches attached ones. If the tracer thread hangs, `Drop` sends SIGKILL from
the caller's thread.

## What can move to the verified core (`ldb-ctl`)

Pure, no I/O, written for that move (`shell/ldb-target/src/model.rs`, `procfs.rs` parsers):

- the breakpoint table: sites with original bytes and owners, internal temporary
  breakpoint, plan/commit of inserts and removals, `patch_read`, `plan_write`/`commit_write`;
- debug-register slots, validation (`plan_hardware`) and the DR7 encoding (`dr7_value`);
- `classify_sigtrap`, `trap_needs_dr6`, `is_synchronous`, `is_stop_signal`;
- the signal policy table and its defaults;
- the event queue and its pruning rules (`drop_breakpoint`, `drop_temp`, `drop_thread`,
  `retain_thread_exits`, `take_thread`);
- page splitting of reads and range merging;
- the `/proc` parsers (maps, stat state, auxv, `SigPnd`, `TracerPid`) and `SignalInfo::from_raw`.

They use `BTreeMap`, `VecDeque`, `Vec` and iterator closures, which the Aeneas rules
(PRD 7.3) would require rewriting with fixed arrays and loops. The next candidate is the
per-thread state machine of `engine::dispatch` (status + thread state + mode → action),
which today interleaves decisions with ptrace calls; it would have to be split into a
"decide" function returning requests (restart with signal, single-step, read registers,
read DR6, ...) in the style of `ldb-expr`.

## Tests

`cargo test -p ldb-sys -p ldb-target`. The C inferior (`tests/inferiors/inferior.c`, one
binary with many modes) is compiled by the harness with `gcc -g -O0 -no-pie -pthread` into a
per-process directory under `CARGO_TARGET_TMPDIR`; tests return early (pass) if gcc is
missing. Every test body runs under a hard timeout (`common::with_timeout`). gdb is used as an
oracle (D3) in `tests/gdb.rs` and skipped if absent. `LDB_STRESS_ITERS` and
`LDB_REMOVE_ITERS` scale the stress tests; `LDB_STATS=1` prints engine counters.

- `ldb-sys` (8): struct sizes and offsets (including `offsetof(struct user, u_debugreg)` by a
  mirror struct); wait-status decoding; a live cross-check on a seized `true(1)` at its exec
  stop (exec event siginfo; `orig_rax == 59`; GETREGSET vs PEEKUSER for rip/rsp/eflags; cs/ss;
  default FCW 0x37f and MXCSR 0x1f80; XSAVE legacy area equals NT_PRFPREG; XMM and GPR write
  round trips; DR0 round trip and EIO just below `u_debugreg`; `process_vm_readv` vs
  `/proc/pid/mem`; EFAULT on unmapped and on read-only writes; tgkill); exec failure report;
  ASLR personality in the child.
- `ldb-target` unit (14): DR7 encoding, hardware slot checks, shared sites, read/write
  patching, SIGTRAP classes, synchronous signals, policy defaults, queue pruning, page chunks,
  siginfo interpretation, `/proc` parsers.
- `tests/basic.rs` (22): exit codes; launch failure; exit by signal; breakpoint hit count and
  arguments in a loop; registers, return address, xmm0 and XSAVE at a breakpoint, register
  writes changing the program's result; 24 breakpoints with removal (before and at hit,
  shared sites); 100 hits of one breakpoint (hardware, then software); 100+ single steps each
  checked against `ldb_x86::decode`/`flow`; step-over-call including recursion; memory round
  trip on data and on read-only text with a breakpoint inside the written range; unreadable
  memory (end of mapping, unmapped, multi-page); watchpoint address and pc; 4 debug-register
  slots; SIGSEGV fault address then death by SIGSEGV; SIGUSR1/SIGINT pass-through, nostop and
  suppression; exec; fork and vfork with a breakpoint executed by the child; maps, auxv,
  exe, thread list; ASLR on/off; SIGKILL from outside while stopped and while running; cwd,
  environment and stdout redirection.
- `tests/threads.rs` (18): 8 threads x 40 hits of one breakpoint, each hit exactly once and in
  order per thread; 16 threads, all stopped at every hit; thread storm with breakpoint
  (240 hits); 300x8 storm under 2 ms deadlines, every thread stopped at every stop; thread
  events (20 created, 20 exited); a thread blocked in `read()` during 20 hits; deadlines on
  `while(1)`, `pause()`, all signals blocked (spinning and sleeping), 6 spinning threads, and
  single-step deadlines; a zombie leader; 25-iteration stress; breakpoint removal with queued
  hits; watchpoint on threads created later; SIGALRM every 100 us plus SIGUSR1 racing with
  step-overs; exec from a non-leader thread; SIGSTOP/SIGCONT job control.
- `tests/attach.rs` (3): attach to a 5-thread process, breakpoints, detach (explicit and by
  drop) three times, the process keeps running and printing; deadline and watchpoint while
  attached, DR7 cleared after detach; attach errors.
- `tests/gdb.rs` (3): rip, the six argument registers, rsp, rbp, fs_base, cs, ss and code
  bytes at a breakpoint equal gdb's (the inferior is launched with the exact environment gdb
  reports, so the stack layout matches); SIGSEGV fault address, pc and rsp; xmm0, MXCSR, and
  the pc after a watchpoint trigger.
- `tests/cycles.rs` (1): 200 launch/kill cycles in six variants (drop at exec, kill after a
  deadline, kill at a breakpoint with threads, run to exit, panic in the owner, SIGKILL from
  outside while running): no child process or zombie after any cycle, same number of file
  descriptors and threads at the end.

## Known limitations and TODOs

- Forked children are detached, not followed as separate targets.
- During a vfork, breakpoints are lifted for every thread of the parent (other threads can
  run through them unreported) until `VFORK_DONE`.
- `exec` clears all breakpoints; re-inserting them (by symbol) is the caller's job.
- No `PTRACE_O_TRACEEXIT`: a thread's exit is seen only once it is reaped. A thread exit that
  races with the process exit is reported before `Exited`.
- Breakpoint conditions (F-21) are not evaluated here; the probe engine is to resume when a
  condition is false.
- No syscall stops, no seccomp events, no 32-bit inferiors, no non-x86-64.
- Hardware watchpoint length must be 1, 2, 4 or 8 and aligned; no range watchpoints.
- A `resume` that cannot stop a thread within the grace period (a thread in uninterruptible
  sleep) returns `DeadlineExpired` listing it as unresponsive; that thread is not stopped,
  which breaks the all-stop invariant for it until it stops.
- `clone()` without `CLONE_THREAD` and without `CLONE_VFORK`/SIGCHLD semantics is treated as a
  thread.
- The run loop polls (see above); an asynchronous API (start a run, return, wait later) is
  for the daemon to build on top: today every run call is synchronous with a deadline.
- The internal per-thread state machine (`engine::dispatch`) is not yet split into pure
  decisions; it is the main block of untested-by-construction logic.

## Test runs (2026-12-02)

- `cargo test --workspace`: passes (about 57 s).
- `cargo test -p ldb-sys -p ldb-target` (70 tests): 13 consecutive runs idle, 5 runs with 48
  busy loops on 32 cores, 3+3 runs of 3 concurrent suites under that load: no failure after
  the fixes below.
- Flakes found and fixed: `thread_events_reported` lost thread exits under load (exits
  collected in the same stop pass as the process exit were dropped with the queue; now kept
  before `Exited`). Bugs found by tests and fixed: double report of a breakpoint hit when an
  asynchronous signal arrived during its step-over; `resume` after an external SIGKILL of a
  stopped process failed with an I/O error instead of reporting `Killed`.
