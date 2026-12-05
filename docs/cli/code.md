# code: disas, info (what an address is)

**`disas [address-expr|function] [N]` (disassemble)** — N instructions (default 16, at most
2000) from the address, in Intel syntax (the core disassembler ldb-disasm: objdump's
`-M intel` text, with single spaces). Without an address: from up to 4 instructions before
the pc (decoded from the function's start), so the instructions that computed the
operands are there. An address inside an instruction starts at that instruction (a note
says so). Each line: address, `<function+offset>` (the function named on its
first line, `<+offset>` after), the instruction; branch targets and RIP-relative addresses
are followed by the symbol they name (`<add>`, `<counter>`). `=>` marks the pc; `[b1]` a
breakpoint. Bytes that do not decode show as `(bad) [0f ff]`. Code is read from the
process (breakpoint bytes hidden) or, without one, from the file. JSON instructions also
carry the raw `bytes`, `len` and control-flow class `flow` (`seq`, `jmp`, `jcc`, `call`,
`call-indirect`, `jmp-indirect`, `ret`, `syscall`, `int3`, `ud`, `hlt`, ...).

```
disas 0x401233 (target_fn (prog.c:25)), 16 instructions (Intel syntax)
   0x401233 <target_fn> push rbp
   0x401234 <+0x1> mov rbp,rsp
   0x401237 <+0x4> sub rsp,0x8
   0x40123b <+0x8> mov DWORD PTR [rbp-0x4],edi
=> 0x40123e <+0xb> mov edx,DWORD PTR [rip+0x1f40] # 0x403184 <counter> [b1]
   0x401244 <+0x11> mov eax,DWORD PTR [rbp-0x4]
   ...
   0x401259 <+0x26> call 0x401216 <add>
```

Calls through the PLT name the entry as objdump does (`call 0x401050 <printf@plt>`; also
in `info` and in frames of a PLT stub). An operand that reads a GOT slot names the slot,
`<symbol@got>`, not the function: code built with `-fno-plt` or
`__attribute__((noplt))` (gcc or clang, ld or lld) calls library functions through the
slot without a PLT stub, PIC code loads addresses from slots, and PLT stubs jump through
them.

```
   0x40112a <main+0x14> call QWORD PTR [rip+0x1ea8] # 0x402fd8 <malloc@got>
   ...
   0x40118b <+0x75> mov rax,QWORD PTR [rip+0x1e0e] # 0x402fa0 <free@got>
```

The first calls malloc (the address stored in its slot; objdump writes
`<malloc@GLIBC_2.2.5>`), the second sets rax to the address of free. A slot holding the
offset of a TLS variable from the thread pointer is `<errno@gottpoff>` (initial-exec TLS:
`mov rax,QWORD PTR [rip+0x92307] # 0x11afb8 <errno@gottpoff>`, then `fs:[rax]` is errno).
The name comes from the slot's dynamic relocation, so it is the same before `run`
(link-time addresses) and after, and also in `info`, the stop report's `insn:` and `next
instruction:` lines and value annotations. A static binary's IFUNC slot is named after the
IFUNC (`<strlen@got>`). What a slot holds now: `ldb print '*(void **)0x402fd8'`, then
`ldb info` on that value. Limits: instructions of APX EVEX map 4 and a few rare extensions
show as `(bad)` (ldb-disasm's coverage); slots without a relocation (a static binary's
`.got`, RELR-packed ones) and TLS descriptor slots keep the `<module+0x...>` form.

**`info <address-expr|function>` (symbol)** — what an address is: module and link-time
address, function and offset (from DWARF or the ELF symbol table), file:line:column with the
full path, the inline chain with call sites, breakpoints there. Given a function name with
several locations (or before `run`), lists them, inlined copies marked
`[inlined copy in <function>]`.

```
0x401250: inl_leaf [inlined in use_inline] (prog.c:33)
function use_inline+0x0 (from DWARF)
line prog.c:33 column 51 (/work/src/prog.c)
inline[0] inl_leaf (inlined), called at prog.c:34
inline[1] inl_mid (inlined), called at prog.c:36
inline[2] use_inline (the function)
```

Both are read-only and work while another client's run is in progress. Address
expressions: `ldb help memory`.
