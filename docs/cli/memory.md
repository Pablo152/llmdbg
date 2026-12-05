# memory: mem, address expressions

**`mem <address-expr> [length]` (x)** — memory as 16-byte hex + ASCII lines (default 64
bytes, at most 1 MiB; length may be an expression). Unreadable bytes show as `??` and the
header lists the unreadable ranges. Needs the stopped process (`busy` during another
client's run).

```
mem 0x7fffffffd900 32 bytes (??)
0x7fffffffd900: e0 d9 ff ff ff 7f 00 00  33 14 40 00 00 00 00 00  ........3.@.....
```

To search memory for a value, a string or bytes: `ldb help find`. To read a typed object
at an address: `ldb print '*(struct node *)0x4052a0'` (`ldb help expressions`).

## Address expressions

Used by `mem`, `info`, `disas`, `find`, `break *...`: terms joined with `+` and `-`.

| Term | Value |
| --- | --- |
| `4096`, `0x7ffe0010` | Numbers (decimal or hex; `_` allowed). |
| `$rax` ... `$r15`, `$rip`/`$pc`, `$rsp`/`$sp`, `$rbp`/`$fp`, `$eflags`/`$rflags`, `$fs_base`, `$gs_base`, `$orig_rax` | Registers of frame 0 of the stopped thread (or `--thread`). |
| `walk`, `geo::Rect::area` | A function's entry (its first location when several; real functions before inlined copies). |
| `counter` | A global variable's address (ELF symbol). |

Anything else is a C expression of frame 0, as `print` evaluates it: a pointer or integer
gives its value, an object in memory its address (`ldb mem '&r->part' 16`, `ldb mem
'p->buf' 32`, `ldb mem '*node' 24`).

Quote `$` in the shell: `ldb mem '$rsp+16' 32`. Before `run`, addresses of a PIE program
are link-time addresses.
