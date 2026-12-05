# llmdbg

llmdbg is a binary debugger for Linux x86-64 whose only operator is an LLM agent. The agent runs `ldb` commands as ordinary shell calls; a daemon, `ldbd`, holds the session between them. Every answer fits a token budget, every run has a deadline, the target is frozen between commands, and an experiment (probes evaluated inside the daemon, aggregated into one bounded table) replaces chains of break, continue and print. It is written from scratch in Rust: no existing debugger, debug-info library or disassembler is reused. The code that interprets untrusted input (ELF, DWARF, call-frame information, x86-64 machine code, expressions) lives in a pure core that is translated to Lean 4 with [Charon](https://github.com/AeneasVerif/charon) and [Aeneas](https://github.com/AeneasVerif/aeneas) and proven there: so far 8 of the 16 core crates are proven total (no panic, no out-of-bounds access, no overflow) on every input. A read-only browser viewer lets a person watch what the agent does.

![The llmdbg live viewer stopped at a SIGSEGV: registers, code with the decoded faulting operand, source, stack, backtrace and variables](docs/img/viewer-crash.png)

<sub>The live viewer at the crash of [`docs/examples/crash-triage.txt`](docs/examples/crash-triage.txt): registers with pointer annotations, Intel disassembly with the faulting operand decoded (`0xdddd...` is a freed, poisoned item), source, stack words with symbols, the backtrace with an inlined frame, and frame 0's variables. A replay of the recording [`docs/examples/viz/crash-triage.events.jsonl`](docs/examples/viz/crash-triage.events.jsonl) up to its first stop.</sub>

## What the agent sees

Compact text, the same content as `--json`. A crash report already carries the signal, the faulting operand and instruction, the top frames with their arguments, the program's new output, and the commands most useful next (from [`docs/examples/crash-triage.txt`](docs/examples/crash-triage.txt)):

```text
$ ldb run
e1 SIGSEGV (general protection fault (non-canonical address or privileged instruction; fault address not reported)) in t1 at 0x401420 total (inventory.c:63)
fault: read DWORD PTR [rax+0x18] = 0xddddddddddddddf5 (not canonical)
insn: add edx,DWORD PTR [rax+0x18]
f0 0x401420 total(n=4, items=0x403080) (inventory.c:63)
f1 0x40120c report(title=0x4005bf "recent total") [inlined] (inventory.c:68)
f2 0x40120c main() (inventory.c:86)
note: loaded at 0.01s: libc.so.6
program output: 1 new line (last 1 below; all: ldb output)
| nuts: 300
next: ldb frame f0 (source and variables) | ldb print '<expr>' (e.g. 'p->next->key', 'a[i]') | ldb disas | ldb continue (delivers SIGSEGV; --signal none to discard)
[stopped e1 SIGSEGV in t1 | 1 thread | pid 837762 | inventory]
```

Finding which of 30 orders gets a wrong date by breaking in `parse_date` and printing at each stop takes about 60 tool calls. One experiment does it in one call: the daemon evaluates the probe at every hit and stops at the first impossible date (from [`docs/examples/experiment.txt`](docs/examples/experiment.txt), rows elided):

```text
$ ldb experiment --restart 'probe dates.c:35
  capture s, d.month, d.day
stop when d.day < 1 || d.day > 31 || d.month < 1 || d.month > 12'
x1 experiment: 1 probe, 23 hits (23 recorded) in 0.03 s; ended: stop when d.day < 1 || d.day > 31 || d.month < 1 || d.month > 12; #N is hit x1.N
e4 experiment x1 stopped at p1 hit x1.23 (stop when d.day < 1 || d.day > 31 || d.month < 1 || d.month > 12) in t2 at 0x401187 parse_date (dates.c:35)
p1 parse_date (dates.c:35): 23 hits
  s = all 23 values distinct (the rows show them); min 0x400500 #1, max 0x4005f2 #23
  d.month = 2 ×3 #3, 3 ×3 #6, 5 ×3 #11, 7 ×3 #16, 9 ×3 #21, +4 more (9 distinct of 23); min 1 #1, median 5, max 9 #21
  d.day = 19 ×2 #2, 2 ×2 #3, 5 ×1 #1, 11 ×1 #4, 27 ×1 #5, +16 more (21 distinct of 23); min 0 #23, median 13, max 31 #18
rows p1 (first 8, last 8 of 23):
  #1 t2 s=0x400500 "2024-01-05" d.month=1 d.day=5
  ...
  #23 t2 s=0x4005f2 "2024-9-30" d.month=9 d.day=0
f0 0x401187 parse_date(s=0x4005f2 "2024-9-30") (dates.c:35)
f1 0x40120b main() (dates.c:47)
```

![Two lanes: a break, continue, print chain needs one tool call per stop; an experiment is one call, with the probe evaluated in the daemon at each of 23 hits and aggregated by ldb-probe into one bounded answer](docs/img/experiment.svg)

The tables have a fixed size whatever the number of hits; `ldb experiment show x1.23` returns one hit in full. Longer answers end with a handle (`ldb more h3`), and `ldb journal` lets a new agent pick up a session after a context loss. Hardware watchpoints (`ldb watch 'p->refs'`, also as an experiment probe that lists every writer of a field), memory search (`ldb find`) and batches of commands in one shell call (`ldb batch`) cover what an agent would otherwise spend many calls on. Inspection never changes the program; `ldb set` (write a value) and `ldb call` (run one of the program's functions, registers restored afterwards) do so on purpose, and the status line then says `MODIFIED`. [`docs/cli.md`](docs/cli.md) is the operator's start page, what to give an agent: the quick reference (also `ldb help`), how to work cheaply, a summary of experiments, and the index of the manual's topics, each printed by `ldb help <topic>` (its essentials; `--full`: the whole topic; `ldb help <command>` gives a command's syntax and an example) and kept in [`docs/cli/`](docs/cli/). [`docs/examples/`](docs/examples/) has complete sessions, including a hang found with a deadline and a `d8` (V8) crash with split DWARF and JIT frames.

## Architecture

![Architecture: the LLM agent runs ldb; ldb talks to the ldbd daemon over a local socket; inside ldbd the shell crates ldb-session, ldb-target and ldb-sys call the 16 verified core crates and control the target with ptrace; events flow one way on observe.sock to the ldb-viz hub and a read-only browser](docs/img/architecture.svg)

`ldb` is a stateless client: it sends one command and prints the answer. `ldbd`, one per session, holds the process, breakpoints, stop history and a journal, and keeps every thread stopped between commands. The core crates are safe Rust with no I/O, no threads and no dependencies; an operation that needs the target (unwinding, evaluating a DWARF expression, rendering a value, a probe hit) is a request/reply state machine that the shell answers. The shell does the system calls: `ldb-target` is the ptrace backend, and `ldb-sys` is the only crate with `unsafe`. Each daemon also publishes events on a publish-only socket for the viewer; nothing in the viewer can send a command.

## Verification

![Verification pipeline: Rust core crates, Charon with --merge-crates, Aeneas, split_generated.py, one Lean module per crate, hand-written proofs, axiom checks and lake build, all run by scripts/check.sh](docs/img/verification.svg)

All 16 core crates are translated together in one Charon and Aeneas run (one translation, so a theorem about `ldb-bytes` applies unchanged to the `ldb-elf` code that calls it), and the result is cut into one Lean module per crate: 17 modules, about 127,000 lines, with no `axiom` and no `sorry`. The hand-written proofs are about 14,000 lines of Lean. `scripts/check.sh` fails on any translation error, on generated Lean that differs from the committed copy, on any theorem that depends on an axiom beyond `propext`, `Classical.choice` and `Quot.sound`, and on `sorry`, `admit`, hand-written axioms or `native_decide`.

Proof levels: L1, total on every input (no panic, no out-of-bounds access, no overflow, termination); L2, stated invariants and round trips; L3, agreement with a Lean specification. Verification has found seven defects in the Rust so far, each fixed; none was reachable through the public parse entry points ([`docs/PRD.md`](docs/PRD.md) section 8). The proofs do not cover the shell; the trusted base is rustc, Charon, Aeneas, Lean's kernel and our specifications.

## The live viewer

`ldb viz` starts the hub, `ldb-viz`, and prints its URL: 127.0.0.1 only, with a random token. The page shows every session on the machine as it runs: registers, code, source, stack, backtrace and variables at each stop, and every command the agent ran with the exact text it got back. Snapshots are built only while someone watches, after the agent has its answer, and are dropped when the next command arrives. Each session's events are also kept in `events.jsonl` in its directory, so a finished session can be viewed later, and `ldb-viz --fixture FILE` replays a recording on its own. Every screenshot on this page comes from a recording in [`docs/examples/viz/`](docs/examples/viz/). Design: [`docs/viz-design.html`](docs/viz-design.html); protocol: [`docs/viz-protocol.md`](docs/viz-protocol.md).

![The viewer at a deadlock: thread t2 is in the futex system call on the audit mutex, at pthread_mutex_lock(&audit) in transfer; the backtrace pane offers threads t1, t2 and t3](docs/img/viewer-deadlock.png)

<sub>The deadlock of [`docs/examples/hang-triage.txt`](docs/examples/hang-triage.txt) at its 2-second deadline, thread t2 selected: the code and register panes name the system call it is blocked in (`futex` on the `audit` mutex), the source pane shows the nearest frame with source, `transfer` at `pthread_mutex_lock(&audit)`, and the backtrace offers all three threads. A replay of [`docs/examples/viz/hang-triage.events.jsonl`](docs/examples/viz/hang-triage.events.jsonl) up to its first stop.</sub>

![Agent activity tab: the commands ldb bt, ldb locals, ldb print and ldb mem, each with the exact text returned, the stop it ran at, its estimated tokens and duration](docs/img/viewer-activity.png)

<sub>Agent activity in the same crash session: each command with the stop it ran at, the estimated tokens and time of its answer, and the answer exactly as the agent received it.</sub>

![Execution tree tab: session inventory, run 1 ending in e1 SIGSEGV, run 2 with breakpoints e2 and e3, and the commands issued at each stop](docs/img/viewer-tree.png)

<sub>Execution tree of the whole crash-triage session: two runs, their stops, and the commands the agent issued at each stop.</sub>

![Explored paths tab: probe hits in transfer and auditor merged with the backtraces of three threads at a deadline stop](docs/img/viewer-paths.png)

<sub>Explored paths after one experiment on [`docs/examples/deadlock.c`](docs/examples/deadlock.c), `ldb experiment --deadline 2 'probe deadlock.c:12; bt 3; probe deadlock.c:14; bt 3; probe deadlock.c:24; bt 3; probe deadlock.c:26; bt 3'`, recorded through `ldbd` with the hub running ([`docs/examples/viz/deadlock-experiment.events.jsonl`](docs/examples/viz/deadlock-experiment.events.jsonl)): the probes' call paths (◆, with hit counts) merged with the backtraces of all three threads at the deadline stop (●). Each thread took its first lock and reached its second.</sub>

## Status

Early, and userspace only. Milestones from [`docs/PRD.md`](docs/PRD.md) section 10:

| Milestone | State |
| --- | --- |
| M0 Foundations | Done: pinned Charon and Aeneas, translation and proof checking in the gate, LEB128 proven at L2. |
| M1 Static | Parsers for ELF, DWARF 4 and 5 (with split DWARF), zlib, line programs, call-frame information; x86-64 decoder and Intel-syntax disassembler; symbol index cached on disk. A cold index of `d8` with full split DWARF takes 2.4 to 4.0 s on 32 threads, a kernel 1.4 to 2.6 s, and later opens 10 to 40 ms ([`docs/shell-notes.md`](docs/shell-notes.md)). |
| M2 Live | ptrace backend, breakpoints, unwinding with inlined frames, typed values, C/C++ expressions, daemon and client. Backtrace with arguments at a `d8` crash: [`docs/examples/d8-crash.txt`](docs/examples/d8-crash.txt). |
| M2v Live viewer | Built: event bus and snapshots in `ldbd`, the `ldb-viz` hub and page, `ldb viz`, replayable recordings. |
| M3 Experiments | Built: probes with conditions, captures and call paths, bounded aggregation (`ldb-probe`), journal, read-only parallel clients. Its exit criterion, an agent solving the seeded bug set without single-stepping, is being evaluated. |
| M4 Time | Next: checkpoints, then record and replay. |
| M5 Kernel targets | Deferred (decision D8): the KVM hypervisor for kernel debugging waits until the userspace milestones are done. |
| M6 Target knowledge | Later: V8 heap objects and kernel structures. |

Proofs reached so far:

| Level | Crates |
| --- | --- |
| L1 for every function | `ldb-bytes`, `ldb-elf`, `ldb-inflate`, `ldb-line`, `ldb-dwarf`, `ldb-x86`, `ldb-cfi`, `ldb-expr`, several with further properties (for example, `find_fde` returns an FDE that contains the PC) |
| L2 | LEB128 round trip (`ldb-bytes`) |
| L3 | The pure stack, arithmetic and comparison operations of the `ldb-expr` evaluator |
| Translated, no proofs yet | `ldb-unwind`, `ldb-symbols`, `ldb-scope`, `ldb-fmt`, `ldb-cexpr`, `ldb-cxx`, `ldb-disasm`, `ldb-probe` |

Not built yet: source-level stepping, software watchpoints (the hardware ones cover 32 bytes), floating-point and structure arguments in `ldb call`, probes on system calls and signals, stripped binaries. A probe hit costs about 44 to 60 µs on the development host, most of it the ptrace stop itself; the PRD's 20 µs target would need an in-process agent.

## Evaluation

[`eval/`](eval/) holds 12 programs with seeded bugs. In a first run, Claude Opus 5.5 debugged each program once with `ldb` and once with gdb, a fresh agent each time, and a separate agent graded the answers blind:

- Both debuggers solved all 12 bugs, so this corpus does not separate them on solve rate. The differences are in efficiency.
- With `ldb` the agents made fewer debugger calls (median 11 against 14.5) and read about a fifth of the debugger output (median 4,300 tokens against 20,200).
- They made more tool calls in total (median 22.5 against 15.5) and used more tokens per task (median 79,000 against 71,000).

One run per pair is too few to read much into small differences. A harder corpus is in progress.

## Building and checking

```sh
cargo build --release -p ldb -p ldb-viz    # target/release/ldb, ldbd and ldb-viz
target/release/ldb open ./prog -- args
target/release/ldb run --deadline 20
target/release/ldb bt
target/release/ldb viz                     # URL of the live viewer
```

```sh
tools/build-aeneas.sh      # builds the pinned Charon and Aeneas under tools/aeneas
scripts/check.sh           # the gate; prints "check: OK" when everything passes
```

Requires Rust, elan (Lean), opam and OCaml 5.3.0. Linux x86-64 only.

## Repository layout

| Path | Contents |
| --- | --- |
| `core/` | The 16 verified core crates: `ldb-bytes` (cursors, LEB128), `ldb-elf`, `ldb-inflate` (zlib), `ldb-dwarf`, `ldb-line` (line programs), `ldb-cfi` (call-frame information), `ldb-expr` (DWARF expressions), `ldb-x86` (instruction decoder), `ldb-disasm` (Intel-syntax text), `ldb-unwind`, `ldb-symbols` (symbol index records), `ldb-scope` (variables in scope, line to address), `ldb-fmt` (values under a budget), `ldb-cexpr` (C/C++ expressions), `ldb-cxx` (standard-library containers), `ldb-probe` (experiments). Safe Rust, no dependencies, no I/O. `core/GATED` lists the crates the gate translates. |
| `shell/` | `ldb-sys` (raw system calls, the only `unsafe`), `ldb-target` (ptrace backend), `ldb-session` (the daemon's logic: symbols, unwinding, variables, commands, budgets, journal, experiments, viewer events), `ldb` (the `ldb` and `ldbd` binaries, end-to-end tests), `ldb-viz` (the viewer hub and its page). |
| `proofs/` | Lean project. `Generated/` is Aeneas output, one module per crate; `Proofs/` holds the hand-written proofs; `AxiomCheck/` fails the build if a theorem depends on a non-standard axiom. `Proofs.lean` and `AxiomCheck.lean` are the build roots. |
| `scripts/` | `check.sh` (the gate) and `split_generated.py` (cuts the translation into per-crate modules), with its tests. |
| `docs/` | `PRD.md` (requirements, design, status), `cli.md` and `cli/` (the operator's manual: start page and one file per `ldb help` topic), `examples/` (real sessions and viewer recordings), `viz-design.html` and `viz-protocol.md` (live viewer), `aeneas-notes.md` (Rust shapes Aeneas accepts), `proof-guide.md`, `shell-notes.md`, `img/` (this page's images). |
| `eval/` | The seeded-bug programs for the `ldb` and gdb comparison. |
| `tools/` | `PINS` (Charon and Aeneas commits) and `build-aeneas.sh`. |
