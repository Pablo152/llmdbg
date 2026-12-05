# values: args, locals, rendering, #vN, optimized out

**`args [--frame F]`**, **`locals [--frame F]`** — the frame's arguments or local variables,
one per line, `name = value`, rendered by their DWARF type in gdb's notation: structures
`{a = 1, p = 0x4052a0}`, the pointer type shown only at the top (`it = (struct item *)
0xdd...`), at most 16 members/elements, 64 characters of a string, 3 levels deep. Pointers
are not followed, except that a `char *` shows its string. For an inlined frame, the
variables of that inlined call. Each variable gets a share of the budget. Read-only; they
need the stopped process (`busy` during another client's run). To evaluate an expression,
`ldb help expressions`.

C++ standard-library types (`std::vector`, `std::string`, `std::map`, `std::set`,
`std::unordered_map`, `std::list`, `std::deque`, smart pointers, `std::optional`,
`std::variant`, `std::tuple`, ...) are shown as gdb's libstdc++ printers show them, in
`print`, `args`, `locals`, `frame`, `bt` and stop reports: `v = std::vector of length 3,
capacity 3 = {0x7fffffffd93c, 0x7fffffffd938, 0x0}`, `std::map with 2 elements = {[1] =
"a", [2] = "b"}`. A container whose fields are inconsistent shows as `std::vector
<corrupt:order> = {...}` with its members. `print/r` shows any of them raw (their members).

## Elided parts have handles

What was left out of a value is marked with a value handle
`#vN`: `...+N#vK` (N more members, elements or characters), `{...#vK}` (an aggregate
deeper than the limit), `...cut#vK` (the budget cut the value). An `elided:` note names
the command for each (up to four). **`ldb more vK`** (or `ldb print --from vK`) renders
that part, under its own budget, with new handles for what it elides in turn. Value
handles stay valid while the process is stopped at the same place (the last 512 are
kept); memory is read again, so after the program ran they show the current contents.

```
$ ldb print initial
initial = {{name = 0x4005d4 "anchors", count = 40}, ..., {name = 0x40063f "pins", count = 900}, ...+4#v1}
location memory 0x400660 (inventory)
elided: ldb more v1 (4 more)
$ ldb more v1
v1 = {..., {name = 0x400644 "rivets", count = 1200}, {name = 0x40064b "springs", count = 80}, {name = 0x4005f6 "bolts", count = 120}, {name = 0x400653 "washers", count = 75}}
$ ldb locals
locals of e1.f0 total (inventory.c:63): 3
it = (struct item *) 0xdddddddddddddddd
i = 2
sum = -572661301
```

Arguments in backtraces (`bt`, stop reports) use a shorter style: no pointer types, 4
elements, 1 level (a reference counts as none, so a `const std::vector<T> &` argument
shows its elements), 32 characters (`report(title=0x4005bf "recent total")`), with
handles for what they elide.

## How a value is found

ldb-scope gives the variables in scope at the frame's pc (the return
address minus one for callers) and their location there; the location expression runs
against the registers the unwinder recovered for that frame, its CFA and frame base, and
process memory. When it needs something not recovered, the value says so instead of
guessing: `<register rcx not recovered in this frame>` (a caller-saved register in a
caller frame), `<optimized out: needs entry value>` (the value on entry to the function,
which needs call-site information not used yet; gdb sometimes recovers these),
`<optimized out>`. A function whose unit was built with line tables only (`-gmlt`, `-g1`,
Chromium's `symbol_level=1`) has no variables at all: `args`/`locals` say so (error
`unavailable`).

**Limits.** Entry values and call-site parameters are not used (gdb recovers some
optimized-out values that way); no vector/x87 registers; thread-local variables are not
read yet.
