# Shell notes: `ldb-sys` and `ldb-target`

Status: 2026-12-02. These two crates are the first of the unverified shell (PRD 7.1, 7.2).
They are not translated by Aeneas and are not listed in `core/GATED`. Their only evidence
of correctness is their tests; this file records the design those tests exercise.

## Crates

| Crate | Contents | `unsafe` |
| --- | --- | --- |
| `shell/ldb-sys` | Hand-declared glibc symbols, `#[repr(C)]` kernel structs, safe wrappers returning `Result<_, Errno>` | yes: 41 blocks and 2 `unsafe impl`, the only crate allowed (own `[lints]`, does not inherit `unsafe_code = "forbid"`) |
| `shell/ldb-target` | ptrace backend for one Linux x86-64 process, all-stop | none (inherits the workspace lints) |
| `shell/ldb-session` | The debug session behind `ldbd`: symbol index per module, unwinding, variables, commands, output under a budget, journal, protocol, client | none |
| `shell/ldb` | The `ldb` and `ldbd` binaries (thin `main`s) and the end-to-end tests | none |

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

### `unsafe` inventory (41 blocks and 2 `unsafe impl`, each with a `// SAFETY:` comment; clippy's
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
| 3 | the daemon: `setsid`, `pthread_sigmask` (`block_signals`), `sigwait` (`wait_signal`) |
| 8 | `open_pty`: `grantpt`, `unlockpt`, `ptsname_r` and reading its result, `tcgetattr` and its result, `cfmakeraw`, `tcsetattr` |
| 4 + 2 impls | `Mmap` (2026-12-05): `mmap(PROT_READ, MAP_PRIVATE)` of a whole file, the `&[u8]` view of the live mapping, `madvise` on a clamped page range, `munmap` on drop; `Send`/`Sync` (read-only, owned mapping) |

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

Both sides spin for 200 µs before blocking (2026-12-05, for experiments): the caller polls
the reply channel, the tracer thread polls the job channel after each job. Waking a thread
blocked on a channel cost 55 µs per round trip on the WSL2 development host (0.5 µs when
both spin), more than the ptrace stop itself; a probe hit is one `resume_regs` call (the
resume and the hit thread's registers in one job). `examples/hit_bench.rs` measures a hit:
43 µs with a debug-register breakpoint, 87 µs with a software one, against 37 and 74 µs for
the same cycle written directly in C (one stop, or two with the step over the original
instruction). Idle, the threads block after 200 µs as before.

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

- `ldb-sys` (11; 8 before the daemon changes below): struct sizes and offsets (including `offsetof(struct user, u_debugreg)` by a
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
- `tests/threads.rs` (19, with `interrupt_flag_ends_run`): 8 threads x 40 hits of one breakpoint, each hit exactly once and in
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
- Breakpoint conditions (F-21) are not evaluated here; experiments (`ldb-session`'s
  `experiment.rs`, the `ldb-probe` engine) evaluate them and resume when false.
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

## Changes for the daemon (2026-12-04)

The session daemon (`shell/ldb-session`, `docs/cli.md`) needed four things from the two
crates below it; all existing tests still pass, and each addition has its own test.

`ldb-sys`:

- `setsid()`: `ldbd` leaves the client's session and process group, so a terminal or a
  tool harness ending the client's group does not signal it.
- `block_signals(&[sig])` (`pthread_sigmask(SIG_BLOCK)`) and `wait_signal(&[sig])`
  (`sigwait`, retried on `EINTR`): `ldbd` blocks SIGTERM/SIGINT/SIGHUP in `main` before any
  thread exists (threads inherit the mask) and one thread takes them synchronously, so
  shutdown (kill a launched inferior, detach an attached one, remove the socket) runs as
  ordinary code, not in a signal handler. The child of `spawn_paused` already resets the
  mask before `execve`, so the inferior starts with no signal blocked.
- `open_pty()`: a pseudo-terminal pair in raw mode (no echo, no `\n` -> `\r\n`), master
  non-blocking, both close-on-exec. The inferior's stdout and stderr are the slave, so its C
  library line-buffers them as on a terminal (with a plain file, output printed just before
  a crash stayed in a stdio buffer and was lost); a daemon thread copies the master to
  `output.log`, and stop reports drain it first.
- Tests: `block_and_wait_signal` (a signal blocked and sent to one thread is taken by
  `wait_signal`; bad signal numbers are `EINVAL`), `setsid_reports_errors` (a process
  group leader gets `EPERM`; the success path is checked by the daemon test that `ldbd`'s
  session id is its pid), `pty_pair` (bytes pass unchanged, the master is non-blocking,
  closing the slave makes the master fail with `EIO`).

`ldb-target`:

- `Target::interrupt_flag() -> Arc<AtomicBool>`: while the flag is set, run calls
  (`resume`, `step`, `step_over_call`) end as if their deadline had passed (every thread
  stopped, `DeadlineExpired`), within about a millisecond plus the stop grace. The engine
  checks it in the two wait loops (`run_until_event`, `step_thread`) next to the deadline;
  it never clears it, the owner does (the session clears it before marking itself busy, so
  an `ldb interrupt` cannot be lost between the two). This is `ldb interrupt` and the
  daemon's shutdown during a run. Test: `threads::interrupt_flag_ends_run` (a 60 s resume
  on 4 spinning threads ends ~200 ms after the flag is set with every thread stopped; once
  cleared, the next resume honours its own 300 ms deadline).

## The daemon and the client (`ldb-session`, `ldb`)

Design notes; the command reference and the output rules are in the operator's manual
(`docs/cli.md`, the start page, and its topics in `docs/cli/`).

- **Locks.** The session (`Shared::sess`) and the target (`Shared::target`) are locked
  separately. A control command marks the session busy under its lock, then takes the
  target lock for its whole run and takes the session lock only briefly (to handle a
  breakpoint hit or a library load). Read commands hold the session lock and only *try* the
  target lock; while a run holds it they answer from the last stop's snapshot (every
  thread's registers, backtraces computed at that stop). The target lock is never waited
  for while the session lock is held, so the two cannot deadlock.
- **Stops are snapshots.** Each stop records every thread's registers and, eagerly, the
  event thread's backtrace (256 frames), so a concurrent `bt` during the next run has
  something to show. Frame ids are scoped to their stop (`e7.t2.f3`).
- **Internal breakpoints.** `_dl_debug_state` in the dynamic loader (found by its symbol)
  stops the process at each library load: the module list is re-read from
  `/proc/<pid>/maps` (a module is an offset-0 mapping with an executable mapping of the same
  file inside its load range; other mappings of a file, such as a sanitizer reading it, are
  ignored), pending breakpoints are resolved in the new modules, and the run continues
  without a round trip. `finish` and `until` use temporary breakpoints checked against the
  thread and its stack pointer, so recursion does not stop early.
- **Symbols.** Each module's index is a file read in place (see "Symbol index: split
  DWARF and the disk cache" below): units scanned in parallel with ldb-symbols, tables
  sorted, encoded and cached by build ID, lookups done in place by ldb-symbols. Breakpoint addresses for
  `file:line` and after a function's prologue come from ldb-scope; variables from ldb-scope,
  ldb-expr and ldb-fmt (`vars.rs`). ldb-fmt's elision handles (`#H`) are replaced in the
  output by session handles `#vN`, each remembering the module, unit and (for values not
  in memory) the value's bytes, so `ldb more vN` can resume the rendering.
- **Daemon lifetime.** The client starts `ldbd --session NAME` with its standard streams on
  `daemon.log`; `ldbd` takes `flock` on `<dir>/lock` for its whole life (retrying for 2 s,
  as a client checking for a stale socket holds it for an instant), so a crashed daemon's
  lock is released by the kernel and the next client removes its socket under the lock and
  starts a new daemon. A launched inferior dies with its daemon in any case
  (`PTRACE_O_EXITKILL`).

## Symbol index: split DWARF and the disk cache (2026-12-05)

`shell/ldb-session`: `dwo.rs` (finding split units), `build.rs` (writing an index file),
`cache.rs` (the file format and the cache directory), `index.rs` (queries, read in place);
`ldb-sys` gained `Mmap`. ELF files (binaries, `.dwo`, `.dwp`) are mapped, not read.

### Split DWARF

- **Finding the units.** `build::plan` reads the root of every unit of `.debug_info` (the
  first record of the ldb-symbols scan): a skeleton has `UF_NEEDS_DWO`, its `dwo_name`,
  `comp_dir` and DWO id. A `<binary>.dwp` package is used for every DWO id its
  `.debug_cu_index` lists (versions 2 and 5, parsed in the shell: `dwo::parse_dwp_index`);
  otherwise the `.dwo` path is the name if absolute, else under the compilation directory
  (relative to the binary's directory when the compilation directory is relative: GN and
  Chromium record `.`), else in the binary's directory, else its file name there. Each
  file found is opened (in parallel) and its split compile unit's DWO id (v5 header, or
  `DW_AT_GNU_dwo_id`) must equal the skeleton's. Outcomes per skeleton: from a `.dwo`, from
  the package, not found (paths tried), another DWO id, unreadable; `open` reports the
  failures with up to two examples, and the code of those units keeps its ELF names and
  line tables.
