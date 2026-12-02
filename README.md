# llmdbg

A binary debugger whose operator is an LLM agent, not a person. Written from scratch in Rust: no existing debugger, debug-info library or disassembler is reused.

The debugger's logic lives in a pure core (`core/`) that is translated to Lean 4 with [Charon](https://github.com/AeneasVerif/charon) and [Aeneas](https://github.com/AeneasVerif/aeneas) and proven there (`proofs/`). A small unverified shell (`shell/`) makes the system calls.

Status: early. The core parsers and the ptrace backend exist; the daemon, client and probe engine do not yet. See `docs/PRD.md` for requirements, design and a per-crate status table.

## Layout

| Path | Contents |
| --- | --- |
| `core/` | Verified core crates: ELF, DWARF, line tables, call-frame info, DWARF expressions, zlib, x86-64 decoder, unwinder, symbol index. Safe Rust, no dependencies, no I/O. |
| `shell/` | `ldb-sys` (raw system calls, the only `unsafe`) and `ldb-target` (ptrace process backend). |
| `proofs/` | Lean project. `Generated/` is Aeneas output; `Proofs/` holds the hand-written proofs; `AxiomCheck/` fails the build if a theorem depends on a non-standard axiom. |
| `scripts/check.sh` | The gate: tests, translation, comparison with the checked-in Lean, proof build and proof hygiene. |
| `docs/` | `PRD.md`, `aeneas-notes.md` (Rust shapes Aeneas accepts), `proof-guide.md`, `shell-notes.md`. |
| `tools/` | `PINS` (Charon and Aeneas commits) and `build-aeneas.sh`. |

## Building and checking

```sh
tools/build-aeneas.sh      # builds the pinned Charon and Aeneas under tools/aeneas
scripts/check.sh           # prints "check: OK" when everything passes
```

Requires Rust, elan (Lean), opam and OCaml 5.3.0. Linux x86-64 only.
