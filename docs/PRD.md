# llmdbg: product requirements

Status: draft for review, 2026-12-02. `llmdbg` is a working name; the binaries are `ldb` (client) and `ldbd` (daemon).

## 1. Summary

llmdbg is a binary debugger whose only operator is an LLM agent. A person states a goal to the agent; the agent drives the debugger; the person never types a debugger command.

It is written from scratch in Rust. It reuses no existing debugger, debug-info library or disassembler. Most of its logic lives in a pure core that is translated to Lean with Aeneas and proven there. A small unverified shell does the system calls.

It must work on large real targets: V8's `d8` shell with full debug info, and Linux kernel subsystems running in a virtual machine. The virtual machine is our own hypervisor on KVM, so the debugger owns the guest.

A person can watch every running session live in a browser: registers, stack, code, source, frames, variables, and each command the agent ran with the exact text it got back. The viewer only watches; it cannot send commands or slow the debugger (section 5.8).

## 2. Problem

gdb and lldb were designed around a person at a terminal. Three of their assumptions fail for an LLM operator.

| Assumption in existing debuggers | Why it fails for an LLM |
| --- | --- |
| Stepping is cheap, so exploration is a loop of step and look | Each round trip costs seconds and tokens. A hundred steps is a hundred model calls. |
| Output is free, so print everything | A backtrace of 200 frames or a dumped struct can consume the context window. |
| The operator remembers the session | Context is compacted or lost. A subagent starts with nothing. |

Thin wrappers that pipe a debugger's text interface to a model keep all three problems.

## 3. Users and goals

**Operator:** an LLM agent with shell access. Claude Code is the first harness. Nothing in the design depends on it.

**Beneficiary:** a researcher who asks the agent questions such as "why does this proof-of-concept crash d8" or "who frees this object before the use in `io_uring`".

Goals:

1. An agent can find the root cause of a crash in a large binary with few tool calls and bounded token use.
2. Every answer the debugger gives is bounded in size, deterministic where possible, and can be re-derived after context loss.
3. The parts of the debugger that interpret untrusted input are proven free of panics, and selected parts are proven correct against a written specification.
4. The same interface covers a live process, a recording, and a guest kernel.

Non-goals:

- A terminal UI, IDE integration, or any interface meant for a person.
- Source-language debugging for managed languages. The subject is the binary.
- Windows and macOS hosts or targets.
- Compatibility with gdb or lldb commands, scripts or protocols as a product feature.
- Decompilation.
- A general-purpose hypervisor. Ours boots Linux guests for debugging and nothing else: no other guest systems, no live migration, no device passthrough.

## 4. Principles

1. **Experiments replace stepping.** One call describes what to observe and when to stop. The debugger runs the target and returns a bounded table.
2. **Time is a dimension of every query.** With a recording, "when" is a parameter, the same as "where".
3. **Every response has a budget.** The caller sets a token budget. The debugger elides, summarises and returns a handle for the rest.
4. **The world is frozen between commands.** All threads are stopped whenever a command returns, unless the caller started a run and is waiting on it.
5. **No command blocks without a deadline.** Runs are asynchronous. A hung target cannot hang a tool call.
6. **The session outlives the context.** The daemon holds state and a journal. A new agent can read the journal and continue.
7. **Verified core, thin shell.** Logic goes in the core unless it must make a system call.

## 5. Functional requirements

### 5.1 Session and interface

- F-1. `ldbd` holds one debug session and survives the client exiting. `ldb` is a stateless client that talks to it over a local socket.
- F-2. Output is compact text by default and JSON with `--json`. Both carry the same content.
- F-3. Every response accepts `--budget <tokens>` (default 1,500). Truncated output ends with a handle that `ldb more <handle>` continues.
- F-4. Threads, frames, values, breakpoints, probes and events have stable identifiers that stay valid for the session.
- F-5. Every response ends with one status line: target state, thread count, position in time if a recording is loaded.
- F-6. Errors state what failed and the command that would fix it.
- F-7. The daemon keeps a journal of commands, results digests and notes written with `ldb note`. `ldb journal` returns it under a budget.
- F-8. Several clients can attach to one session read-only, so subagents can query in parallel.

### 5.2 Static analysis of binaries

- F-10. Parse ELF64: headers, sections, segments, symbol tables, dynamic section, notes and build ID.
- F-11. Parse DWARF 4 and 5: units, abbreviations, entries, line programs, ranges, location lists, string tables, call-frame information, and split DWARF.
- F-12. Decompress compressed debug sections (zlib first).
- F-13. Build a symbol and type index, cached on disk by build ID. Parsing is lazy below the index.
- F-14. Decode x86-64 instructions: length and control-flow class first, full operand text later.
- F-15. Answer address to function, file and line, and the reverse, including inlined frames.
- F-16. Parse BTF as a second type source for kernels.