- **Domains and virtual offsets.** Index records hold section offsets (DIEs, units,
  strings) and every `.dwo` numbers its sections from 0, so each split unit (a whole
  `.dwo`, or one CU's contributions inside a package, every package section sliced to the
  contribution) gets a range of *virtual* offsets after the binary's own section and the
  units before it: DIE `d` of domain `k` is `info_base[k] + d`, string `s` of a file's
  `.debug_str.dwo` is `str_base[file] + s`. The scan runs on the domain's real sections
  (`.dwo` info/abbrev/str/str_offsets/loc(lists)/rnglists, the binary's `.debug_addr`, and
  the binary's `.debug_ranges` sliced from the skeleton's `DW_AT_GNU_ranges_base`, which
  ldb-symbols and ldb-scope do not add themselves) and bases from
  `UnitBases::with_skeleton`; its records are then moved to virtual offsets
  (`build::relocate`). `SplitMap` maps back: `UnitIdx` builds a unit's `Resolver` over the
  domain's sections in local offsets for ldb-scope and ldb-fmt (`vars.rs` converts DIE
  offsets and ldb-fmt's `Unit`/`UnitOf` requests by the domain base), and
  `SymIndex::name_bytes` resolves virtual name references through the mapped file. Split
  compile units get their skeleton's `stmt_list`, `comp_dir` and base address, so line
  tables (in the binary's `.debug_line`) and call-site files work unchanged.
- **GNU DWARF 4 split units** carry `DW_AT_GNU_dwo_name` like their skeleton; ldb-symbols'
  scan (2026-12-05) takes a unit for a skeleton only when it also has no children, so the
  split unit of a `.dwo` file is walked (core test `gnu_split_unit_is_not_a_skeleton`).
- **Pruning.** Each split unit (it repeats every header's declarations) keeps the code
  ranges inside the binary's executable segments (copies the linker discarded have address
  0), the functions with code, the variables with static addresses, and the
  declarations, abstract instances and scopes those refer to (specification, origin,
  scope, transitively); other declarations and types are dropped (no command looks them
  up by name; values read types from the `.dwo` directly). d8 (symbol_level 2): 1.38 M
  entities kept.
- **Name hashes.** The core's `hash::entity_hashes` reads names through one
  `NameSections`; split names live in many files, so `build::entity_hashes_with` repeats
  its fold with a name resolver. A test checks it equals the core function on every
  entity of a C++ program and of the test executable (Rust).
- **Line-tables-only builds** (`-gmlt`, Chromium `symbol_level=1`, all the d8 builds found
  on the host except the one built for this work): functions are named without namespaces
  or classes; the shell qualifies them from the mangled ELF symbol at the function's entry
  (`index::mangled_components`, plain nested names only), a qualified `break` falls back to
  matching mangled symbol names, and `args`/`locals` say the unit has no variables.

### The index file and the cache

- **Layout** (`cache.rs`): a 4096-byte header (magic `LDBINDEX`, format = shell layout
  version << 8 | ldb-symbols `FORMAT_VERSION`, file size, build ID, digest of the split
  files, a directory of up to 32 tables {id, record size, offset, length, checksum}, FNV-1a
  checksum of the header), then the tables, each on a 64-byte boundary: units,
  unit ranges, entities, inlined calls, code ranges by address and by DIE, line
  sequences, ELF symbols, names, type signatures (ldb-symbols' fixed-size codec, searched in
  place by `ldb_symbols::lookup`), inlined copies by origin and template names (16-byte
  shell records), split domains and files (paths, stamps, virtual bases), and the build
  statistics as JSON.
- **Key**: `<build ID>-f<format>-<digest>.idx` under `$LDB_INDEX_CACHE` (default
  `$XDG_CACHE_HOME/llmdbg/index`, else `~/.cache/llmdbg/index`; `off` disables). The digest
  covers each skeleton's DWO id and its `.dwo` path, size, mtime and inode (or the
  package's), computed at every open by the plan (about 5 ms for d8's 1,627 skeletons), so a
  rebuilt `.dwo` gives a new entry; older entries of the same build ID are removed when a
  new one is written. A file without a build ID is indexed into an unlinked temporary file.
- **Validation on open** (always): size, magic, format, header size, file size, header
  checksum (any single-byte change of the header is detected), build ID, digest; each
  table: known id, record size, 64-byte alignment, inside the file after the header, a whole
  number of records, no duplicates, all present; the first and last record of each record
  table must decode; split domains must name listed files. `LDB_INDEX_VERIFY=1` adds every
  table's checksum and sort order (`ldb_symbols::lookup::is_sorted`), which reads the
  whole file (about 1 s per GB) and so is not done by default (N-2). Lookups validate every
  record they decode. A file that fails is removed and rebuilt; `open` notes it.
- **Writing**: built into `.<name>.tmp.<pid>.<n>` in the cache directory, `fsync`ed, renamed
  over the final name, under an exclusive `flock` of `<name>.lock`; a second builder of the
  same entry waits on the lock and then loads the first one's file. A split `.dwo` read
  later is checked against the indexed size/mtime/inode before it is mapped.
- **Memory**: records are collected per thread and each thread sorts its own (runs);
  tables are k-way merges of the runs written in place into the output (one thread per
  table). Over `LDB_INDEX_MEM_MB` (default 2048) of held records, runs are written to
  unlinked spill files and merged from their mappings; a test builds the same index with a
  1-byte budget (every unit spilled) and compares every table byte for byte. Each `.dwo`
  is mapped while it is scanned and unmapped after.

### Measurements (2026-12-05, release build, 32 threads)

The machine was shared with other agents (load average 4.8 to 11 during the runs, 19 GB,
files in the page cache). "Cold" is the first open with an empty cache directory (index
built and written); "warm" a new daemon opening the same binary. Peak RSS is `VmHWM` of
`ldbd` after the open (it counts the mapped file pages the build touched).

