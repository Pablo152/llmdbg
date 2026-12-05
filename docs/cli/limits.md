# limits: what ldb cannot do yet, and what instead

- No source-level stepping (`next`/`step`); use breakpoints, `until`, `finish`, `stepi`,
  or an experiment that probes the lines you care about (`ldb help running`).
- No conditional breakpoints or ignore counts as such: an experiment does both
  (`ldb help breakpoints`, `ldb help experiments`).
- No way to type input to the program: stdin is `/dev/null` or `open --stdin FILE`; its
  stdout/stderr are a pseudo-terminal (`ldb help running`).
- Forked children are not followed (they run on, detached); `exec` re-resolves breakpoints
  in the new program and continues.
- `finish` reports the raw `rax`, not a typed return value (`ldb call` gives typed values).
- Expressions: no function calls, assignment, `++`/`--`, floating-point arithmetic,
  integer arithmetic wider than 64 bits, `m[k]` on a map, virtual base classes or string
  literals; no mixing of the frame's variables with another module's globals in one
  expression (`ldb help expressions`).
- Variables: entry values and call-site parameters are not used, no vector/x87
  registers, no thread-local variables (`ldb help values`).
- Watchpoints: hardware only, at most 32 bytes in all (`ldb help watch`).
- `call`: integer and pointer arguments only (at most six), no structure or `long double`
  returns, no member-call syntax, no string literals; only the calling thread runs
  (`ldb help call`). `set`: no bit fields, no `long double`, registers of frame 0 only
  (`ldb help set`).
- Experiments: no probes on system calls or signals; about 40-60 µs per hit
  (`ldb help experiments`).
- Symbols: split DWARF type units in `.dwp` packages, zstd-compressed sections and full
  C++ demangling are not supported (`ldb help symbols`).
- `disas`: APX EVEX map 4 and a few rare extensions show as `(bad)` (`ldb help code`).
