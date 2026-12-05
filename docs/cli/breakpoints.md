# breakpoints: break, tbreak, delete, breaks, locations

**`break <location> [--temp]` (b)**, **`tbreak <location>`** — set a breakpoint at every
matching location. Location syntax (also for `until` and experiment probes):

| Location | Meaning |
| --- | --- |
| `walk`, `area` | Every function with that name or last component (`geo::Rect::area` matches `area`, as do `ns::f` and a top-level `f`). |
| `geo::Rect::area`, `Rect::area` | Qualified name, or a suffix of it at a `::`. |
| `total`, `geo::total` | Template functions without their arguments (`total<int>`, `total<long>`, ...); `total<int>` for one. |
| `_ZN3geo4Rect4areaEv` | Linkage (mangled) or ELF symbol name. |
| `printf@plt` | A PLT entry (the stub the program calls, not the function). |
| `v8::internal::Heap::CollectGarbage` | Also where DWARF lacks namespaces and classes (line-tables-only builds: `-gmlt`, Chromium's `symbol_level=1`): a qualified name then matches the nested name of mangled ELF symbols (plain names; not templates, constructors or operators). |
| `prog.c:29`, `src/a.c:29` | File (matched by path suffix) and line; a line without code moves to the next line that has code (`line 22 has no code; using 23`). One location per function containing the line (inlined copies included). |
| `*0x401136`, `*add+4`, `*$pc` | An address expression (`ldb help memory`). |

Before `run`, only the program itself is searched; a name not found there stays
**pending** and is resolved when a library that has it is loaded (the debugger stops
briefly at each library load, invisibly). `--temp`/`tbreak`: deleted at its first hit.
Every hit counts (`hits N`).

**`delete <bN|wN...|all>` (d)** — delete breakpoints and watchpoints (`all`: both).

**`breaks` (breakpoints)** — list them with locations (`b4.1`, `b4.2`, ...), hit counts,
pending state and insertion errors, then the watchpoints. A PIE program's locations show
`link 0x... (placed at run)` until it runs.

**Conditional breakpoints and ignore counts** do not exist as such: an experiment does
both (`probe f; if n > 3; stop after 1 hits` stops at the first hit where `n > 3`; `stop
after N hits` at the N-th), and records every hit on the way (`ldb help experiments`).
Breakpoints set with `break` do not stop an experiment.

## Reference

A function breakpoint is placed after the prologue as gdb places it (ldb-scope: the
`prologue_end` row, else the function's second line; at the entry itself for GCC code with
location lists); inlined copies of the function get one location each, at their first
instruction. When a name has a real function somewhere (libc's `free`), inlined copies of
another module's private helper with the same name are not used. A `file:line` between two
functions gets no location (as in gdb); a line without code inside a function moves to the
next line that has code.

```
b1 target_fn at 0x401233 target_fn (prog.c:25) hits 0
b4 lib_compute pending: no location yet (resolved when a library that has it loads) hits 0
b5 main [temp] at 0x40139f main (prog.c:64) hits 0
```

A breakpoint stop:

```
e2 breakpoint b1 (hit 1) in t1 at 0x401233 target_fn (prog.c:25)
f0 0x401233 target_fn (prog.c:25)
f1 0x4014f7 main (prog.c:75)
```

A breakpoint on an inlined function stops in it, not in a call it makes at its first
instruction (`ldb help stack`, inlined frames).