| Binary | Split units | Cold open | Peak RSS | Index file | Warm open | `break` name / `file:line` |
| --- | --- | --- | --- | --- | --- | --- |
| d8, symbol_level 2 (out/ldb-g2; 2.2 GB of .dwo) | 1627/1627 | 2.4-4.0 s | 2.1 GB | 1001 MB | 12-17 ms, 19 MB | 3 ms / 107 ms |
| d8, symbol_level 1, DCHECKs (out/dck) | 1464/1464 | 1.8-2.6 s | 2.0 GB | 1038 MB | 10-16 ms, 12 MB | 16 ms / 19 ms |
| d8, symbol_level 1, ASan (v8 out/asan) | 1441/1441 | 2.0-2.2 s | 1.9 GB | 1031 MB | 10-16 ms | 14 ms / 17 ms |
| d8, chromium out/sbxdc | 1781/1781 | 1.8 s | 1.9 GB | 929 MB | 13-19 ms | 15 ms / 25 ms |
| d8, chromium out/asan_d8 | 1709/1709 | 2.1 s | 2.0 GB | 1175 MB | 13-18 ms | 16 ms / 23 ms |
| d8, chromium out/sbxd8 | 1760/1760 | 1.2 s | 1.2 GB | 641 MB | 13-18 ms | 11 ms / 20 ms |
| d8, prebuilt ASan (3 builds; no .dwo shipped) | 0/1662-1715 (not found) | 0.3 s | 0.2 GB | 43-51 MB | 9-14 ms | 15 ms / 20-25 ms |
| vmlinux.unstripped, mainline KASAN (1.2 GB) | none | 1.4 s | 1.0 GB | 671 MB | 18-24 ms, 175 MB | 3 ms / 47 ms |
| vmlinux, 6.12 LTS KASAN (907 MB) | none | 2.6 s | 1.5 GB | 942 MB | 36-41 ms, 232 MB | 4 ms / 64 ms |

At the d8 crash (`docs/examples/d8-crash.txt`): `run` to the crash 77 ms (symbol_level 2) and
211 ms (dck); `bt` 3-4 ms (21 frames, 2.6 KB, about 850 tokens) on symbol_level 2 and 18
ms on dck (where each frame's unit is checked for variables). PRD targets: N-1 (cold d8
index under 60 s on 32 threads) met with a wide margin; N-2 (warm open under 1 s) met;
N-3 (under 4 GB while indexing) met at about 2.1 GB, of which the mapped files are a
part, with the spill path untriggered at the default budget.

Eager or lazy loading of the split units: an index of the skeletons alone (the binary's
own units; measured on the prebuilt d8 builds, whose `.dwo` files are absent) takes 0.3 s;
scanning one split unit costs 35 ms of CPU on average (d8 symbol_level 2: 1,627 units,
61.8 M DIEs in 1.8 s on 32 threads, 12.8 M unreferenced declarations and 3.1 M discarded
code ranges pruned, 1.05 GB of records at the peak). Lazy loading would make the first
`bt` pay 35 ms per frame's unit and a name lookup (`break v8::...`) needs every unit's
names anyway; with the cache, the eager parallel build is paid once per build ID, so it
was chosen.

### Tests

- `ldb-sys`: `mmap_reads_the_file_and_unmaps_on_drop`, `mmap_empty_missing_and_unlinked`,
  `mmap_shared_between_threads`.
- `ldb-session` unit: header round trip, every header byte flipped (3 patterns) refused,
  directories with a valid checksum but bad entries refused, hashes; `.dwo` candidate
  paths; package indexes (v5, v2, empty, truncated); mangled names.
- `ldb-session/tests/index_cache.rs` (g++): shell name hashes equal core hashes; a cached
  index answers exactly as a freshly built one (names, addresses, lines, inline chains,
  file:line) and builds are deterministic; every header byte corrupted refused, truncation,
  a broken record, a corrupt entry rebuilt; another binary's build ID refused; a rewritten
  `.dwo` gives a new entry and the old one is removed; 8 concurrent builders end with one
  file and no temporary files; a spilled build writes the same tables.
