# llmdbg: product requirements

Status: draft for review, 2026-12-02. `llmdbg` is a working name; the binaries are `ldb` (client) and `ldbd` (daemon).

## 1. Summary

llmdbg is a binary debugger whose only operator is an LLM agent. A person states a goal to the agent; the agent drives the debugger; the person never types a debugger command.

It is written from scratch in Rust. It reuses no existing debugger, debug-info library or disassembler. Most of its logic lives in a pure core that is translated to Lean with Aeneas and proven there. A small unverified shell does the system calls.

It must work on large real targets: V8's `d8` shell with full debug info, and Linux kernel subsystems running in a virtual machine. The virtual machine is our own hypervisor on KVM, so the debugger owns the guest.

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

Kernel targets run in our own hypervisor, built on KVM (decision D2). The debugger owns the virtual machine, so it sees guest state directly and needs no stub or agent inside the guest.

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
| `ldb-btf` | core | BTF parser |
| `ldb-x86` | core | x86-64 instruction length decoder and control-flow classifier (prefixes, ModRM/SIB, the legacy opcode maps as 256-entry tables); full operand text later |
| `ldb-unwind` | core | Unwinder over a register set and a memory oracle |
| `ldb-ctl` | core | Breakpoint table, stop-event state machine, thread model |
| `ldb-probe` | core | Expression language, probe and experiment engine, aggregation |
| `ldb-fmt` | core | Typed value rendering under a budget |
| `ldb-trace` | core | Recording format, index, time queries |
| `ldb-vm` | core | Guest page-table walker, Linux boot parameters, device models (serial, virtio queues), snapshot format |
| `ldb-sys` | shell | Raw system calls. The only crate with `unsafe`. |
| `ldb-kvm` | shell | KVM calls, guest memory mapping, virtual CPU run loop |
| `ldb-target` | shell | Backends: ptrace process, virtual machine, recording |
| `ldbd` | shell | Daemon, session, journal, caches |
| `ldb` | shell | Client |
| `ldb-v8`, `ldb-linux` | layer | Target knowledge |

Core crates may depend only on other core crates. They stay separate Cargo crates, so the dependency order is enforced by Cargo and each has its own tests, but they are translated to Lean together: `charon cargo --merge-crates` over all core packages gives one LLBC crate, `ldb_core`, and one Lean module, `proofs/Generated/LdbCore.lean`. Each Rust item appears there once, named by its crate path (`ldb_core.ldb_bytes.read.u32_le`), so a theorem proven about `ldb-bytes` applies unchanged to the `ldb-elf` code that calls it. Translating crates one at a time instead either turns the dependency's functions into axioms or copies their definitions into the dependent crate's namespace; see `docs/aeneas-notes.md`.

Crates present on 2026-12-02: `ldb-bytes`, `ldb-elf`, `ldb-inflate`, `ldb-line`, `ldb-dwarf`, `ldb-x86`, `ldb-cfi`, `ldb-expr` (core). No shell crate exists yet.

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

Pipeline: `charon cargo --preset=aeneas --merge-crates`, run once over all core crates, produces one LLBC file; `aeneas -backend lean` produces one Lean module of definitions; proofs live beside them in a Lake project. Charon and Aeneas are pinned to commits.

The gate is `scripts/check.sh`: `cargo test --workspace`, the merged translation of the crates listed in `core/GATED` (failing on any Charon or Aeneas error or any `axiom` in the output), a diff against the committed `proofs/Generated/LdbCore.lean`, `lake build` of the proofs and of the per-crate axiom checks in `proofs/AxiomCheck/` (any theorem depending on an axiom other than `propext`, `Classical.choice`, `Quot.sound` fails the build), and a scan for `sorry`, `admit`, hand-written axioms and `native_decide`. `cargo test` runs with `opt-level = 2` and overflow checks and debug assertions explicitly on (`[profile.test]` in `Cargo.toml`), since the mutation tests rely on overflow panicking. On 2026-12-02 all eight core crates are gated and translate together; `ldb-bytes`, `ldb-elf`, `ldb-inflate`, `ldb-line` and `ldb-dwarf` are proven at L1, and LEB128 at L2 (round trip). See the Status section. Shared proof infrastructure is in `proofs/Proofs/Common/`; `docs/proof-guide.md` describes how to prove a new crate.

Defects found by verification so far (each fixed in the Rust, with the tests unchanged and passing; none was reachable through the public parse entry points):

1. `ldb-inflate`, `huffman::decode`: `entry_value(e) as usize + sub` could overflow a 32-bit `usize` for a table entry with a link width of 32 or more, which `decode` (public, any caller-supplied table) accepted. Unreachable with tables made by `huffman::build`. Now `checked_add`, failing with `InvalidSymbol`.
2. `ldb-line`, `parse_header`: `pos += offset_size as usize` was unchecked; it could overflow for an `offset_size` other than 4 or 8 on a unit near `usize::MAX` long. `LineProgram::parse` only produces 4 or 8. Now a checked addition.
3. `ldb-line`, `special`: computed `opcode - opcode_base` unchecked, relying on its caller's `opcode >= opcode_base` test. It now receives the already-adjusted opcode, subtracted by the caller after the test.

Open item: the inflate claim that `fill_codes`' "table full" error is unreachable for complete codes (the Huffman table size) is not proven for the dynamic tables. It is not needed for L1 (that branch returns `Err`, inside the bounds); for the code-length table and both fixed tables it holds because no subtable is created when the longest code fits the root table.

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
| T3 | Whole-guest snapshots in our hypervisor, incremental through dirty-page tracking | no | M5 |
| T4 | Deterministic guest replay: one virtual CPU, all device input owned and logged by us, interrupts placed by a counter | yes | after M6, unscheduled |

