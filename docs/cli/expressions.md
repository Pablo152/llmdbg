# expressions: print: C/C++ expressions, std::, /x, /r

**`print <expression> [--frame F]` (p)** — a C or C++ expression evaluated in the frame
(default `f0`), rendered by its type (`ldb help values`); the value may use the whole
budget. Quote it for the shell (`ldb print 'items[i]->next'`); unquoted words are joined
with spaces. `print` never changes the program; it needs the stopped process (`busy`
during another client's run). `print --from vN` renders an elided part of a value.

- **A name** (`counter`, `geo::g_scale`) is shown as before expressions existed: the
  frame's own variable (innermost scope first), else a global (static address) of that
  name in any loaded module, with its location (`memory 0x...`, `register rdi`,
  `constant`). A name that is not a variable (an enumerator, a function, a member of
  `this` in a C++ method) is evaluated as an expression.
- **Expressions** (ldb-cexpr, checked against the DWARF types): `a[i]`, `*p`, `&x`,
  `p->m.n`, `p - q`, arithmetic, comparisons, `&&`, `||`, `?:`, casts `(struct item *)0x4052a0`,
  `static_cast<int>(x)`, `sizeof x`, `sizeof(T)`, character and number literals,
  registers of the frame (`$rax`, `$pc`, `$sp`, `$eflags`), enumerators, `this` and its
  members, and gdb's artificial array `*p@4` (4 elements from `p`). Identifiers are looked
  up as names are: the frame's variables, then globals, then functions. Integer arithmetic
  follows C (LP64, as gdb); pointers scale by their target's size.
- **C++ standard-library objects** (libstdc++, recognised by their layout as for printing):
  `v[i]` on `std::vector` (also `vector<bool>`), `std::array`, `std::span`, `std::deque`,
  `std::string` and `std::string_view` (a character); `*p`, `p->m`, `p[i]` on
  `std::unique_ptr` and `std::shared_ptr`; `*o`, `o->m` on `std::optional`, as gdb's
  libstdc++ xmethods give them. The element is an object in memory, so `v[i].m`, `&v[i]`,
  `v[i]->m`, `items[i].v[j]` and `v[i]@n` work (`@` not on a deque, whose elements are not
  contiguous). The index is checked against the length (gdb does not): `index 7 out of
  range: std::vector of length 5`, also for `v[2]@4`; a container whose fields are
  inconsistent is an error with its marker (`std::vector <corrupt:order>: ...`; `print/r v`
  shows the members); a null smart pointer or an empty optional says so.
- **Not supported**: calls (`v.size()`, `f(x)`; print `v`: a container shows its length
  and elements; `ldb call` runs a function on purpose), assignment (`ldb set`), `++`/`--`
  (`print` never changes the target), the comma
  operator, floating-point `+ - * /` (comparisons and casts are fine), other C++ operator
  overloading (lookup by key `m[k]` in a map: print `m` to list its entries; `[]` on lists
  and sets), virtual base classes, string literals, integer arithmetic wider than 64
  bits. An expression cannot combine the frame's variables with a global of another
  module or split-DWARF file (print them separately).
- The answer is `EXPR = value` and, for a value in memory, `location memory 0x403090
  (recent+0x10)`; JSON `head` has `name` (the expression), `kind` (`expression`, or
  `param`, `local`, `static`, `global` for a name), `value`, `location` (null for a
  computed value) and `truncated`.
- **`print/x`** shows integers, pointers, booleans and characters in hexadecimal (other
  values as usual, with a note); **`print/r`** shows C++ standard-library types raw (their
  members, gdb's `print/r`); `/xr` both. `p/x` works too.
- **Errors** give gdb's message, the expression with the offending part marked, and a
  `fix:` (error codes `not-found` for unknown names, types and members, `usage` for syntax
  and type errors and indexes out of range, `target` for unreadable memory and corrupt
  containers, `unavailable` for optimized-out values, null smart pointers and empty
  optionals):

```
$ ldb print 'items[2]->nam'
error: There is no member named nam.
  items[2]->nam
            ^^^
fix: ldb print '*items[2]' (shows its members)
```

The same expressions are used by `watch`, `set`, `call` arguments and an experiment's
`if`, `capture` and `stop when`. Addresses for `mem`, `info`, `disas` and `break *` are the
simpler address expressions of `ldb help memory`.
