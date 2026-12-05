# llmdbg

A binary debugger whose operator is an LLM agent, not a person. Written from scratch in Rust: no existing debugger, debug-info library or disassembler is reused.

The debugger's logic lives in a pure core (`core/`) that is translated to Lean 4 with [Charon](https://github.com/AeneasVerif/charon) and [Aeneas](https://github.com/AeneasVerif/aeneas) and proven there (`proofs/`). A small unverified shell (`shell/`) makes the system calls.

Status: early. The core parsers, the ptrace backend, and a first daemon and client (`ldb`, `ldbd`: breakpoints, runs with deadlines, backtraces with inlined frames and arguments, registers, memory, variables, output under a token budget, a journal) and experiments (`ldb experiment`: probes with conditions and captures run in the daemon, aggregated into bounded tables by the `ldb-probe` core crate) exist. See `docs/PRD.md` for requirements, design and a per-crate status table, and `docs/cli.md` for the commands.

## Layout

| Path | Contents |
| --- | --- |
| `core/` | Verified core crates: ELF, DWARF, line tables, call-frame info, DWARF expressions, zlib, x86-64 decoder, unwinder, symbol index, experiments (`ldb-probe`). Safe Rust, no dependencies, no I/O. |
| `shell/` | `ldb-sys` (raw system calls, the only `unsafe`), `ldb-target` (ptrace process backend), `ldb-session` (the session daemon's logic: symbols, unwinding, variables, commands, output budget, journal, protocol) and `ldb` (the `ldb` client and `ldbd` daemon binaries, end-to-end tests). |
| `proofs/` | Lean project. `Generated/` is Aeneas output, one module per crate; `Proofs/` holds the hand-written proofs; `AxiomCheck/` fails the build if a theorem depends on a non-standard axiom. `Proofs.lean` and `AxiomCheck.lean` are the build roots: a proof file is built once a root imports it. |
| `scripts/check.sh` | The gate: tests, translation cut into one Lean module per crate by `scripts/split_generated.py` (Aeneas skipped while its inputs are unchanged), comparison with the checked-in Lean, proof roots, proof build and proof hygiene. |
| `docs/` | `PRD.md`, `cli.md` (the `ldb` command reference and output rules, written for an LLM operator), `examples/` (real sessions), `aeneas-notes.md` (Rust shapes Aeneas accepts), `proof-guide.md`, `shell-notes.md`. |
| `tools/` | `PINS` (Charon and Aeneas commits) and `build-aeneas.sh`. |

## Building and checking

```sh
tools/build-aeneas.sh      # builds the pinned Charon and Aeneas under tools/aeneas
scripts/check.sh           # prints "check: OK" when everything passes
```

Requires Rust, elan (Lean), opam and OCaml 5.3.0. Linux x86-64 only.

## Using the debugger

```sh
cargo build --release -p ldb          # target/release/ldb and ldbd
target/release/ldb open ./prog -- args
target/release/ldb run --deadline 20
target/release/ldb bt
```

`docs/cli.md` is the reference (and the instructions to give an agent); `docs/examples/`
shows complete sessions.