Finding on the development host (WSL2, AMD Ryzen 9 9950X3D): hardware counters for instructions, branches and retired conditional branches open and count. Whether counter-overflow interrupts land precisely enough for replay under this hypervisor is untested. A spike settles that before T2 is designed in detail.

## 10. Milestones

Order and exit criteria only. No dates until M0 gives a measured pace.

| Milestone | Scope | Exit criterion |
| --- | --- | --- |
| M0 Foundations | Toolchain, workspace, pinned Charon and Aeneas, extraction and proof checking in CI | `ldb-bytes` extracted with LEB128 proven at L2 |
| M1 Static | ELF, DWARF, inflate, index, x86 length decoder | Symbol, line and type queries on `d8` and `vmlinux` meet N-1 to N-3 |
| M2 Live | ptrace backend, breakpoints, unwinding, values, daemon and client | Backtrace with arguments at a `d8` crash, under budget |
| M3 Experiments | Probe engine, aggregation, journal, parallel readers | An agent solves the seeded bug set without single-stepping |
| M4 Time | Checkpoints, then record and replay | "Last write to this address" answered on a recorded `d8` run |
| M5a Hypervisor | KVM backend, boot protocol, serial console, initramfs | An unmodified kernel boots to a shell on the serial console |
| M5b Kernel debugging | Guest memory and registers, page-table walk, breakpoints, kernel symbol handling | Breakpoint and structure walk in a chosen subsystem |
| M5c Guest state | Snapshots, dirty-page tracking, page-protection watchpoints, virtio block and network | Restore a snapshot and reach the same breakpoint again |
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
| Our own hypervisor is a second large project | Kernel debugging arrives late | It comes after userspace is useful (M3). Scope is fixed to Linux guests and three devices. |
| KVM here is nested under WSL2 | Guest debug features or performance may differ from bare metal | Check each KVM feature we rely on at the start of M5a |
| Compressed sections use zstd | Some binaries will not open | zlib first; require uncompressed or add zstd later |
| V8 internals change every release | The V8 layer rots | Key the layer by version; derive layouts from debug info where possible |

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

## 14. Development host

Checked on 2026-12-02: WSL2, kernel 6.18, AMD Ryzen 9 9950X3D, 32 threads, 19 GB memory, ptrace unrestricted. Installed: Rust 1.100.0 stable through rustup (Charon builds with its pinned `nightly-2026-11-25`), Lean 4 v4.36.0 through elan 4.5.0 (with Mathlib prebuilt from its cache), OCaml 5.3.0 through opam for Aeneas; Charon and Aeneas are built from the commits in `tools/PINS` by `tools/build-aeneas.sh`. Nix is not installed.

KVM, nested under WSL2: API version 12; creating a virtual machine and a virtual CPU succeeds; it reports guest debug, read-only memory slots, the dirty-page ring, in-kernel interrupt controller and user-space MSR handling. No guest has been run yet. QEMU is installed and is usable as a test oracle under D3.

## Status

Measured on 2026-12-02 on the development host. Rust lines are `wc -l` of `src/*.rs` (including in-file unit tests) and of `tests/*.rs`; tests are the count from `cargo test -p <crate> -- --list`. All eight crates are listed in `core/GATED` and translate together in one merged Charon/Aeneas run with no errors and no `axiom` (`proofs/Generated/LdbCore.lean`: 39,128 lines, 1.7 MB; Aeneas 73-80 s wall, 320 s CPU, 4.9 GB peak; Lean checks it in 32-33 s, 2.8 GB peak).

| Crate | Rust lines (src / tests) | Tests | Translation | Proof level reached |
| --- | --- | --- | --- | --- |
| `ldb-bytes` | 362 / 0 | 8 | gated, translates | L1 for every function of `read` (exact error condition and value) and of `leb128`; L2 LEB128 round trip |
| `ldb-elf` | 1,211 / 1,436 | 16 | gated, translates | L1 for every function, including derived `Clone`/`PartialEq`; returned slices are sub-lists of the file |
| `ldb-inflate` | 1,093 / 1,811 | 21 | gated, translates | L1 for every function; `&mut` buffers keep their length; `adler32` equals a Lean Adler-32 |
| `ldb-line` | 1,397 / 1,885 | 19 | gated, translates | L1 for every function; `step` progresses inside the unit; returned slices are sub-lists of the sections; `NoProgress` unreachable from `parse`, `step`, `find_row` |
| `ldb-dwarf` | 2,467 / 2,743 | 17 | gated, translates | L1 for every function, with cursor-progress postconditions |
| `ldb-x86` | 1,525 / 2,103 | 18 | gated, translates | none yet |
| `ldb-cfi` | 1,891 / 2,960 | 19 | gated, translates | none yet |
| `ldb-expr` | 2,216 / 4,178 | 25 | gated, translates | none yet |

`scripts/check.sh` passes in about 2 minutes when the proofs are already built: 39 s for `cargo test --workspace` (optimised test profile; 151 s before it), 78 s for the translation (now the longest stage; Aeneas peaks at 4.9 GB), 1 s for `lake build`. After a new translation `lake build` takes about 90 s (33 s of it `Generated.LdbCore`, the rest every proof that imports it; Mathlib prebuilt; at most 3 GB for one Lean process), so a full `check.sh --update` is about 5 minutes.