### 5.3 Live process control (Linux userspace, x86-64)

- F-20. Launch or attach with ptrace. Follow threads, forks and execs.
- F-21. Software breakpoints, hardware breakpoints and watchpoints, with conditions evaluated in the debugger.
- F-22. Read and write registers and memory.
- F-23. Unwind using call-frame information, with frame-pointer fallback.
- F-24. Evaluate DWARF location expressions to read variables and arguments.
- F-25. Format values by type with depth and length limits. Follow pointers on request only.
- F-26. Report signals, exits and crashes as structured stop events.
- F-27. Load symbols for shared libraries as they are mapped.

### 5.4 Experiments

- F-30. A probe names a location or event, an optional condition, and expressions to capture.
- F-31. An experiment is a set of probes, a stop condition, and a deadline. It returns one table per probe, aggregated to fit the budget (counts, distinct values, first and last rows, outliers).
- F-32. Probes can capture backtrace digests so call paths can be grouped.
- F-33. Experiments run without stopping the world for a client round trip at each hit.
- F-34. A small expression language covers registers, memory, typed variables, arithmetic, comparisons and field access.

### 5.5 Time

- F-40. Checkpoints: save and restore a process state.
- F-41. Record a run so that it replays deterministically.
- F-42. Queries over a recording: state at event N, last write to an address before a point, nth call of a function, first point where an expression becomes true.
- F-43. Experiments accept a time range on a recording.

### 5.6 Kernel targets

Kernel targets run in our own hypervisor, built on KVM (decision D2). This work is deferred (decision D8, 2026-12-05). The debugger owns the virtual machine, so it sees guest state directly and needs no stub or agent inside the guest.

- F-50. Boot an unmodified x86-64 Linux kernel image with an initramfs, using the Linux boot protocol.
- F-51. Provide the minimum devices to reach a shell: a serial console first, then a virtio block device and a virtio network device.
- F-52. Read and write guest registers and guest memory directly. Translate guest virtual addresses by walking the guest's page tables in the core.
- F-53. Breakpoints and single-step through KVM's guest debug support. Watchpoints through debug registers, and through write-protecting guest pages for ranges larger than a debug register covers.
- F-54. Handle address randomisation, per-CPU data, and module symbols.
- F-55. Iterate kernel data structures (lists, red-black trees, xarrays) in the expression language.
- F-56. Snapshot and restore the whole guest: memory, virtual CPU state and device state. Incremental snapshots through dirty-page tracking.
- F-57. Feed the guest's serial console and inject input from debugger commands, so an agent can run a reproducer inside the guest.

### 5.7 Target knowledge layers

- F-60. V8: tagged values, compressed pointers, heap object layout by map, frames of generated code that carry no debug info. Keyed by V8 version.
- F-61. Kernel: tasks, slab objects, common subsystem structures.
- F-62. Layers are separate crates outside the verified core.

### 5.8 Live viewer

A read-only browser view of all debug sessions on the machine, so a person can see what the agent is doing. Design, mockup and protocol: `docs/viz-design.html` (published for review on 2026-12-05). Decisions V1–V6 in section 13.

- F-80. Each daemon publishes events on a publish-only `observe.sock` in its session directory. One JSON object per line: `{v, session, daemon, seq, ts, type, data}`. Types: `hello`, `state`, `run`, `command.start`, `command.end`, `stop`, `snapshot`, `heartbeat`, `breakpoints`, `modules`, `output`, `note`, `resync`. A subscriber sends one line, `{"v":1,"since":N}`, and receives what the daemon still holds after `N`, or `resync`, then the live stream. The daemon reads nothing else from the socket.
- F-81. `command.end` carries the exact text the client received, its estimated tokens, whether it was cut, and its duration.
- F-82. At each stop, if at least one subscriber is connected, the daemon builds a bounded snapshot after the agent's answer has been sent: every thread with its pc; up to 64 frames for the stopping thread and 8 for others; registers per frame of the stopping thread, unknown ones marked, with the registers changed since the previous stop of the same run; 32 stack words with region, symbol and one dereference; 24 instructions around the pc; 15 source lines; arguments and locals of frame 0 (or the nearest frame with source) under 2 KB each; for a memory fault, the faulting operand and computed address; for a thread stopped in a system call, its name and arguments. Building stops if the next command arrives. A snapshot never resumes, writes or sets breakpoints in the target.
- F-83. Publishing never blocks the debugger. Each subscriber has a bounded queue (1,000 events or 4 MB); a subscriber that falls behind is dropped and resynchronises from a fresh snapshot. With no subscriber, no snapshots are built.
- F-84. The daemon appends every event to `events.jsonl` in the session directory, capped at 64 MB, so a viewer opened later can replay a finished session (V5).
- F-85. One hub per user, `ldb-viz`, finds sessions under the same base directory as `ldb` once a second, folds their events into state, and keeps per session the last 50 snapshots and 2,000 commands. It serves the page and a GET-only API with one Server-Sent Events stream for all sessions (V1), resumable with `Last-Event-ID`. It listens on 127.0.0.1 only (V4), requires a random 128-bit token, and checks the `Host` header. Any other method gets 405.
- F-86. The page is one HTML file embedded in the hub, with no network requests: a sessions rail; registers, code (Intel syntax, V6), source, stack, backtrace and variables panes; a stop-history strip; and tabs for agent activity (V3), the execution tree, explored paths, breakpoints and program output.
- F-87. `ldb viz` starts the hub if it is not running and prints its URL with the token.
- F-88. Nothing in the viewer can drive the debugger: no route, socket or message sends a command, requests a read, or changes the target (V2).
- F-89. Later milestones extend the same views: probe hits feed the explored-paths tree (M3); checkpoints and replay positions branch the execution tree (M4); guest virtual machines appear as sessions with their virtual CPUs as threads (M5).

