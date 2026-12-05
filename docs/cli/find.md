# find: search memory for a value, string or bytes

**`find <pattern> in <where> | find <pattern> <start> <len> [--size 1|2|4|8]`** — search
the stopped process's memory (gdb's `find`). The pattern is a value (a number or an
address expression, little-endian, `--size` bytes: default 4 if it fits in 32 bits, else
8; matched only at addresses aligned to its size), a string (`'"text"'`, without its
terminating NUL; `\n \t \r \0 \\ \" \xNN` escapes) or bytes (`bytes:de ad be ef`), both matched at
any address. The range is always bounded: `in` a module's mappings (`in libstats.so`,
`in prog`), `in [heap]`, `in [stack]` (or `heap`, `stack`), a mapping's path, or `<start> <len>`; only readable
mappings are read, at most 256 MiB per call, at most 10,000 matches. Without a range it is
refused (`fix:` names `ldb modules`). Each match is annotated as stack words are: symbol or
`module+offset`, region and permissions, the thread whose stack holds it; the list is cut
by the budget with a `more` handle. Needs the stopped process (`busy` during another
client's run).

Typical use: a counter in a library without debug information, found by its value, then
watched to find the code that writes it (`ldb help watch`):

```
$ ldb find 0x5eed1234 in gaps
find the 4-byte value 1592594996 (0x5eed1234) in gaps: 1 match (4 mappings, 16.0 KiB scanned)
0x403130 g_stats+0x10 (data rw-)
next: ldb watch '*(int *)0x403130' (stop when it changes) | ldb info 0x403130 | ldb mem 0x403130
```

Other uses: who still holds a pointer (`ldb find 0x4052a0 in [heap]`, `--size 8`), where a
string the program printed lives (`ldb find '"order 17"' in [heap]`).
