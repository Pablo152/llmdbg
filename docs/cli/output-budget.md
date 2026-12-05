# output-budget: answer shape, token budget, cut output, more

## The shape of an answer

Every answer has the same shape, in text and in JSON (`ldb help json`).

**Text.** A header line (what this is), then items one per line, then notes, then exactly
one status line (`ldb help stops`):

```
bt t1 at e1: 5 frames, 3 below main hidden (--full shows them); ids e1.fN   <- header
f0 0x401275 walk (prog.c:29)                                                <- items
f1 0x401433 main (prog.c:68)
note: ...                                                                   <- notes
[stopped e1 SIGSEGV in t1 | 1 thread | pid 73659 | prog-gcc-O0]            <- status
```

An error replaces the header and items with `error:` and `fix:` lines (`ldb help errors`).

## Budget

- Every answer fits a token budget: default 1500, `--budget N` for one call (minimum 1).
  Raise it for one call when you need the whole thing at once; lower it to keep a call
  cheap. In a batch the budget is shared (`ldb help batch`); `ldb help <topic>` prints the
  whole topic whatever the budget.
- Tokens are **estimated as ceil(bytes / 3)** of the rendered answer (text or JSON,
  whichever you asked for). That is conservative for prose and code; hex-dense output
  (memory dumps, registers) can tokenize at about 2.5 bytes per token, so real use there
  may exceed the estimate by about 20%.
- The budget is enforced in one place, the renderer (`out::render`), for every command.
  The header, the notes, the truncation line and the status line are always printed;
  items are added in order while they fit; at least one item is always shown.
- When items are cut, the last line before the status line says how many and how to get
  them, and which budget would have shown everything at once:
  `... 296 more frames not shown (~3322 tokens): ldb more h3 (or all at once: --budget 4800)`
  (JSON: `"more":{"handle":"h3","remaining":296,"tokens":3322,"which":"later","next":"ldb more h3","budget_all":5400}`,
  the budget for the JSON answer). `ldb more h3` returns the next part under its own
  budget, with a new handle if it is cut again; repeating the command with that
  `--budget` returns all of it.
- `journal` and `output` keep the **newest** items: the cut line comes first,
  `... 13 earlier entries not shown (~387 tokens): ldb more h1 (or all at once: --budget 1900)`.
- Handles (`h1`, `h2`, ...) are kept for the session (the last 256); an older one answers
  `handle h7 has expired`.
- Parts of a value left out (`...+4#v1`, `{...#v2}`) have value handles: `ldb help values`.

**`more <hN|vN>`** — the next part of a cut answer (`hN`), or an elided part of a value
(`vN`).
