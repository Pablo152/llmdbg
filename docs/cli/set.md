# set: write a variable or register (modifies it)

> **Warning: `ldb set` writes the program's memory or registers; afterwards it is no longer the unmodified program (the status line says `MODIFIED`).**

Every other command (`print` included) only reads, except `ldb call` (`ldb help call`). The
marker stays until the process ends; `ldb status` lists the changes; `ldb run --restart`
starts an unmodified process. Typical use: test a hypothesis or a fix before answering
(set the value the code should have computed, then `continue` and see whether the symptom
goes away). To apply a value at every hit of a location without stopping, use an
experiment's `set` statement (`ldb help experiments`).

**`set <lvalue> = <expr> [--frame F]`** — write a value: a variable, a member, an element,
an object through a cast pointer (`*(int *)0x4052a0`), or a register of frame 0 (`$rax`,
`$pc`, `$rsp`, `eflags`; `$eax`, `$r8d`: the low half, zero-extended; backtraces are then
computed from the new registers). A variable that frame 0 keeps in a register at its pc
(`print` says `location register rsi`) is set by writing that register. Both sides
are C expressions evaluated as `print` evaluates them, in frame `f0` (or `--frame F`), and
the value is converted by C's assignment rules, refusing what would lose information
unless the cast is written: an integer that does not fit (`300` into an `unsigned char`:
`fix: (unsigned char)300`), a floating-point value into an integer, a nonzero integer into
a pointer (`(struct node *)0x4052a0`), a double that a float cannot hold exactly. A
structure takes a structure of the same type; arrays and bit fields are refused. The
answer gives the old and the new value rendered by type:

```
$ ldb set 'depth_limit = 10'
set depth_limit = 10: 3 -> 10
note: wrote 4 bytes at 0x403038; the status line says MODIFIED until the process ends
[stopped e25 breakpoint b4 in t4 | 1 thread | pid 1511846 | MODIFIED by 1 set | gaps]
```

A control command: refused while the target runs. Limits: no bit fields, no `long double`,
registers of frame 0 only.
