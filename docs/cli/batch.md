# batch: several ldb commands in one shell call

**`batch [-f FILE] [--keep-going] ['<command>' ...]`** — several ldb commands in one shell
call, as gdb's `-batch -ex ... -ex ...`: one tool call, one context re-sent, for a
sequence you already know. Commands come from stdin (a heredoc; quote its delimiter so
the shell leaves `$rsp` alone), from `-f FILE` (`--file`), or as arguments (one command
each); at most 200 commands. `-k` is `--keep-going`.

```
$ ldb batch <<'EOF'
break hold
run --deadline 20
print n->refs        # at the first hold
continue
print n->refs
EOF
>>> ldb break hold
b1 hold at 0x4011fb hold (gaps.c:42) hits 0
[not started | gaps]
>>> ldb run --deadline 20
e1 breakpoint b1 (hit 1) in t1 at 0x4011fb hold (gaps.c:42)
f0 0x4011fb hold(n=0x404010) (gaps.c:42)
f1 0x4014cd main(argc=1, argv=0x7fffffffdaa8) (gaps.c:134)
...
[stopped e1 breakpoint b1 in t1 | 1 thread | pid 1605544 | gaps]
>>> ldb print n->refs
n->refs = 1
location memory 0x404014
>>> ldb continue
e2 breakpoint b1 (hit 2) in t1 at 0x4011fb hold (gaps.c:42)
f0 0x4011fb hold(n=0x404010) (gaps.c:42)
f1 0x4014e5 main(argc=1, argv=0x7fffffffdaa8) (gaps.c:136)
next: ldb frame f0 (source and variables) | ldb print '<expr>' (e.g. 'p->next->key', 'a[i]') | ldb continue | ldb finish
[stopped e2 breakpoint b1 in t1 | 1 thread | pid 1605544 | gaps]
>>> ldb print n->refs
n->refs = 1
location memory 0x404014
[stopped e2 breakpoint b1 in t1 | 1 thread | pid 1605544 | gaps]
```

- **Syntax**, as a shell reads it: words, `'...'` and `"..."` quotes (which may span lines,
  for an experiment's text), `\` escapes, `#` comments; a command ends at a newline, `;`
  or `&&` outside quotes; a leading `ldb` is dropped. Every command is checked (name,
  options, number of arguments) before the first runs: a mistake runs nothing
  (`error: line 2 (frobnicate): unknown command "frobnicate"; nothing was run`).
- **Each command is sent on its own**, exactly as if typed alone: it is journalled and
  shown in the viewer, and it sees the state the commands before it left (a `continue`
  that stops at a breakpoint is reported, and the next command runs at that stop). Each
  answer follows a `>>> ldb <command>` line; a status line is printed when the state
  changed, and the last line is always the status.
- **Errors**: the batch stops at the first command that fails (`>>> batch stopped at
  command 2 of 5 (error above; --keep-going runs the rest); not run: ...`), unless
  `--keep-going`. A daemon that cannot be reached always stops it. `ldb batch` exits with
  0 when every command succeeded, 1 when one failed (or the batch was refused before
  running), 2 when the daemon could not be reached.
- **One budget**: `--budget N` is for the whole batch (default 1,500 tokens per command,
  at most 6,000). Each command gets an equal part of what is left when it runs (at least
  100), so a huge answer is cut with its `ldb more` handle instead of starving the
  commands after it; a command may take its own `--budget N` (counted in the total).
- `--json`: one object, `{"ok":..,"cmd":"batch","head":{"commands","ran","budget",
  "tokens","stopped_at"},"results":[{"command","line","exit","budget","answer"}],
  "status":...}`, each `answer` the command's own JSON answer.
- Keep the sum of the run commands' deadlines below your shell tool's timeout.
  `batch` and `viz` cannot be inside a batch, nor can a command carry `--json` or
  `--session` of its own (give them to `ldb batch`).
