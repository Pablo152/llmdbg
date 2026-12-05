# session: daemon, open, attach, status, journal, flags

## Working model

- **One daemon per session.** The first `ldb` command that needs it starts `ldbd` in the
  background; it holds the program, the process, breakpoints, stop history and the
  journal. `ldb` itself is stateless: it sends one command, prints the answer, exits.
- **The world is frozen between commands.** When a command returns, every thread of the
  process is stopped (or the process is gone). Nothing runs until you run it; every run
  has a deadline (`ldb help running`).
- **The session outlives your context.** Every command and its result digest go into a
  journal; `ldb note` adds your own findings. After a context loss or in a subagent, run
  `ldb journal` and `ldb status` to pick up where the session is.
- **Inspection never changes the program.** `print`, `bt`, `mem`, `find` and the other
  read commands only read. Two commands change it on purpose, `ldb set` and `ldb call`;
  after either, the status line says `MODIFIED` until the process ends.
- Any number of clients (you, subagents) may use one session: `ldb help clients`.

## Commands

Aliases are in parentheses.

**`open <binary> [--stdin FILE] [--cwd DIR] [-- args...]`** — load a program's symbols; does
not start it. A name without `/` is searched in the current directory, then `PATH`. The
program later runs with your shell's environment and current directory (or `--cwd`),
stdin from `FILE` or `/dev/null`, stdout and stderr into `output.log` (`ldb help running`).
Breakpoints set before stay and are resolved again. Refused while a process exists
(`ldb kill` first). The symbol index is built once per binary and cached (`ldb help symbols`).

```
opened /work/prog (executable, DWARF: 1 units, 63 functions+types, 2 inlined calls; indexed in 2 ms (1 threads)); not started
args: segv
next: ldb run [--deadline S] (to a crash or breakpoint) | ldb break <function|file:line> | ldb help (quick reference)
```

**`attach <pid>`** — attach to a running process (yours) and stop all its threads; reports
event `attached` with every thread's position. `detach` lets it run on.

**`detach`** — detach from an attached process, which keeps running. A process started by
`run` cannot be detached (use `kill`).

**`close` (quit)** — end the session: interrupt any run, kill (or detach) the process,
stop the daemon. The journal and output stay on disk.

**`status`** — the current stop headline, then program, args, symbols summary, process,
busy command, breakpoints, modules, session directory, journal and output files; for a
modified process, the changes `set` and `call` made.

**`note <text...>`** — append a note to the journal (everything after `note` is the text,
including words starting with `--`). Write down conclusions as you reach them.

**`journal [--prev]`** — the session's journal, oldest first, newest kept when cut: every
command with the first line of its answer (or its error), the stop event it saw, and the
notes. `--prev` reads the previous daemon's journal. Works without a daemon.

```
#16 21:13:30Z ldb finish -> e5 returned from add in t1 at 0x40125e target_fn (prog.c:25); rax=0x64
#17 21:13:30Z note: target_fn returns add(i, 100)
```

## Global flags

Global flags may appear anywhere before `--`:

| Flag | Meaning |
| --- | --- |
| `--json` | Answer as one JSON object instead of text (same content; `ldb help json`). |
| `--budget N` | Token budget of this answer (default 1500, minimum 1; `ldb help output-budget`). |
| `--session NAME` | Session to talk to (default `default`, or `$LDB_SESSION`). Names: 1-64 of `A-Za-z0-9_.-`, not starting with `.`. Use one session per program you debug in parallel. |

## Reference

### Environment

| Environment | Meaning |
| --- | --- |
| `LDB_SESSION` | Default session name. |
| `LDB_DIR` | Base directory of sessions (default `$XDG_RUNTIME_DIR/llmdbg`, else `/tmp/llmdbg-<uid>`, mode 0700). |
| `LDB_IDLE_TIMEOUT` | Seconds after which a daemon with no process and no commands exits (default 1800). A daemon debugging a live process never times out: `ldb close` it. |
| `LDB_DAEMON` | Path of `ldbd` (default: next to `ldb`, else `PATH`). |
| `LDB_VIZ` | Path of the viewer hub (`ldb help viewer`). |
| `LDB_INDEX_CACHE`, `LDB_INDEX_MEM_MB`, `LDB_INDEX_THREADS`, `LDB_INDEX_VERIFY` | The symbol index (`ldb help symbols`). |

### Session files and daemons

Session files live in `<base>/<NAME>/`: `sock`, `lock`, `pid`, `journal.jsonl`,
`journal.prev.jsonl` (the previous daemon's journal), `output.log` (the program's stdout
and stderr, one `--- ldb: prog started at HH:MM:SSZ ---` line per run), `output.prev.log`
(the previous daemon's), `daemon.log`, and for the live viewer `events.jsonl`,
`events.prev.jsonl` and `observe.sock`.

`help`, `journal`, `status`, `close`, `wait` and `interrupt` never start a daemon;
`help`, `journal` and `status` answer from disk when none is running (a cut journal then
says to read the file, as no daemon keeps `more` handles), `close` says the session is not
running, and `wait` and `interrupt` fail with `no-daemon` (exit code 2). A daemon that died
leaves a stale socket; the next `ldb` command detects it (the session lock is free),
removes it, says so in a `note:` line, and starts a fresh daemon.

### Help

**`help [command|topic] [--full]`** — without a name, the quick reference and the list of
topics. A command: its syntax, an example or two, and the topic that explains it (about
100 tokens; `--full` prints that topic). A topic: its essentials, the part above its
`## Reference` heading, then `(N more lines of reference: ldb help <topic> --full)`; a
topic without that heading, or any topic with `--full`, is printed whole. Topics are never
cut by the budget. A command's own name gives the command even where a topic has that name (`watch`,
`find`, `set`, `call`, `batch`, `threads`: add `--full`); a topic that is only a command's
alias gives the topic (`breakpoints`). An unknown name is an error whose `fix:` names the
closest topics and commands. JSON: the quick reference's `lines` (or the topic's), every
command's `usage` and `help` in `head.commands`, and the topics in `head.topics`; for a
topic, `full` and `reference_lines`; for a command, `usage`, `help`, `examples` and
`topic`.