## 6. Non-functional requirements

These are proposed targets. None has been measured.

| ID | Requirement | Target |
| --- | --- | --- |
| N-1 | Cold symbol index of a debug build of `d8` | under 60 s on 32 threads |
| N-2 | Warm open of the same binary | under 1 s |
| N-3 | Peak memory while indexing | under 4 GB (the development host has 19 GB) |
| N-4 | Median response time for non-run commands | under 100 ms |
| N-5 | Probe overhead per hit | under 20 µs without backtrace capture |
| N-6 | Default response size | at most 1,500 tokens |
| N-7 | No command returns later than its deadline plus 1 s | always |
| N-8 | Core crates contain no `unsafe`, no threads, no external crates | enforced in CI |

## 7. Architecture

### 7.1 Two halves

**Core (verified).** Safe Rust, no dependencies, no I/O, single-threaded. Every operation that needs the target is written as a state machine: it returns a request ("read 64 bytes at this address", "resume thread 3") and is resumed with the reply. This style keeps system calls, closures and trait objects out of verified code.

**Shell (unverified).** Owns the process: system calls, threads, sockets, files, memory maps, caches. It runs core state machines and answers their requests. Parallel work, such as indexing debug info by unit, is the shell calling pure core functions from several threads.

### 7.2 Crates

| Crate | Half | Contents |
| --- | --- | --- |
| `ldb-bytes` | core | Cursors, endian readers, LEB128 |
| `ldb-elf` | core | ELF64 parser |
| `ldb-inflate` | core | zlib decompression |
| `ldb-dwarf` | core | Units, abbreviations, entries, attribute forms, string, address and list tables |
| `ldb-cfi` | core | Call-frame information: `.eh_frame`, `.debug_frame`, `.eh_frame_hdr`, the call-frame instruction interpreter |
| `ldb-expr` | core | DWARF expression decoder and evaluator, as a request/reply state machine (memory, registers, frame base and type lookups are requests) |
| `ldb-line` | core | DWARF line programs (versions 2 to 5) |
| `ldb-symbols` | core | Symbol index records: a per-unit DIE scan into fixed-size records (functions with their inlined calls, variables, types, units and ranges), `.debug_aranges`, ELF symbol and line-sequence records; a byte codec for the records; name hashing; binary searches over sorted encoded tables, which the shell builds, sorts and caches |
| `ldb-scope` | core | Variables in scope at a pc (innermost scope first, inlined calls included), each with its location at that pc; the addresses for a `file:line` breakpoint; the post-prologue address of a function |
| `ldb-btf` | core | BTF parser |
| `ldb-x86` | core | x86-64 instruction length decoder and control-flow classifier (prefixes, ModRM/SIB, the legacy opcode maps as 256-entry tables) |
| `ldb-disasm` | core | x86-64 disassembler text on top of `ldb-x86`: mnemonics and operands in Intel syntax as `objdump -d -M intel` prints them (table lookup per opcode, operands decoded into a structured view: registers, memory base/index/scale/displacement and size, immediates, branch targets) |
| `ldb-unwind` | core | x86-64 unwinder as a request/reply state machine (the unwind sections of the module holding a PC, memory and code bytes are requests to the caller): call-frame information from `.eh_frame` (through `.eh_frame_hdr`) or `.debug_frame`, evaluated with `ldb-cfi` and `ldb-expr`; without an FDE, the entry-point, return-address-at-`sp` (checked with `ldb-x86`) and frame-pointer fallbacks; every frame records the strategy that produced it |
| `ldb-ctl` | core | Breakpoint table, stop-event state machine, thread model |
| `ldb-cexpr` | core | C and C++ expressions for `print` and for probe conditions and captures: parse, type-check against the program's DWARF types, evaluate, as request/reply state machines (identifiers, types, memory and registers are requests) |
| `ldb-cxx` | core | C++ standard-library knowledge: recognisers for libstdc++'s containers and wrappers (checked against the DWARF layout) and bounded traversal views over their memory, as request/reply state machines |
| `ldb-probe` | core | Experiments: the specification language (probes, conditions, captures, call-path digests, limits, stop conditions), the engine driven at each hit, and the bounded aggregation tables (frequent values, distinct counts, extremes, median, outliers, call paths, rows) |
| `ldb-fmt` | core | Typed value rendering under a budget, as a request/reply state machine over `ldb-dwarf` type entries (other units and target memory are requests): integers, floats (the shortest text that reads back exactly), characters and strings, pointers, arrays, structures, enumerations (flag enumerations as `A\|B`) and type names; text cut by the budget ends with a marker |
| `ldb-trace` | core | Recording format, index, time queries |
| `ldb-vm` | core | Guest page-table walker, Linux boot parameters, device models (serial, virtio queues), snapshot format |
| `ldb-sys` | shell | Raw Linux x86-64 system calls through hand-declared glibc functions (ptrace, wait, fork and exec, signals, memory), with `#[repr(C)]` register and `siginfo` layouts. The only crate with `unsafe`. |
| `ldb-kvm` | shell | KVM calls, guest memory mapping, virtual CPU run loop |
| `ldb-target` | shell | Backends. Now: ptrace control of one Linux x86-64 process and its threads, all-stop, from a dedicated tracer thread (launch and attach, breakpoints, hardware debug registers, stop events, `/proc`). Later: virtual machine, recording |
| `ldb-session` | shell | The debug session behind `ldbd`: ELF files and the symbol index of each module, unwinding and inline frames against the live process, variables, commands and their output under a token budget, journal, daemon and client protocol (in progress) |
| `ldb` | shell | The `ldb` client and `ldbd` daemon binaries, thin `main` functions over `ldb-session` (in progress) |
| `ldb-viz` | shell | The live viewer hub of section 5.8: session discovery, event folding, loopback HTTP with Server-Sent Events, the embedded page (in progress) |
| `ldb-v8`, `ldb-linux` | layer | Target knowledge |