- `ldb/tests/split.rs` (gcc, clang, gdb, dwp, llvm-dwp): eight builds (gcc and clang, -O0
  and -O2, DWARF 4 and 5, `-gdwarf64`, GNU `dwp` and `llvm-dwp` packages): `open`
  resolution; stop pc, frames, arguments, `args`, main's `locals` and `print` against gdb
  (values against gdb on the same program built without `-gsplit-dwarf`: gdb 17 reads
  clang's split DWARF 5 location lists as `<optimized out>`); `break func` and `break
  file:line` stop pcs against gdb; C++ qualified names and `this`; a missing and a
  mismatched `.dwo` reported.
- `ldb/tests/transcripts.rs` `d8_crash_transcript`: gated by `LDB_D8`; with
  `LDB_WRITE_TRANSCRIPTS=1` writes `docs/examples/d8-crash.txt`:
  `LDB_D8=/path/to/out/<dir>/d8 LDB_WRITE_TRANSCRIPTS=1 cargo test --release -p ldb --test transcripts d8`.

## The live viewer's daemon side (2026-12-05)

PRD section 5.8 (F-80 to F-84, F-87); wire format, snapshot schema and the hub handshake in
`docs/viz-protocol.md` (normative for both sides); the hub itself is `shell/ldb-viz`.

- **Modules.** `observe.rs`: the event bus (`Obs`, a cheap handle kept in `Session` for
  the hooks and in the daemon's connection handlers), `observe.sock`, `events.jsonl`, the
  output and heartbeat ticker, and the hooks (`sync`, `on_busy`, `on_run_start`,
  `on_run_exit`, `on_process_gone`, `on_stop`, `on_note`). `snapshot.rs`: the snapshot
  builder. `inspect.rs`: pointer annotation (`Annotator`, `annotate`), the faulting
  operand (`fault`) and system calls (`syscall`), shared by the stop report and the
  snapshot and meant for more CLI use. `viz.rs`: `ldb viz` in the client.
- **Hook points** (one line each): `daemon::handle` (`arrival` first, `command.start`
  before the command, `command.end` and `after_answer` after the answer is written),
  `commands::finish` (`sync`: state, breakpoint table, module list and new program output,
  each published only when it changed), `commands::control` (`on_busy`), `cmd_note`,
  `exec::new_process`, `exec::process_gone`, `exec::record_stop`, `exec::sync_process`.
  `Response` carries `cut` (the renderer counts cuts in `Handles::cuts`).
- **Publishing never waits.** `Obs::emit` serialises the event once, then under the bus
  lock appends it to the ring (4,096 events, 64 MiB), writes it to `events.jsonl` (a
  regular-file append; capped at 64 MiB, then one `capped` line and nothing more) and
  pushes it onto each subscriber's queue. A queue that would pass 1,000 events or 4 MiB
  drops its subscriber (`shutdown` of the socket). Each subscriber has a writer thread that
  writes with non-blocking writes, backing off up to 50 ms while the socket is full, and
  never takes the bus lock while writing. After the subscription line nothing is read from
  the socket. Lock order: session, then bus, then a subscriber's queue; the bus lock is
  never held while waiting for anything else.
- **Snapshots.** Built only while a subscriber is connected, by the thread that has just
  written a command's answer (or by a new subscription), for the current stop if it has
  none yet, and only when no control command runs (the target lock is only tried). The
  builder holds the session lock, polls an arrival counter that `daemon::handle` bumps
  before reading each request, and gives up between steps when it changes; the stop keeps
  its "no snapshot" mark and the build is tried again after the next answer. Phase 1
  computes the backtraces (cached in the stop, as `bt` would); phase 2 reads registers,
  stack words, code, source and variables through one page cache (`LiveMem`) and one
  annotation cache. Nothing in it writes to the process, resumes it or touches
  breakpoints; value handles are stripped instead of registered, so a watched session
  answers the agent exactly as an unwatched one. Building one takes 1 to 4 ms for the
  examples (`ms` in the snapshot), 17 to 38 KB of JSON.
- **Frame 0 has one name.** `Session::describe_stop_pc` names a stopped thread's pc with
  the inline-level rule of `display_frames` (gdb's: an inlined call starting exactly at the
  pc is not entered yet, unless a breakpoint of this stop names it; `keep_names` gives
  those). The stop headline (every kind, not only breakpoints), `regs`, `threads`, the
  deadline report's thread list, the `stop` event and the snapshot use it; `info` and
  `mem` still describe addresses as such. Before, `regs` at the inventory example's
  breakpoint on `restock` said `hash [inlined in main] (inventory.c:21)` while the report
  said `restock [inlined in main] (inventory.c:49)`.
- **Fault line.** For SIGSEGV and SIGBUS, `inspect::fault` decodes the instruction at the
  pc with ldb-x86 (`memory_operand`, `mem_access`), evaluates base + index * scale + disp
  (RIP-relative, 32-bit addressing, FS/GS bases) with frame 0's registers, and also knows
  the implicit stack and string operands (push/call write `[rsp-0x8]`, pop/ret read
  `[rsp]`, `stos`/`lods`/`movs`) and `moffs`. A pc outside executable memory is an
  `execute` fault at the pc. The crash report prints it as its second line.
- **Test hooks** (environment of the daemon, for tests only):
  `LDB_VIZ_SNAPSHOT_DELAY_MS` (a slow build that still gives up when a command arrives),
  `LDB_VIZ_RING_EVENTS`, `LDB_VIZ_QUEUE_EVENTS`, `LDB_VIZ_FILE_CAP` (smaller limits).
- **Tests.** `ldb/tests/observe.rs`: every event type and every snapshot part checked
  against the field tables of `docs/viz-protocol.md` (parsed from the document), with our
  parser and Python's, also over the recorded fixtures; replay from `since` and resync
  after the ring overflows; a lagging subscriber dropped and reconnecting; command latency
  with and without a subscriber that never reads (`LDB_VIZ_LATENCY_ROUNDS=20` for a
  longer run); snapshots need a subscriber and leave the target unchanged (CLI views,
  `/proc` thread states and context-switch counts compared before and after);
  abandonment; bytes written to `observe.sock` ignored; the file cap; the snapshot at the
  inventory crash equal to `regs`, `regs --frame f2`, `bt --full`, `mem $rsp 256`,
  `locals`, `args`, `disas` and the crash report; frame 0 named alike by the report, `bt`,
  `regs`, `threads`, the snapshot and gdb; `ldb viz` against a stand-in hub that follows
  the handshake. `LDB_WRITE_VIZ_FIXTURES=1 cargo test -p ldb --test observe fixtures`
  rewrites `docs/examples/viz/{crash,hang}-triage.events.jsonl`.

## The live viewer's hub (`ldb-viz`, 2026-12-05)

The hub half of PRD section 5.8 (F-85 to F-88): one process per user and base directory
that finds every session, folds its events (`docs/viz-protocol.md`) into state, and serves
a read-only page over loopback HTTP with one Server-Sent Events stream. Standard library
only and no `unsafe` (workspace lint); `ldb-sys` is used only for its existing `setsid`,
`block_signals` and `wait_signal` wrappers. Modules: `base` (base directory as `ldb`
resolves it, tokens, private files), `json`, `fold`, `hub`, `source`, `http`, `server`,
`fixture`; the page is `shell/ldb-viz/ui/index.html`, embedded with `include_str!`.

- **Discovery and subscribers.** Once a second the hub lists `<base>/*/` (valid session
  names only). A directory with an `observe.sock` that accepts gets one subscriber thread:
  the first time, the hub folds that directory's `events.jsonl` first (so commands from
  before the hub started are there), then sends the one subscription line
  `{"v":1,"since":N,"daemon":"<id>"}` with the last `seq` and daemon id it folded, and reads
  lines (up to 4 MiB each; the protocol promises 1 MiB). When the stream ends the thread
  reconnects at once (a daemon drops a subscriber that fell behind); if the socket no
  longer accepts, the session is closed. On a `resync` the hub folds the gap from
  `events.jsonl` before the resync's copies, so a hub that fell behind loses nothing unless
  the file is capped. A directory without a live daemon whose `events.jsonl` was not read
  is folded from it as history (closed). Nothing but the subscription line is ever written
  to a daemon socket (a test counts the bytes the fake daemon receives afterwards: 0).
- **Sessions.** One entry per daemon life, `"<name>~<daemon>"`: a restarted daemon is a
  new entry and the old one stays listed, closed. Events are folded at most once (`seq`
  per life; `seq` 0 marks `hello`, `resync`, `heartbeat`, `capped`); after a `resync` the
  copies with older `seq` are folded too (all idempotent). A `state: closed` ends a life.
- **Folded state.** Per session: header (hello, latest state and heartbeat, status
  live/reconnecting/closed, source live/history/replay, counts), runs (start and end
  data), every stop (up to 10,000) with the command that produced it (the `busy` control
  command of the latest state, else the newest running one), the last 2,000 commands
  (start and end data; each knows the stop it was issued at and the stops it produced),
  the last 50 snapshots (stored as their JSON text), breakpoints, modules, the last 2,000
  output events, the last 500 notes. Two trees as data: the execution tree (before any
  run, then runs, their stops, `via` command and the commands issued at each stop; in
  `/state`; a stop's command is the `command` its `stop` event names, inferred only for
  recordings made before that field) and the explored paths (every unwound thread's backtrace of every stop with a
  snapshot, frames below `main` left out, merged outermost-first by function, place and
  inline flag, with counts, the lines seen and the stops ending there; a backtrace cut by
  the frame limit hangs under a `...` node). Paths are updated when a snapshot arrives, so
  they keep counting stops whose snapshots were evicted.
- **Browser messages.** Each change produces messages (`session`, `run`, `stop`,
  `command`, `snapshot`, `paths`, `breakpoints`, `modules`, `output`, `note`, and `replay`
  in fixture mode), each `{"s": session id, ...}`. They get the hub's own sequence number
  and are kept, already framed as SSE text (`id:`, `event:`, `data:`), in a ring of 8,192
  frames or 48 MiB. A stream starts with `retry: 1000` and `hello {hub, seq, resume}`
  (no id); then, if `Last-Event-ID` (or `?since=`, which the page uses when it reconnects
  by itself) is still in the ring, the frames after it, else one `reset` frame with every
  session in full (no snapshots but the newest per session) whose id is the current
  sequence. The page also compares `hello.hub` (a random instance id) so that ids from a
  restarted hub are not taken for its own.
- **Slow browsers.** A stream is a cursor into the ring: its connection thread copies at
  most 512 frames or 2 MiB under the hub lock, then writes them without it, with a 10 s
  write timeout. Intake (subscriber threads) only appends to the ring and wakes the
  streams, so it never waits for a browser. A stream whose cursor falls out of the ring is
  closed; the browser reconnects and gets the missed frames or a `reset`. A test publishes
  80 MB of snapshots with a client that never reads: the hub keeps ingesting (all 800
  events folded in about 0.4 s), a reading client gets every snapshot, and the stuck one
  is closed after about 3 MB.
- **HTTP.** HTTP/1.1, one request per connection (`Connection: close`), a thread per
  connection, at most 64 at once (503 beyond). The head must arrive whole within 5 s
  (408; a slowloris sending a byte at a time is cut at the deadline) and within 8 KiB and
  64 header lines (431); malformed request lines, absolute or `*` targets, bad
  percent-encoding, folded or control-character headers, two `Host` headers, or any body
  (`Content-Length` other than 0, `Transfer-Encoding`) get 400. Then, in order: `Host`
  must be `127.0.0.1:<port>` or `localhost:<port>` (else 403, against DNS rebinding);
  the method must be `GET` (else 405 with `Allow: GET`; `HEAD` included); the token
  (128 bits from `/dev/urandom`, 32 hex digits, compared in constant time) must come in
  `?token=` or in the cookie `ldbviz_<port>` (else 403). A token in the URL sets that
  cookie (`Path=/; HttpOnly; SameSite=Strict`); the page then removes the token from the
  address bar with `history.replaceState`. Routes: `/` (the page; `?fixture=` only with
  `--fixture`), `/api/v1/sessions`, `/api/v1/sessions/{id}/state`,
  `/api/v1/sessions/{id}/snapshots/{event}`, `/api/v1/stream`, `/api/v1/fixtures`
  (fixture mode); anything else 404. Every response has `X-Content-Type-Options:
  nosniff`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`, same-origin
  CORP/COOP, `Cache-Control: no-store`, no CORS header, and a CSP: the page gets
  `default-src 'none'; script-src 'nonce-N'; style-src 'nonce-N'; connect-src 'self';
  img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`
  with a fresh nonce per response, everything else `default-src 'none'`. The listener is
  bound to 127.0.0.1 only (V4).
- **Read-only (F-88).** No route has an effect outside the hub's own memory; the crate has
  no code path that writes to a daemon socket after the subscription line, no command
  socket and no way to request a read (V2).
- **The page.** One file, system font stacks, no network requests (the CSP would block
  them anyway). It keeps a model of the hub's state, applies the messages, and re-renders
  on the next animation frame, replacing an element's HTML only when it changed (so
  scrolling and text selection survive heartbeats); clicks are handled by delegation.
  EventSource reconnects by itself; when it gives up (403 after a hub restart, or the hub
  is gone) the page retries every 2 s with `?since=` and says why in the connection
  indicator. Older snapshots are fetched from `/snapshots/{event}` when a history chip is
  clicked. The panes follow the snapshot's `focus` thread and frame 0 (registers, with
  frame-0 changes highlighted and unknown values marked; code with the pc, breakpoints,
  fault and system-call lines, bytes and the instruction text (length and flow class for
  snapshots without text); source
  of the thread's selected frame, i.e. the nearest frame with source, saying so; stack
  words with frame bands and return addresses; backtrace with thread chips and unwind
  badges, heuristics highlighted; variables of the chosen frame or the nearest frame with
  source). Keys: left and right step through stops, `l` returns to live.
- **Fixture mode.** `ldb-viz --fixture FILE` (repeatable; name = file name without
  `.events.jsonl`) serves `/?fixture=NAME[,NAME]&speed=S` (`S`: a factor, or `max`). The
  page's stream asks for the same; the hub gives that stream a private hub fed by a replay
  thread per recording (pauses scaled by `S`, at most 2 s), so every viewer sees the whole
  replay from the start and live sessions are not mixed in. A dev hub takes no lock and
  writes no `hub.json`.
- **Handshake (`docs/viz-protocol.md` section 7).** `flock` on `<base>/hub.lock` (0600)
  for the hub's life; if held, the hub prints the running hub's URL and exits with code 3
  without touching `hub.json`. Once listening it writes `hub.json` (0600, via
  `hub.json.tmp` and `rename`) with `v`, `pid`, `port`, `token`, `url`, `started`, and
  prints the URL. Default port 47070 if free, else any free port (`--port N` insists on N).
  SIGTERM and SIGINT (and SIGHUP when run from a terminal) are taken by a `sigwait` thread
  and end the hub cleanly, removing `hub.json` if it still names this pid. Started without
  a terminal (as `ldb viz` does) it ignores SIGHUP and, before anything else, calls
  `setsid`, as `ldbd` does: `ldb viz` starts it in its own process group (2026-12-05: no
  longer a new one, which made `setsid` fail with EPERM; the protocol document said both),
  so it leads its own session without a controlling terminal. `hub.log`, which receives the
  printed URL with its token, is created (or made) mode 0600 by `ldb viz`.
- **Tests.** Unit: the HTTP reader (malformed requests, too many or too large headers,
  bodies, a request split over writes, a slowloris cut at the deadline, a silent client),
  routing (405 for every non-GET method on every route, 403 without or with a wrong token
  or with a foreign `Host`, 404, the cookie and the CSP nonce), SSE framing, ring resume,
  reset and lag. `tests/hub.rs` runs the hub in-process against a temporary base
  directory with fake daemons that follow the protocol (replay, resync with copies,
  `events.jsonl`): discovery and folding, the trees, the stream (reset, live, resume with
  `Last-Event-ID` and `since`, an unknown id), closed and crashed daemons, history from
  `events.jsonl`, a new daemon life, reconnecting with `since` and `daemon`, a resync gap
  filled from the file, history limits, the client that never reads, the HTTP checks over
  real sockets (also 408, 431, 503), fixture mode, the recorded streams, and the binary
  (handshake file and modes, exit code 3, clean exit on SIGTERM). `tests/browser.rs`
  loads each recording (`docs/examples/viz`, else `tests/fixtures/hand-*.events.jsonl`)
  in headless Chromium driven over `--remote-debugging-pipe`, checks the DOM against the
  recording, clicks through history and the tabs, fails on any JavaScript exception, and
  saves a screenshot per recording:
  `LDB_VIZ_BROWSER=1 LDB_VIZ_SHOTS=DIR cargo test -p ldb-viz --test browser -- --nocapture`
  (`LDB_VIZ_CHROMIUM` overrides `/usr/sbin/chromium-browser`).

## Expressions, disassembly and the operator's quick reference (2026-12-05)

Three core crates wired into the session (`shell/ldb-session`): ldb-cexpr (`print
<expression>`), ldb-disasm (`disas`, the viewer's code text, the crash report's fault
operand and instruction) and, through ldb-fmt, ldb-cxx (C++ standard-library containers).

- **`print <expression>`** (`pexpr.rs`). A plain name (C identifier or `ns::name`) without
  a format is printed by the old path, byte for byte (the frame's variables, then a
  global); anything else, and a name that is no variable (enumerator, function, member of
  `this`), is compiled by ldb-cexpr in the frame's unit (`vars::frame_scope`, shared with
  `args`/`locals`). Identifier requests are answered as `print <name>` finds names (the
  scope's variables innermost first, then `lookup_variable` in every loaded module, then
  `lookup_function`); types by name from the symbol index (`SymIndex::lookup_type`:
  `CLASS_TYPE` entities by qualified name or suffix, definitions first; a declaration is
  completed by the qualified name of its entity); unit requests by `vars::unit_for`, the
  rule `render_root` uses. Evaluation answers identifiers with their location
  (`vars::locate_var`: the same ldb-expr run as `args`), memory through `LiveMem` (the
  readable prefix), registers from the selected frame's unwound registers (eflags and the
  segment bases from the thread). Results with a DWARF type go through `render_root` (so
  budgets, `#vN` handles and containers behave as for names); computed ones are written by
  `show::text`. Type references are section offsets of one DWARF domain (an ELF file or a
  split unit's file): a global of another module or split file restarts the compilation in
  that global's unit (at most 3 times); then the frame's locals are out of reach and an
  expression naming both is refused with a message saying so. A frame without DWARF
  compiles in the first compile unit of its module (else of the program). `print/x` prints
  integer, pointer, boolean and character results in hex from the value's bytes; `print/r`
  sets `Config::containers = false`. Errors: ldb-cexpr's `show::message`, the expression
  with a caret under the offending part (the member name for `NoMember`) and a `fix:` per
  error kind.
- **Containers.** Nothing to wire for `print`, `args`, `locals`: ldb-fmt drives ldb-cxx.
  In backtraces (`Style::Compact`, depth 1) a reference parameter used the only level
  (`v=@0x..: {...}`); `vars::render` now adds a level when the variable's type is a
  reference (through typedefs and qualifiers), so `total<int>(v=@0x7fffffffd920:
  std::vector of length 3, capacity 3 = {...})` shows the elements, as gdb's backtrace
  does.
- **Disassembly** (`inspect::insn_text`, one function for `disas`, `stepi`'s next
  instruction, the snapshot's code `text` and the crash report). ldb-disasm's text with
  runs of spaces collapsed (objdump pads the mnemonic: up to 6 bytes a line), then
  ` <sym+off>` after a direct branch target or a RIP-relative address. `disas` lines are
  `0x401244 <+0x11> mov eax,DWORD PTR [rbp-0x4]` (the function named on its first line).
  The bytes, length and flow columns were dropped from the text (they stay in JSON):
  measured on 16 instructions of `target_fn`, `main` and `walk` (gcc -O0), the lines take
  601, 665 and 655 bytes with mnemonics, against 810, 887 and 775 for the old
  bytes/length/flow lines, and 796, 947 and 853 had the bytes column been kept; the
  mnemonic says what the flow class said. `disas` without an address starts 4
  instructions before the pc (`inspect::before_pc`, shared with the snapshot).
- **Fault operand.** `inspect::fault` now takes the memory operand from ldb-disasm's
  structured `Operand` instead of ldb-x86's `memory_operand`: it has the access size
  (`DWORD PTR [rax+0x18]`), names every register class (APX r16-r31, VSIB indexes), applies
  EVEX compressed displacements (ldb-x86 marked those uncomputable) and gives `moffs` and
  string operands; with two memory operands (`movs`, `cmps`) the inaccessible one is named.
  Implicit stack operands (push, call, pop, ret, leave) still come from the shell's table.
  The crash report adds `insn: <text>` (also for SIGILL and SIGFPE); the fault JSON has
  `insn_text`. The stop report, the `stop` event and the snapshot share `inspect::fault`.
- **Continuations.** The cut line is the last line before the status line and names the
  budget that would have shown everything (`... (or all at once: --budget 4800)`; JSON
  `more.budget_all`, computed for the format asked for: estimate + 10% + 50 tokens, rounded
  up to 100). Value elisions get an `elided:` note naming `ldb more vN` for each handle
  (up to four) instead of a generic legend. Stop reports end with a `next:` line per stop
  kind (crash, breakpoint, step, finish/until, exit, deadline, attach) that names the
  innermost frame with source; `open` names `run`, `break` and `help`.
- **Quick reference** (`src/quickref.txt`): `ldb help` prints it; `docs/cli.md` opens with
  it verbatim; a unit test checks both, the size (994 tokens for the section, 886 for
  `ldb help`, by bytes/3) and that every `ldb <word>` in it is a command.

### Tests (2026-12-05)

- `ldb/tests/print.rs`: 44 expressions at `add`, `target_fn` and `main` (`--frame`)
  against gdb's `print` for the gcc and clang -O0 builds; names printed as before, errors
  with caret and fix, `/x`, `/r`; `std::vector` in the stop report, `bt`, `args`, `locals`
  and `print` against gdb's printers; the cut line and its budget; `next:` lines.
- `ldb/tests/disas.rs`: every instruction of 8 functions of each build equal to `objdump
  -d -M intel` (normalised: annotations, `0x`, spaces), branch and RIP symbols equal to
  objdump's (PLT calls excepted); the crash report's `insn:` equal to objdump's
  instruction at the pc and holding the fault operand; `disas` at a stop starting before
  the pc.
- `ldb/tests/observe.rs`: snapshot code `text` equal to `disas`, the fault's `insn_text`
  equal to the text at the pc and to the report's `insn:` line, `hub.log` mode 0600, the
  hub not made a process group leader. `ldb-viz/tests/hub.rs`: the hub binary leads its
  own session; a stop is attributed to the command it names.
- Flaky `discovers_folds_and_serves_a_session` (ldb-viz): the hub folds `events.jsonl`
  in the scan thread, then a subscriber thread sends the subscription line; the test waited
  for the folded `seq` only, which the file alone reaches, then asserted the line had
  arrived (1 failure in 30 runs of the test alone, and 1 in 20 runs of the whole hub
  suite, with 64 busy loops on 32 cores). The test now also waits for the subscription
  line. Under the same load `http_checks_over_the_wire` failed in 5 to 6 of 20 suite runs:
  the connections of its earlier requests still held their slots (the polite close drains
  them for a moment) when the 6 idle connections of the connection-limit check arrived,
  so some idle ones got the 503 and the probe found a free slot. It now waits for no
  connection, then for the 6 idle ones to hold every slot (`Running::server` exposes the
  server's connection count). The whole suite then passed 30 of 30 runs under that load.

## Experiments (`ldb experiment`, 2026-12-05)

`shell/ldb-session/src/experiment.rs` drives the `ldb-probe` engine (core) against the live
process; `docs/cli/experiments.md` (`ldb help experiments`) is the operator's view.

- **One loop in the daemon.** The command holds the target for the whole run (a control
  command, interruptible, deadline as for `continue`) and takes the session lock at each
  event only. At a probe hit it answers the engine's requests (condition, captures,
  call-path digest, `stop when`) and resumes; read-only clients run between hits.
- **Sites.** Probe locations are resolved as breakpoints (`exec::resolve_in`, again at each
  library load), never stored in `Session::bps`. Each address is a site; several probes may
  share one (each sees every hit). The first four sites get debug-register breakpoints
  (one stop per hit), the rest software ones (two), and so does a site where a user
  breakpoint already is. User breakpoints are passed, not reported (counted in a note).
- **Expressions** are compiled once per site, in the scope a stop there would have
  (`vars::scope_in`, the part of `frame_scope` that needs no recorded stop; the inline
  level as the backtrace rule gives it, keeping the probed function as breakpoints do),
  with identifiers resolved then (locals by index into the scope, globals by address). At a
  hit only the frame context changes: registers from `resume_regs`, the CFA (one unwind
  step) only when a local is used. Memory comes from `process_vm_readv` on this thread
  through a per-hit page cache; pages holding a breakpoint are read through the target.
  An expression that compiles at none of its probe's sites refuses the experiment before
  the program runs (a program started only for it is killed again).
- **Values** go to the engine as a class (`C_SIGNED`, ...), 64 bits and their text
  (`ldb-fmt`'s compact style, 160 bytes, elision handles removed). The daemon keeps the full
  text of the hits the engine's tables name (`engine::retained`), pruned when over 4,096
  and at the end, and the frames of the call paths it counts.
- **End.** Probe breakpoints are removed; the stop is recorded as usual
  (`StopKind::Probe` when the engine stopped at a hit), so the report, `bt`, `print` and
  the viewer work there. The results (the engine, the kept details) stay in
  `Session::experiments` (16), a summary goes to the journal, and an `experiment` event
  with the call paths to the viewer (`experiment.progress` at most once a second meanwhile).

Measured per hit (release build, WSL2 development host, 100,000 hits of a function in a
tight loop, `debugger_us_per_hit` from `--json`): bare probe 43.7 µs (0.3 µs of it the
debugger's own work), with a condition 48.5 (5.7), one capture 52.4 (9.1), three captures
59.8 (16.8), one capture and a 4-frame call path 59.9 (16.4). Before the channel spin and
the debug registers the bare probe cost 151 µs. The rest is the ptrace stop: the same cycle
written in C costs 37 µs with a debug register and 74 µs with `int3` and a single step
(`scratchpad` programs, not kept), so PRD N-5's 20 µs cannot be met with a ptrace stop per
hit on this host; it would take an in-process agent (no stop per hit).

Tests: `core/ldb-probe/tests` (engine protocol, aggregates against naive computations,
random drives and texts), `shell/ldb/tests/experiment.rs` (end to end on
`tests/inferiors/probes.c` and `probes.cc`, counts and values against gdb scripts), the
transcript `docs/examples/experiment.txt`, and the hub's `experiment` folding
(`shell/ldb-viz/tests/hub.rs`).

## Watchpoints, batches, calls, `set` and `find` (2026-12-05)

Five commands closing gaps seen in evaluation transcripts, where a gdb agent did in one
step what an ldb agent needed several for. The operator's view is in the topics
`watch`, `batch`, `call`, `set` and `find` of `docs/cli/` (`ldb help <topic>`); the design
points are here.

- **`ldb-target`: `Target::run_alone(tid, deadline)`.** A new engine mode `Alone(tid)`:
  only that thread is restarted; internal stops of it restart it, other threads stay in
  their ptrace-stop (new threads it creates stay at their initial stop). It returns that
  thread's first reportable event, the process's exit, or `DeadlineExpired` (deadline or
  interrupt flag; the thread is then interrupted). The thread's pending and deferred
  signals and group-stop flag are set aside for the run and put back after, so a signal
  the run raised is dropped and the one of the original stop is still delivered by the
  next `resume`; events queued for the thread are taken out and put back in front.
  Test: `threads::run_alone_keeps_the_other_threads_stopped` (4 counting threads; one runs
  alone for 300 ms, the others' counters, pcs and queued events are unchanged).
- **Watchpoints (`watch.rs`).** The expression is compiled and evaluated by `pexpr`
  (`evaluate_in_frame`, shared with `call` and `set`), which also says whether it used the
  frame (a local, `this`, a register); the result must be in memory. Its bytes are covered
  by aligned 1/2/4/8 pieces (`pieces`), one debug register each. A trigger is compared
  with the last bytes read: unchanged writes are counted (`passed`), `--read` passes the
  triggers that changed the value (x86 has no read-only slots). Old and new values are
  rendered from bytes by the expression's type (`pexpr::render_bytes`: ldb-cexpr's plan
  with a direct location, then ldb-fmt). The accessing instruction is the last of
  `inspect::before_pc`. Lifetime: no frame used → `Fixed`, re-armed at the same address by
  `exec::launch` (notes go to `Session::pending_notes`, drained by the next stop report);
  frame used and the object on a thread's stack (the first frame whose CFA is above it) →
  `Frame`: a breakpoint at that frame's return address, checked against the thread and
  `sp >= CFA` in `run_loop`, deletes it and stops (`StopKind::WatchScope`); otherwise
  `Process`. Experiments pass user watchpoints (`watch::experiment_pass`).
- **`probe watch EXPR` and `set` in experiments.** ldb-probe's spec gained `LOC_WATCH`
  (default call-path depth `WATCH_DEPTH` = 4) and per-probe `set` spans (`MAX_SETS` = 4);
  the engine is unchanged. The shell inserts the watch probe's debug registers before any
  probe breakpoint (so they get the slots), and treats each trigger as a hit of that
  probe at the writer's pc: sites keyed by (probe, pc), compiled in the writer's scope.
  `set` actions are compiled per site (refused before the run if they compile nowhere),
  evaluated after the hit's captures, converted by `call::assign_bytes`, and written once
  the hit's reads are done.
- **`call` and `set` (`call.rs`).** Parameter and return types come from the function's
  DIE children (`DW_TAG_formal_parameter`, `DW_TAG_unspecified_parameters`) and are
  classified with ldb-cexpr's `dw::resolve`/`class_of`. The call returns to the main
  program's entry point (a software breakpoint there; gdb's `AT_ENTRY_POINT`), with the
  stack pointer 256 bytes below the original one, 16-byte aligned, `orig_rax = -1`, DF and
  TF clear. Saved and restored: the general registers, the XSAVE area (else the FP
  registers), the 64 KiB below the stack pointer (its readable part). The session's
  `modified` list feeds the status line (`MODIFIED by 1 set, 2 calls`), `status` and the
  viewer's `state.modified` (`docs/viz-protocol.md`); it is cleared by a new process.
- **`batch` (`batch.rs`, client side).** The client splits the script, checks every command
  with `cmdline::parse` before running any, then sends each as its own request through
  `client::send` (the refactored body of `client::main`), so journal and viewer see
  ordinary commands. The budget share is `max(left / commands left, 100)`.
- **`find` (`find.rs`).** Ranges come from `/proc/<pid>/maps` (readable mappings only, never
  `[vvar]`); reads of 1 MiB overlapping by the pattern's length; matches annotated by
  `inspect::Annotator`. Caps: 256 MiB scanned, 10,000 matches per call.
- **Tests.** `ldb/tests/gaps.rs` on `tests/inferiors/gaps.c` (gcc -O0, without and with
  PIE): watch hits equal to gdb's `watch -l` (values, function, line), the text report,
  restart re-arming, `--read`/`--access`, frame scope, the experiment's writers by call path
  over two threads and `main`, its `set` action, batches (a stop in the middle, errors,
  checks before running, the shared budget, JSON), calls (int, short, six arguments,
  double, `char *`, structure pointer, output; a crash, a breakpoint and the deadline
  inside the call with the registers compared before and after), `set` (conversions,
  refusals, registers, the program's output after a fix) and `find`. Unit tests: watch
  pieces, batch splitting and budget shares, call and assignment parsing, find patterns
  and scanning, the probe spec's `watch` and `set`.

## The operator's manual: a start page and topics (`help.rs`, 2026-12-05)

In the first evaluation (ldb against gdb on seeded bugs) every solver was told to read
`docs/cli.md` first. At 55 KB (about 18k tokens) it was more than a harness shows in one
tool result: solvers spent 2 to 5 calls paging through it and then carried it in every
later turn, most of ldb's per-bug overhead against gdb. The manual is now split:

- **`docs/cli.md`, the start page** (at most 12 KB, a test): what ldb is, the quick
  reference (`src/quickref.txt`, verbatim), "how to work" (the strategies that made
  sessions cheap: `batch`, experiments instead of breakpoint loops, `watch` for writers,
  `find` for data without debug info, `set`/`call` to test a fix, deadlines for hangs), a
  summary of the experiments topic (the spec's grammar and four examples) and the index
  of the topics. In the second evaluation every solver still read the experiments topic
  (and 1 to 3 others) after the start page, 7k to 12k tokens of manual before the first
  command; the start page now says to read it alone and carries what they looked up. The
  topics solvers opened most (experiments, session, breakpoints, watch, call) start with
  their essentials, the rest under a `## Reference` heading, which `ldb help <topic>`
  leaves out (`ldb help experiments`: 1,374 tokens instead of 3,793).
- **`docs/cli/<topic>.md`, one file per topic** (25, each at most 12 KB, a test), embedded
  in the binary with `include_str!` (`help::TOPICS`), so a frozen binary carries the manual
  it was built with. `ldb help <topic>` prints the topic's essentials, the part above its
  `## Reference` heading, and a line counting what it left out; `--full` prints it whole.
  Either way `Doc::whole` exempts it from the budget (the renderer's only exception). The first line of each file is
  `# <topic>: <summary>`; the summaries make the list `ldb help` prints after the quick
  reference (1,449 tokens in all, under the default budget, a test) and the start page's
  index (a test compares them).
- **`ldb help <command>`** gives the syntax, one or two examples (`help::EXAMPLES`, each
  parsed by a test) and `details: ldb help <topic>` (`help::topic_of`): 90 to 230 tokens
  instead of a topic. A command's own name wins over a topic of the same name (watch, find,
  set, call, batch, threads), since usage errors answer `fix: ldb help <command>`; `--full`
  prints the topic. A topic that is only an alias (`breakpoints`) prints the topic.
  An unknown name is `not-found` with a `fix:` naming up to three close topics or commands
  (prefix, substring, edit distance, or the name extending a topic: `watchpoints`).
- **Tests** (`help.rs`): the files of `docs/cli/` are exactly the topics and equal the
  embedded texts; sizes; the start page's quick reference, sections and index; every
  command documented in its topic with its aliases, every flag somewhere in the manual,
  every `ldb help <word>` of the manual resolving; close matches. `ldb/tests/help.rs` runs
  `ldb help` without a daemon, with one, in JSON and in a batch.
- Every statement of the old manual was moved, checked by a script (commands, flags,
  identifiers, error codes, code spans and every example line of the old file are present
  in the new set), and the stale ones fixed: PLT calls are symbolized (`<printf@plt>`,
  `break printf@plt`), the `viz` error code, `close` answering without a daemon, the
  `[no daemon for session NAME]`, `[batch: nothing was run]` and `[viz | ...]` status
  lines, `find` and `more vN` needing the stopped process, `find` using address
  expressions, `--thread` on every command that takes it, the item keys of `call`, `find`
  and `more vN`, the experiment JSON's `error` reason, and the help texts of `disas`
  (mnemonics), `frame` (optional id) and `interrupt` (any run command).

## Probe re-entries, PLT names, thread ids, the viewer, test time (2026-12-05)

- **A probe on `free` counted two hits per call.** Not a probe placed twice: glibc 2.44's
  `free` (`__libc_free`, `cfree` and `free` are one address) leaves by `jmp
  tcache_free_init` on the first free of a thread (and by `jmp tcache_double_free_verify`
  when a chunk carries the tcache key), and both helpers end with `jmp __libc_free`: the
  first instruction of `free` runs twice for one call, with the same `rdi`, stack pointer
  and return address. gdb's `break free` stops twice too. `crate::reentry` finds such
  jumps statically when a function probe is placed: it decodes the function (DWARF range,
  else ELF symbol extent) with ldb-x86, takes the targets of its direct jumps that leave
  it (tail calls), decodes each target function, and keeps its direct jumps to the
  function's entry. Each gets a breakpoint of the experiment's own; when one is reached
  and the function's recent entries in that thread (kept per probe site: entry stack
  pointer, from the CFA for a post-prologue site, and return address) include the current
  stack pointer and return address, the thread's next hit there is a re-entry: not given
  to the engine, counted apart (`1 hit (and 1 re-entry by a tail call from
  tcache_free_init: the same call, not counted)`, JSON `reentries`, `reentered_from`).
  The aliases of other libc functions share one location (`probe free; probe cfree; probe
  __libc_free` count 1 hit each); ELF names now prefer the name a program calls over an
  internal alias whatever the binding (`calloc` over global `__libc_calloc`, `printf`
  over `_IO_printf`). Test: `probes reenter` (tests/inferiors/probes.c), an assembly
  `guard` re-entered by `guard_init` exactly as `free` is: gdb stops 4 times, the probe
  counts 3 hits and 1 re-entry. `ldb break free` still stops twice, as gdb does.
- **Call paths and the explored-paths tree.** A probe's call path now leaves out the frames
  below the outermost `main`, as `bt` and the snapshot (`below_main`) do, so a stop's
  backtrace and probe hits through the same calls merge under one root; the hub applies
  the same rule to older recordings. Counts of one print singular (`1 hit`, `stop after 1
  hit`, `passed 1 time`) in ldb and in the page.
- **Thread ids.** `new_process` numbers the new process's main thread (tid = pid) first,
  then its other threads in tid order, whatever command started it: an experiment whose
  first probe hits come from workers no longer makes the main thread `t3`.
- **PLT names** (`crate::plt`). `call 0x401050` is now `call 0x401050 <printf@plt>` in
  `disas`, frame names and `info`, and `break printf@plt` breaks on the stub. The PLT
  sections (`.plt`, `.plt.sec`, `.plt.got`) are decoded rather than read by layout: every
  `jmp QWORD PTR [rip+X]` is a stub, starting at the `endbr64` before it if any, and the
  dynamic relocation of slot X (`JUMP_SLOT`, `GLOB_DAT`; `IRELATIVE` as `*ABS*+0x...@plt`)
  names it. Compared with objdump (as an oracle only) on gcc and clang builds, lazy, `-z
  now`, IBT (`-z ibtplt`, `.plt.sec`), PIE and not, ld and lld, libc, libm and
  libstdc++: 2,646 names, all equal (C++ names in ldb's demangled style). Without a
  process, `disas` now names branch targets and RIP-relative addresses at link-time
  addresses (before, none were named). Two bugs found on the way: lld places its code
  segment in the same file page as the headers, so the code mapping maps file offset 0
  too and was taken for a second image of the program with a wrong bias (every code
  address of an lld-linked program was `??` at run time); `modules::refresh` now skips an
  offset-0 mapping inside an image already found. Tests: `disas_text_matches_objdump`
  compares every name objdump gives (PLT included), and `plt_entries_are_named_as_objdump_names_them`
  builds six layouts.
- **GOT slot names** (`crate::plt`, `Index::function_at`). A RIP-relative operand that
  reads a GOT slot is named after the slot's relocation, `<malloc@got>` (objdump:
  `<malloc@GLIBC_2.2.5>`): `-fno-plt` and `noplt` calls (`call QWORD PTR [rip+X]`), PIC
  address loads and the PLT stubs' jumps; `GLOB_DAT`/`JUMP_SLOT` symbols anywhere, and in
  `.got` also `R_X86_64_64`, `IRELATIVE` (the IFUNC at the resolver, `strlen@got`) and
  `RELATIVE` (the symbol at the address). `TPOFF64` slots hold a TLS offset, not an
  address: `<errno@gottpoff>`. The suffix keeps the slot apart from the function for a
  reader. Every symbolization path goes through `function_at`, so `disas`, the stop
  report's `insn:`/`next instruction:` lines, `info` (`GOT slot malloc@got+0x0 (holds the
  address of malloc, from its relocation)`) and value annotations agree, before and after
  `run`. Compared with objdump (as an oracle only) on the gcc/clang, ld/lld, PIE and
  non-PIE, `-fno-plt` builds of the test and on /usr/bin and /lib64 binaries (ls, bash,
  git, ssh, libc, libm, libstdc++, libcurl, libssl, ...; 36 files): 10,063 references to
  slots objdump names, all named alike (5,054 exactly, 5,007 where objdump adds a bogus
  offset to the right name, `calloc@@GLIBC_2.2.5+0xf4a90`, 2 demangled); 128 more named
  by ldb only (IFUNC slots, objdump's `_GLOBAL_OFFSET_TABLE_+0x18`). Not named: slots
  without a relocation (static `.got`, RELR), TLS slots of a module's own variables
  (`TPOFF64` without a symbol: libc's `_GLOBAL_OFFSET_TABLE_+0x278`, 1,944 references in
  libc) and TLS descriptor slots. Test:
  `got_slots_are_named_as_objdump_names_them` (eight builds; static IFUNC slots checked
  against readelf and objdump's symbol table; a store into a RELRO slot names it in the
  crash report).
- **The viewer.** The execution tree names a command on one line: an argument written on
  several lines (an experiment's spec) has its statements joined with `; `, the line is
  cut at 72 characters and the full text is the hover title. A session whose process
  `ldb set` or `ldb call` changed (`state.modified`) carries a MODIFIED pill in the rail
  and in the session head (with the counts there), listing the set and call commands on
  hover. A watchpoint stop shows `expr old → new` and the instruction that wrote it
  (`written by 0x401155 mov DWORD PTR [rip+0x1eb1],eax ... (ledger.c:9)`) in the stop line
  and the execution tree; the breakpoints tab lists the watchpoints after the breakpoints,
  from the `watchpoints` array the daemon now adds to the `breakpoints` event. Fixture:
  `shell/ldb-viz/tests/fixtures/watch-modified.events.jsonl`, a recorded session (paths
  rewritten to `/work`).
- **Test time.** `cargo test --workspace` ran its 102 test binaries in 143.6 s (the sum
  of each binary's run, measured one by one; cargo runs them one after another), now in
  about 79 s. Nothing was dropped or made smaller: loops of independent work now run on
  several threads, with the same inputs (mutants are still made one by one from the same
  seed, then checked in parallel batches; the totals printed are unchanged): the C
  expression oracle's 24 compiler variants (12.7 s to 1.3 s), the zlib oracle's
  compression jobs (10.5 s to 2.0 s), the split-DWARF builds and gdb comparisons (7.4 s
  to 1.0 s), the e2e loops over the four builds of prog.c in control, crash, daemon,
  print and vars (`par_each`; control 7.0 s to 2.4 s), the disassembler sweep's 24
  compilations (6.7 s to 1.4 s), the x87/binary128 formatting (5.7 s to 0.8 s), the
  mutation tests of ldb-cfi (4.6 s to 0.6 s), ldb-dwarf (7.0 s to 2.8 s), ldb-line,
  ldb-scope, ldb-symbols and ldb-inflate, the C++ container oracle (2.8 s to 0.5 s), the
  symbol oracle (3.0 s to 0.3 s) and ldb-probe's random drives. One test got slower on
  purpose: `concurrent_clients_during_a_run` runs 1 s instead of 0.5 s before looking at
  the workers, which once were not all started within 0.5 s on a loaded machine.
