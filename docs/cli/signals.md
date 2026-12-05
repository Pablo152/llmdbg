# signals: crash reports, the faulting access, ASan

- Every signal stops the program and is reported, except those programs use routinely
  (SIGCHLD, SIGALRM, SIGURG, SIGWINCH, SIGPROF, SIGVTALRM, SIGIO, SIGCONT, glibc's
  internal real-time signals), which are passed silently.
- The report gives the signal, the meaning of its code (`SEGV_MAPERR: address not mapped`,
  `sent by tkill/tgkill (raise, abort)`, ...) and the fault address when the kernel gives
  one. A general-protection fault (non-canonical pointer) has code 128 and no fault address.
- For SIGSEGV and SIGBUS the second line names the faulting instruction's memory operand
  (decoded by ldb-disasm, with its size) and the address it computed from the registers,
  and says where that address is: `not canonical`, `unmapped`, or the mapping and its
  permissions. This gives the address even for a general-protection fault, which reports
  none. The third line is the instruction itself (also for SIGILL and SIGFPE):

  ```
  e1 SIGSEGV (general protection fault (...; fault address not reported)) in t1 at 0x401420 total (inventory.c:63)
  fault: read DWORD PTR [rax+0x18] = 0xddddddddddddddf5 (not canonical)
  insn: add edx,DWORD PTR [rax+0x18]
  ```

  Other forms: `write QWORD PTR [rbx+rcx*8-0x8] = 0x7ffff7ff0000 (libc.so.6 r--)`,
  `write [rsp-0x8]` (a push or call: the stack overflowed), `execute = 0x18 (unmapped)` (a
  call through a bad pointer: the pc itself is the bad address; no `insn:` line). With two
  memory operands (`movs`, `cmps`) the one that cannot be accessed is named. When the
  kernel's fault address differs from the computed one, `; the kernel reported 0x...`
  follows. JSON: `head.insn` and `head.fault` with the operand's parts (`access`,
  `operand`, `base`, `index`, `scale`, `disp`, `address`, `canonical`, `mapped`,
  `kernel_addr`, `text`, `insn_text`).
- On `continue`, the reported signal is delivered (a SIGSEGV then usually kills the
  program); `--signal none` discards it, `--signal SIGUSR1` (or a number) replaces it.
- AddressSanitizer programs (they define `__asan_init`) are started with
  `ASAN_OPTIONS=abort_on_error=1:detect_leaks=0` added (your own settings win), so an ASan
  report ends in a SIGABRT stop inside the report with the faulting frame below it; the
  report text is in `ldb output`.
- Experiments end at a crash (any reported signal); probes on signals are not supported
  yet (`ldb help experiments`).