Core crates may depend only on other core crates. They stay separate Cargo crates, so the dependency order is enforced by Cargo and each has its own tests, but they are translated to Lean together: `charon cargo --merge-crates` over all core packages gives one LLBC crate, `ldb_core`, and Aeneas one Lean file, which `scripts/split_generated.py` cuts into one module per crate (`proofs/Generated/LdbBytes.lean`, …), each importing the modules of the crates it uses. Each Rust item appears once, named by its crate path (`ldb_core.ldb_bytes.read.u32_le`), so a theorem proven about `ldb-bytes` applies unchanged to the `ldb-elf` code that calls it. Translating crates one at a time instead either turns the dependency's functions into axioms or copies their definitions into the dependent crate's namespace; see `docs/aeneas-notes.md`.

Crates present on 2026-12-05: `ldb-bytes`, `ldb-elf`, `ldb-inflate`, `ldb-line`, `ldb-dwarf`, `ldb-x86`, `ldb-cfi`, `ldb-expr`, `ldb-unwind`, `ldb-symbols`, `ldb-scope`, `ldb-fmt`, `ldb-cexpr`, `ldb-cxx`, `ldb-disasm`, `ldb-probe` (core, all sixteen listed in `core/GATED`); `ldb-sys`, `ldb-target` (shell), `ldb-session`, `ldb` and `ldb-viz` (shell: the daemon's session, the `ldb`/`ldbd` binaries, the live viewer hub). `ldb-btf`, `ldb-ctl`, `ldb-trace`, `ldb-vm`, `ldb-kvm` and the layer crates do not exist yet.

### 7.3 Rules for core code

Taken from the limitations Aeneas documents today, plus conservative choices of ours:

- No `unsafe`, no threads, no external crates.
- No `return` inside nested loops; no `break` or `continue` to an outer loop.
- No generic instantiated with a mutable reference.
- No trait objects and no interior mutability (our rule; we have not confirmed Aeneas's position).
- Use only standard-library items that Aeneas models, or write the model.
- Every core crate must extract in CI on every commit.
- Follow the "Writing core Rust" checklist at the top of `docs/aeneas-notes.md` (what the pinned Charon/Aeneas reject, and what keeps the translation small enough to prove).

## 8. Verification

Pipeline: `charon cargo --preset=aeneas --merge-crates`, run once over all core crates, produces one LLBC file; `aeneas -backend lean` produces one Lean file of definitions, which `scripts/split_generated.py` cuts into one module per crate (`Generated.LdbBytes`, `Generated.LdbElf`, …, and `Generated.Std` for standard-library items), each importing the modules of the crates it uses and holding its declarations in an order that depends only on that crate; proofs live beside them in a Lake project and import the modules of the crates they are about, so a change to a crate rebuilds only its module, the modules above it and the proofs about those crates. Charon and Aeneas are pinned to commits.

The gate is `scripts/check.sh`: `cargo test --workspace`, the tests of the splitter, the merged translation of the crates listed in `core/GATED` cut into per-crate modules (failing on any Charon, Aeneas or splitter error, on any `axiom` and on any `sorry` in the output; Aeneas runs on at most 8 CPUs, its fastest setting on the development host, and holds an exclusive lock on a file shared by all checkouts on the machine, so two translations never run at once), a diff against the committed `proofs/Generated/*.lean`, a check that every proof file is reachable from the Lake roots and swept by an axiom check, `lake build` of the proofs and of the per-crate axiom checks in `proofs/AxiomCheck/` (any theorem depending on an axiom other than `propext`, `Classical.choice`, `Quot.sound` fails the build), and a scan for `sorry`, `admit`, hand-written axioms and `native_decide`. `cargo test` runs with `opt-level = 2` and overflow checks and debug assertions explicitly on (`[profile.test]` in `Cargo.toml`), since the mutation tests rely on overflow panicking. Aeneas, the slowest step, and the splitter are deterministic; the gate skips both when the LLBC, the Aeneas binary and command line, the splitter and the checked-in Lean all match the hashes `--update` recorded in `proofs/Generated/LdbCore.cache` (a changed core crate changes the LLBC and always reruns them). The Lake libraries have explicit roots (`proofs/Proofs.lean`, `proofs/AxiomCheck.lean`, one root file per crate), so a proof file is built only once it is listed and one agent's draft cannot break another's build. On 2026-12-05 all twelve core crates are gated and translate together; `ldb-bytes`, `ldb-elf`, `ldb-inflate`, `ldb-line`, `ldb-dwarf`, `ldb-x86`, `ldb-cfi` and `ldb-expr` are proven at L1, LEB128 at L2 (round trip), and part of the `ldb-expr` evaluator at L3. See the Status section. Shared proof infrastructure is in `proofs/Proofs/Common/`; `docs/proof-guide.md` describes how to prove a new crate.

Defects found by verification so far (each fixed in the Rust, with the tests unchanged and passing). None was reachable through the public parse entry points and constructors; each was reachable on arguments the functions accept: any caller-supplied table, any value of a struct (the Lean functions take every value of a structure, private fields or not), a 32-bit `usize`.

1. `ldb-inflate`, `huffman::decode`: `entry_value(e) as usize + sub` could overflow a 32-bit `usize` for a table entry with a link width of 32 or more, which `decode` (public, any caller-supplied table) accepted. Unreachable with tables made by `huffman::build`. Now `checked_add`, failing with `InvalidSymbol`.
2. `ldb-line`, `parse_header`: `pos += offset_size as usize` was unchecked; it could overflow for an `offset_size` other than 4 or 8 on a unit near `usize::MAX` long. `LineProgram::parse` only produces 4 or 8. Now a checked addition.
3. `ldb-line`, `special`: computed `opcode - opcode_base` unchecked, relying on its caller's `opcode >= opcode_base` test. It now receives the already-adjusted opcode, subtracted by the caller after the test.
4. `ldb-cfi`, `restore_state` (`DW_CFA_restore_state`): read `stack[depth - 1]` for any `depth`, out of bounds for `depth > MAX_STACK` (8). Only `remember_state` raises `depth`, and only up to `MAX_STACK`, so an `UnwindContext` built by `new` never has it. Now `depth == 0 || depth > MAX_STACK` fails with `StackUnderflow`.
5. `ldb-cfi`, `EhFrameHdr::entry`: computed the table entry size `2 * value_size as u64` unchecked. `EhFrameHdr::parse` only produces a value size of 2, 4, 8 or the address size (a `u8`), and the header is a private field. Now `checked_mul`.
6. `ldb-x86`, `two_byte`, `vex`, `xop`, `evex`, `rex2`: computed `p.len + k` for the caller-supplied `Prefixes`, which overflows for `p.len` near `usize::MAX`; they relied on `scan_prefixes`, which keeps `p.len` below 15. Each now starts with `if p.len >= MAX_LEN { return Err(TooLong) }`.
7. `ldb-x86`, `finish`: computed `insn.opcode_pos + 1` and `disp_pos + insn.disp_size` for any `insn`, which overflows for a large `opcode_pos` or `disp_size`; every caller passes an `insn` from `start`, where both are small. It now returns `TooLong` for `opcode_pos >= 15` and sets `disp_size = 0` before reading ModRM.

Open items:

- `ldb-inflate`: the claim that `fill_codes`' "table full" error is unreachable for complete codes (the Huffman table size) is not proven for the dynamic tables. It is not needed for L1 (that branch returns `Err`, inside the bounds); for the code-length table and both fixed tables it holds because no subtable is created when the longest code fits the root table.
- `ldb-expr`: the functional specification (`exec_spec`, L3 for the pure stack, arithmetic and comparison operations) does not cover `shra`, nor `abs`, `div`, `mod` and typed values.
- `ldb-cfi`: no proof yet that no function returns `Err(NoProgress)` (the `next <= off` checks in `run` and `find_fde_linear` are not shown dead, although the postconditions of `step` and `entry_header` make them so), and the row computation is not proven functionally correct (that the row returned covers the PC, `location <= pc < end`, and holds the rules the CFI program sets).

Three levels:

| Level | Claim | Applies to |
| --- | --- | --- |
| L1 | Total on all inputs: no panic, no out-of-bounds access, no overflow, terminates | Every core crate. The device models in `ldb-vm` matter most here after the parsers, since the guest controls their input. |
| L2 | Stated invariants and round trips hold | LEB128, breakpoint insert and remove, index structures, inflate against a Lean model |
| L3 | Matches a Lean specification of the behaviour | Call-frame rule interpreter, DWARF expression evaluator, unwinder step |

What the proofs do not cover: the shell, the knowledge layers, and whether our Lean specifications match the DWARF standard, which has no formal definition. The trusted base is rustc, Charon, Aeneas, Lean's kernel and our specifications. Charon is beta and lists a known unsoundness issue.

Testing complements proofs: fuzzing of every parser, and differential tests against existing tools as oracles if decision D3 allows.

## 9. Time model

| Tier | Mechanism | Deterministic | Milestone |
| --- | --- | --- | --- |
| T0 | Live process only | no | M2 |
| T1 | Checkpoints by forking the stopped process | no | M4 |
| T2 | Record and replay: record system call results, signals and timing instructions; run one thread at a time; place asynchronous events by a hardware counter of retired branches | yes | M4 |
| T3 | Whole-guest snapshots in our hypervisor, incremental through dirty-page tracking | no | M5 (deferred, D8) |
| T4 | Deterministic guest replay: one virtual CPU, all device input owned and logged by us, interrupts placed by a counter | yes | after M6, unscheduled |

Finding on the development host (WSL2, AMD Ryzen 9 9950X3D): hardware counters for instructions, branches and retired conditional branches open and count. Whether counter-overflow interrupts land precisely enough for replay under this hypervisor is untested. A spike settles that before T2 is designed in detail.

## 10. Milestones

Order and exit criteria only. No dates until M0 gives a measured pace.

| Milestone | Scope | Exit criterion |
| --- | --- | --- |
| M0 Foundations | Toolchain, workspace, pinned Charon and Aeneas, extraction and proof checking in CI | `ldb-bytes` extracted with LEB128 proven at L2 |
| M1 Static | ELF, DWARF, inflate, index, x86 length decoder | Symbol, line and type queries on `d8` and `vmlinux` meet N-1 to N-3 |
| M2 Live | ptrace backend, breakpoints, unwinding, values, daemon and client | Backtrace with arguments at a `d8` crash, under budget |
| M2v Live viewer | Event bus and snapshots in `ldbd`, `ldb-viz` hub, page, `ldb viz`, `events.jsonl` (section 5.8) | Watching the crash-triage and deadlock example sessions in the browser shows each stop's registers, stack, code, source, frames, variables and the agent's commands within 1 s of the stop; a subscriber that never reads leaves the agent's command latency unchanged within measurement noise; no route or socket accepts a command |
| M3 Experiments | Probe engine, aggregation, journal, parallel readers | An agent solves the seeded bug set without single-stepping |
| M4 Time | Checkpoints, then record and replay | "Last write to this address" answered on a recorded `d8` run |
| M5a Hypervisor (deferred, D8) | KVM backend, boot protocol, serial console, initramfs | An unmodified kernel boots to a shell on the serial console |
| M5b Kernel debugging (deferred, D8) | Guest memory and registers, page-table walk, breakpoints, kernel symbol handling | Breakpoint and structure walk in a chosen subsystem |
| M5c Guest state (deferred, D8) | Snapshots, dirty-page tracking, page-protection watchpoints, virtio block and network | Restore a snapshot and reach the same breakpoint again |
| M6 Layers | V8 and kernel knowledge | Heap objects and generated-code frames readable in `d8` |

## 11. Success measures

A fixed set of seeded bugs in `d8`-sized and kernel targets, each with a known root cause. For each, an agent is given the binary and a symptom.

- Solve rate.
- Tool calls and tokens per solved task.
- Share of responses that hit the budget and needed `more`.
- The same agent with a conventional debugger as the comparison, if decision D3 allows.

## 12. Risks

| Risk | Effect | Response |
| --- | --- | --- |
| Scope: DWARF, a decoder and record/replay from scratch are each large | Slow path to a usable tool | Strict milestone order; M2 is useful alone |
| Charon and Aeneas change or reject code we need | Core code must be rewritten | Extraction in CI from the first commit; pinned versions; simple Rust |
| Proof effort grows faster than code | Verification stalls | L1 everywhere first; L3 only where listed |
| Replay needs precise counter interrupts that WSL2 may not give | T2 does not work on the development host | Spike before M4; fall back to a bare-metal Linux host |
| 19 GB of memory is tight for building and indexing V8 with debug info | M1 targets missed | Lazy parsing; split DWARF; raise the WSL memory limit |
| Our own hypervisor is a second large project | Kernel debugging arrives late | Deferred (D8) until userspace debugging, experiments and record/replay are done. Scope stays fixed to Linux guests and three devices. |
| KVM here is nested under WSL2 | Guest debug features or performance may differ from bare metal | Check each KVM feature we rely on at the start of M5a |
| Compressed sections use zstd | Some binaries will not open | zlib first; require uncompressed or add zstd later |
| V8 internals change every release | The V8 layer rots | Key the layer by version; derive layouts from debug info where possible |
| Viewer snapshots cost time at every stop | The agent's next command waits | Built only when someone is watching, after the answer is sent, abandoned when the next command arrives; a latency test guards it |

## 13. Decisions

Settled on 2026-12-02.

| ID | Decision | Outcome |
| --- | --- | --- |
| D1 | Dependency policy | Core has none. Shell uses only raw system call bindings. |
| D2 | Kernel targets | Our own hypervisor on KVM. No QEMU and no remote stub. |
| D3 | Existing debuggers as test oracles and as the evaluation baseline | Allowed for tests and evaluation, never shipped or called at run time. |
| D4 | Proof ambition | L1 everywhere, L2 and L3 as listed in section 8. |
| D5 | Stripped binaries | Out of scope until after M3. |
| D6 | Primary workload | Vulnerability research and crash triage. This picks the seeded bug set. |
| D7 | Name | `llmdbg`, with `ldb` and `ldbd`. |
| D8 | When to build the kernel hypervisor (M5) | Deferred, decided 2026-12-05. Userspace work (M3, M4, M6) comes first; D2 still says how kernel targets will be done when M5 resumes. Kernel requirements F-50 to F-57 stay in the document but are not scheduled. |

Live viewer decisions, settled on 2026-12-05:

| ID | Decision | Outcome |
| --- | --- | --- |
| V1 | Browser transport | Server-Sent Events. |
| V2 | May the viewer request more data than each snapshot holds? | No. It shows only what the daemon published. |
| V3 | Show the exact text the agent received | Yes, in the activity tab. |
| V4 | Viewing from another machine | Not built in; forward the port over SSH. |
| V5 | Keep a session's history after its daemon exits | Yes: `events.jsonl` in the session directory, capped at 64 MB. |
| V6 | Assembly syntax in the code pane | Intel. |

## 14. Development host

Checked on 2026-12-02: WSL2, kernel 6.18, AMD Ryzen 9 9950X3D, 32 threads, 19 GB memory, ptrace unrestricted. Installed: Rust 1.100.0 stable through rustup (Charon builds with its pinned `nightly-2026-11-25`), Lean 4 v4.36.0 through elan 4.5.0 (with Mathlib prebuilt from its cache), OCaml 5.3.0 through opam for Aeneas; Charon and Aeneas are built from the commits in `tools/PINS` by `tools/build-aeneas.sh`. Nix is not installed.

KVM, nested under WSL2: API version 12; creating a virtual machine and a virtual CPU succeeds; it reports guest debug, read-only memory slots, the dirty-page ring, in-kernel interrupt controller and user-space MSR handling. No guest has been run yet. QEMU is installed and is usable as a test oracle under D3.

## Status

Measured on 2026-12-05 on the development host, in the working tree of that day (other agents' uncommitted work included). Rust lines are `wc -l` of `src/**/*.rs` (including in-file unit tests) and of `tests/**/*.rs`; tests are the count from `cargo test -p <crate> -- --list`. The sixteen core crates listed in `core/GATED` translate together in one merged Charon/Aeneas run with no errors, no `axiom` and no `sorry`: 126,880 lines of Lean, 5.1 MB, cut into 17 modules (one per crate, and `Std`) of 34 to 24,519 lines in `proofs/Generated/`. Timings of that run measured when twelve crates were gated (74,558 lines in 13 modules): Charon 8.5 s; Aeneas 116-139 s wall, 1,500-2,000 s CPU, 6.2 GB peak with its default of 32 domains, 37-44 s and 5.2-5.6 GB on the 8 CPUs the gate gives it; Lean built the 13 modules in 78 s summed, at most 1.9 GB for one; see "Scaling the translation" in `docs/aeneas-notes.md`. Proofs exist for eight crates (`proofs/Proofs/`, 12,651 lines of Lean with the shared `Common` lemmas and the root files); the other eight are translated and type-checked by Lean, with no theorem about them yet.

| Crate | Rust lines (src / tests) | Tests | Translation | Proof level reached |
| --- | --- | --- | --- | --- |
| `ldb-bytes` | 362 / 0 | 8 | gated, translates | L1 for every function of `read` (exact error condition and value) and of `leb128`; L2 LEB128 round trip |
| `ldb-elf` | 1,211 / 1,436 | 16 | gated, translates | L1 for every function, including derived `Clone`/`PartialEq`; returned slices are sub-lists of the file |
| `ldb-inflate` | 1,093 / 1,864 | 21 | gated, translates | L1 for every function; `&mut` buffers keep their length; `adler32` equals a Lean Adler-32 |
| `ldb-line` | 1,397 / 1,912 | 19 | gated, translates | L1 for every function; `step` progresses inside the unit; returned slices are sub-lists of the sections; `NoProgress` unreachable from `parse`, `step`, `find_row` |
| `ldb-dwarf` | 2,467 / 2,771 | 17 | gated, translates | L1 for every function, with cursor-progress postconditions |
| `ldb-x86` | 1,562 / 2,107 | 18 | gated, translates | L1 for every function; decoded layout (`1 ≤ len ≤ 15`, fields in order inside the instruction); locality (the result depends only on the 15 bytes at the offset); direct branch targets of `flow` |
| `ldb-cfi` | 1,899 / 2,990 | 19 | gated, translates | L1 for every function, with no precondition; the interpreter invariant (stack depth at most 8, every expression range inside the section) kept by every state update and by `run`; a returned FDE's CIE pointer is neither the FDE nor another FDE; `find_fde` returns an FDE that contains the PC |
| `ldb-expr` | 2,284 / 4,178 | 25 | gated, translates | L1 for every function; the state invariant (stack at most 64 values, call depth at most 8) established and preserved by `step` and `run`; `run`'s fuel accounting; L3 slice: the pure stack, arithmetic and comparison operations match a Lean specification (not `shra`, `abs`, `div`, `mod`, typed values) |
| `ldb-unwind` | 1,512 / 2,431 | 36 | gated, translates | none yet |
| `ldb-symbols` | 3,525 / 2,466 | 11 | gated, translates | none yet |
| `ldb-scope` | 2,981 / 4,113 | 17 | gated, translates | none yet |
| `ldb-fmt` | 8,134 / 3,915 | 32 | gated, translates | none yet |
| `ldb-cexpr` | 9,593 / 5,438 | 36 | gated, translates | none yet |
| `ldb-cxx` | 3,416 / 4,080 | 26 | gated, translates | none yet |
| `ldb-disasm` | 4,325 / 2,151 | 19 | gated, translates | none yet |
| `ldb-probe` | 2,786 / 886 | 27 | gated, translates | none yet |
| `ldb-sys` (shell) | 1,557 / 0 | 14 | shell, not translated | shell, not verified |
| `ldb-target` (shell) | 3,398 / 1,777 | 64 | shell, not translated | shell, not verified |
| `ldb-session` (shell) | 20,302 / 304 | 41 | shell, not translated | shell, not verified |
| `ldb` (shell) | 12 / 4,966 | 85 | shell, not translated | shell, not verified |
| `ldb-viz` (shell) | 3,387 / 1,609 | 41 | shell, not translated | shell, not verified |

`scripts/check.sh` passes in about 1.5 minutes when the core and the proofs are unchanged (87.6-90.6 s on 2026-12-05, sixteen crates): 73-76 s for `cargo test --workspace` (its test binaries took 143.6 s before the slow tests ran their independent work on several threads on 2026-12-05, about 79 s after; `docs/shell-notes.md`), 13 s for the translation stage (8-9 s with twelve crates; Charon only: Aeneas and the split are skipped because the LLBC, the Aeneas binary and command line, the splitter and `proofs/Generated` match `proofs/Generated/LdbCore.cache`), 1-6 s for `lake build`, 0.1 s for the proof-roots check and the splitter tests. With `--no-cache`, or after a core change, Aeneas runs and the translation stage takes 46-47 s (106-123 s before Aeneas was limited to 8 CPUs on 2026-12-05). Since the proofs import per-crate modules (2026-12-05), what `lake build` redoes after a new translation depends on the crate that changed: 9 s for `ldb-fmt` (its module only; no proof is about it yet), 90 s for `ldb-bytes` (every module and proof above it, 470 s of CPU summed over 88 modules; at most 3.3 GB for one Lean process), against 143-168 s for any core change before; from an empty `proofs/.lake/build` it takes 91-100 s (96 modules; Mathlib prebuilt), and a full `check.sh --update --no-cache` from there 245 s (328 s before).
