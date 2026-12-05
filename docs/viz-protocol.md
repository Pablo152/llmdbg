# Live viewer protocol (daemon to hub)

The wire format between each session daemon (`ldbd`) and the viewer hub (`ldb-viz`), the
file `events.jsonl`, and the hub's start-up handshake with `ldb viz`. Normative for both
sides; it refines PRD section 5.8 (F-80 to F-89) and `docs/viz-design.html`. Where the
design page and this file differ, this file wins (the differences are listed at the end).

Status: implemented on the daemon side in `shell/ldb-session/src/observe.rs` (bus, socket,
file), `snapshot.rs` (the snapshot builder), `inspect.rs` (pointer annotation, fault
operand, instruction text, system calls), `viz.rs` (`ldb viz`) and `experiment.rs` (the
`experiment` events), and on the hub side in `shell/ldb-viz`. Recorded streams for checking a reader:
`docs/examples/viz/crash-triage.events.jsonl` and `docs/examples/viz/hang-triage.events.jsonl`.

## 1. Files and sockets

Base directory, as `ldb` resolves it: `$LDB_DIR`, else `$XDG_RUNTIME_DIR/llmdbg`, else
`/tmp/llmdbg-<uid>` (mode 0700, owned by the user). Each session `NAME` has
`<base>/<NAME>/`, mode 0700, holding among others:

| File | Written by | Contents |
| --- | --- | --- |
| `sock` | daemon | command socket (never used by the hub) |
| `observe.sock` | daemon | publish-only event socket (this document), mode 0600 |
| `events.jsonl` | daemon | every event of the current daemon life (section 6) |
| `events.prev.jsonl` | daemon | the same for the previous daemon of this session |
| `pid` | daemon | the daemon's pid; present while it runs |

A session is live while `observe.sock` accepts connections. When the daemon exits it
removes `sock`, `observe.sock` and `pid`; `events.jsonl` stays. If the socket path would be
longer than 107 bytes the daemon runs without `observe.sock` (it says so in `daemon.log`)
and still writes `events.jsonl`.

## 2. Lines and the envelope

Every message is one JSON object on one line, terminated by `\n`, UTF-8. No line is longer
than 1 MiB (1,048,576 bytes including the newline); a reader should accept 2 MiB.

```json
{"v":1,"session":"inventory","daemon":"1528-1764932690112","seq":118,"ts":1764932691.402,"type":"stop","data":{...}}
```

| Field | Type | Meaning |
| --- | --- | --- |
| `v` | integer | protocol version, `1` |
| `session` | string | session name (the directory name) |
| `daemon` | string | identifies one daemon life: `<pid>-<start time in Unix ms>`. Opaque: compare for equality only. A new value means the daemon was restarted; `seq` starts again at 1. |
| `seq` | integer | `1, 2, 3, ...` per daemon life, without gaps. `0` marks a connection-level message that is not part of the sequence: `hello`, `resync`, `heartbeat` (and `capped` in the file). |
| `ts` | number | Unix time in seconds, millisecond precision |
| `type` | string | event type, below. Readers must ignore unknown types and unknown fields. |
| `data` | object | per type, below |

Conventions inside `data`: addresses and register values are strings `"0x401420"`
(lowercase hex, no leading zeros, `"0x0"` for zero) because JSON readers lose precision
above 2^53. Counts, line numbers, pids and tids are integers. Times are Unix seconds
(numbers); durations are named `ms` (milliseconds) or `elapsed`/`remaining` (seconds).
Thread ids are the debugger's stable ids `"t1"`, `"t2"` (never reused in a session); stop
events `"e3"`; breakpoints `"b2"`; display frames `"f0"` relative to their thread, and
`"t2.f3"` when a key must name both. A field documented as `X | null` is always present.

## 3. Subscribing (daemon to hub)

1. The hub connects to `<session dir>/observe.sock` (a Unix stream socket).
2. It sends one line, at most 4096 bytes: `{"v":1,"since":N}`, optionally with
   `"daemon":"<id>"`. `since` is the last `seq` the hub has from this daemon (`0`: none).
   If `daemon` is given and is not this daemon's id, `since` is taken as `0`.
3. The daemon answers with `hello` (seq 0), then either
   - **replay**: every event with `seq > since` it still holds, in order, when it holds all
     of them (`since + 1 >= oldest`, or nothing was ever published), or
   - **resync** (seq 0), when some of them are gone from the ring or `since` is ahead of
     this daemon's `newest`: then copies of the latest `state`, `run`, `breakpoints`,
     `modules`, `stop` and `snapshot` events (each only if one exists, with its original
     `seq`, in `seq` order). After a resync the hub's position is `resync.newest`.
4. Then the live stream: every new event as it is published, with `seq > newest`, and
   `heartbeat`s.

The daemon reads nothing after the subscription line. Bytes the hub writes later are never
read (they stay in the socket buffer and are ignored). A subscription line that is not
valid JSON, has `v != 1`, or does not arrive within 5 s gets the connection closed without
an answer.

**Back-pressure (F-83).** Publishing appends to an in-memory ring and to each subscriber's
queue and never waits. Each subscriber has its own writer thread that writes with
non-blocking writes. When a subscriber's queue of live events would exceed 1,000 events or
4 MiB, the daemon drops it: it shuts the connection down. The hub reconnects with the last
`seq` it received and gets a replay or a resync. (The hello and the replay or resync batch
sent at subscription are not counted against the queue.)

**Ring.** The daemon keeps the last 4,096 events of the sequence, and at most 64 MiB of
them (the oldest go first). `heartbeat`, `hello` and `resync` are never in the ring.

**Snapshots need a subscriber.** With no subscriber connected the daemon builds no
snapshots (F-83). A new subscription while the program is stopped at a stop without a
published snapshot starts one (it follows the replay or resync).

## 4. Events

`data` fields of each type. Every field listed is present unless marked optional (`opt`).

### `hello` (seq 0, per connection)

Sent first on every connection, and as the first line of `events.jsonl`.

| Field | Type | |
| --- | --- | --- |
| `protocol` | integer | `1` |
| `daemon_pid` | integer | |
| `started` | number | when the daemon started (Unix s) |
| `program` | string \| null | absolute path of the loaded program |
| `build_id` | string \| null | its GNU build ID, hex |
| `oldest` | integer | oldest `seq` in the ring (`0` if empty) |
| `newest` | integer | newest `seq` published (`0` if none) |
| `follows` | string | `"replay"`, `"resync"`, or `"live"` (nothing to replay), or `"file"` in `events.jsonl` |
| `replay` | integer | number of events that follow as replay (`0` unless `follows` is `replay`) |
| `limits` | object | `{"ring_events":4096,"ring_bytes":67108864,"queue_events":1000,"queue_bytes":4194304,"file_bytes":67108864,"max_line":1048576}` |
| `snapshots` | object | `{"built":N,"abandoned":M}` so far in this daemon life |

### `state`

Published when any field below except `busy` timing changes; also at the end of every
command whose answer changed it.

| Field | Type | |
| --- | --- | --- |
| `state` | string | `"none"` (no program), `"loaded"` (program, no process), `"running"` (a run command is in progress), `"busy"` (another control command is in progress: `open`, `break`, ...), `"stopped"`, `"exited"` (the process is gone after its last stop), `"closed"` (the daemon is exiting; last event of a daemon life) |
| `program` | string \| null | absolute path |
| `pid` | integer \| null | the debugged process |
| `run` | integer | run number (section 4, `run`); `0` before the first |
| `event` | string \| null | the current (or last) stop, `"e3"` |
| `reason` | string \| null | its short reason: `"SIGSEGV"`, `"breakpoint b1"`, `"deadline"`, `"exited 0"`, ... |
| `thread` | string \| null | the thread that stopped |
| `threads` | integer | threads at the current stop (`0` without a process) |
| `breakpoints` | integer | number of breakpoints |
| `modified` | object | `opt`: present once `ldb set` or `ldb call` changed the process (until it ends): `{"set":2,"call":1}`; output and behaviour after that are not the unmodified program's |
| `busy` | object \| null | the control command in progress: `{"id":"c12","cmd":"continue --deadline 5","client":4242,"since":ts,"deadline":ts \| null}` |

### `run`

A process starts (launch, attach, restart) or ends.

| Field | Type | |
| --- | --- | --- |
| `run` | integer | `1, 2, ...` per daemon life |
| `event` | string | `"start"` or `"end"` |
| `pid` | integer | |
| `how` | string | start: `"launch"`, `"attach"`, `"restart"` (`run --restart` replaced a live process). End: `"exited"`, `"killed"` (by a signal, including the debugger's SIGKILL on `kill`, `close` or `run --restart`), `"detached"`, `"gone"` (the process disappeared without an exit status) |
| `program` | string \| null | `opt`, start only: absolute path |
| `args` | array of strings | `opt`, start only: program arguments (empty for attach) |
| `code` | integer | `opt`, end `exited`: exit code |
| `signal` | string | `opt`, end `killed`: `"SIGSEGV"`, `"SIGKILL"` |
| `by_debugger` | boolean | `opt`, end: `true` when the debugger ended it (`kill`, `close`, `run --restart`, `detach`) |

### `command.start`

The daemon accepted a request (published before it runs).

| Field | Type | |
| --- | --- | --- |
| `id` | string | `"c1"`, `"c2"`, ... per daemon life |
| `client` | integer | the `ldb` client's pid |
| `argv` | array of strings | the command line without global flags: `["bt","--thread","t2"]` |
| `budget` | integer | token budget of the answer |
| `format` | string | `"text"` or `"json"` |
| `class` | string | `"read"`, `"control"`, `"special"` or `"unknown"` |

Read commands may run while a control command runs (another client), so a
`command.start` can come between another command's `command.start` and `command.end`.

### `command.end`

The answer has been written to the client (F-81).

| Field | Type | |
| --- | --- | --- |
| `id` | string | as in `command.start` |
| `exit` | integer | the client's exit code: `0`, `1` (the answer is an error), `2` (protocol) |
| `text` | string | exactly the bytes the client printed (text or JSON, ending with the status line), at most 256 KiB |
| `text_cut` | boolean | `text` was longer than 256 KiB and is shortened here (never in the agent's output) |
| `tokens` | integer | estimated tokens of the full answer: `ceil(bytes / 3)`, the rule of `out::render` |
| `cut` | boolean | the budget cut the answer (it ends with `... N more ... not shown ...: ldb more hK`) |
| `handles` | array of strings | the handles this answer offers: `"h3"` (`ldb more h3`), `"v2"` (`#v2` in a value) |
| `ms` | number | time from the request's arrival to the answer written, milliseconds |
| `event` | string \| null | the current stop after the command (`"e3"`) |

### `stop`

The program stopped (or exited). Published while the run command is finishing, before its
`command.end`.

| Field | Type | |
| --- | --- | --- |
| `event` | string | `"e3"` |
| `run` | integer | |
| `command` | string \| null | the id of the command that caused the stop (`"c12"`, as in `command.start`): the control command in progress (`run`, `continue`, `kill`, ...); `null` if none is known |
| `pid` | integer \| null | `null` after an exit |
| `reason` | string | `"breakpoint"`, `"signal"`, `"step"`, `"finish"`, `"until"`, `"deadline"`, `"interrupted"`, `"exited"`, `"killed"`, `"exec"`, `"attached"`, `"watchpoint"` (`ldb watch`), `"watchpoint-scope"` (the frame of a watched local returned; the watchpoint was deleted), `"probe"` (an experiment stopped at a hit of one of its probes) |
| `text` | string | the stop report's first line, as the agent saw it: `"e3 breakpoint b2 (hit 1) in t2 at 0x7ffff7ea97c0 free (libc.so.6)"` |
| `thread` | string \| null | the thread that stopped; `null` for `deadline`, `interrupted`, `attached` and exits |
| `pc` | string \| null | its pc |
| `where` | string \| null | its frame 0, named by the backtrace's rule (see "Naming frame 0") |
| `threads` | integer | thread count |
| `detail` | object | reason-specific fields, as `ldb --json` reports them: `signal`, `code`, `meaning`, `fault_addr`, `sender_pid` (signal); `addr`, `breakpoints:[{"id":"b2","hits":1}]`, `deleted` (breakpoint); `seconds`, `unresponsive` (deadline, interrupted); `code` (exited); `signal` (killed); `steps`, `asked` (step); `from`, `rax` (finish); `reached` (until); `path` (exec); `addr`, `experiment` (`"x1"`), `probe` (`"p1"`, or `"p1 (name)"`), `hit` (`"x1.50"`), `why` (`"stop after 50 hits of p1"`) (probe); `watch` (`"w1"`), `expr`, `hit`, `addr`, `size`, `access`, `what` (`"changed"`, `"read"`, `"accessed"`), `old`, `new`, `insn_addr`, `insn`, `insn_line`, `passed`, `deleted` (watchpoint); `watch`, `expr`, `function`, `deleted` (watchpoint-scope) |
| `fault` | object \| null | for SIGSEGV and SIGBUS: the faulting operand (same object as in the snapshot) |

### `snapshot`

The view model of one stop (F-82), described in section 5.

### `heartbeat` (seq 0, live only)

Every second while a run command is in progress. Not in the ring or the file.

| Field | Type | |
| --- | --- | --- |
| `cmd` | string | the run command, `"continue --deadline 30"` |
| `id` | string \| null | its command id |
| `run` | integer | |
| `pid` | integer \| null | |
| `elapsed` | number | seconds since the command started |
| `deadline` | number \| null | when it ends at the latest (Unix s) |
| `remaining` | number \| null | seconds |
| `cpu` | number \| null | CPU seconds the program has used (all threads, user + system) |

### `breakpoints`

The whole table after any change (set, deleted, hit, resolved when a library loads,
unplaced when the process ends).

```json
{"breakpoints":[{"id":"b1","spec":"restock","temporary":false,"hits":1,"pending":false,
  "locations":[{"addr":"0x40113d","where":"restock [inlined in main] (inventory.c:49)","inserted":true,"inlined":true,"module":"inventory"}]}]}
```

Each breakpoint: `id`, `spec` (as typed), `temporary`, `hits`, `pending` (no location yet),
`line_used` (`opt`, for `file:line`: the line actually used), `error` (`opt`), `locations`.
Each location: `addr` (string \| null before the module is loaded), `where`, `inserted`,
`inlined` (`opt`, true for an inlined copy), `module` (`opt`). This is the object of
`ldb breaks --json`. `watchpoints` lists the watchpoints of `ldb watch` (empty when there
are none; absent from older daemons), each `{"id":"w1","expr":"counter","access":"write",
"addr":"0x404040","size":4,"slots":[{"addr":"0x404040","len":4}],"temporary":false,
"scope":"process","armed":true,"hits":2}` (`access`: `write`, `read` or `access`).

### `modules`

The whole module list after a change.

| Field | Type | |
| --- | --- | --- |
| `process` | boolean | `false`: no process, the list is the program file alone (link-time addresses) |
| `modules` | array | `{"name":"libc.so.6","path":"/usr/lib64/libc.so.6","lo":"0x7ffff7dac000","hi":"0x7ffff7fa4000","bias":"0x7ffff7dac000","debug":"dwarf" \| "split-dwarf" \| "elf" \| "none","summary":"ELF symbols only (3011), no DWARF"}` |

### `output`

What the program wrote to stdout and stderr (a pseudo-terminal, copied to `output.log`).
Published every 200 ms while there is new output, and at the end of every command (so the
lines a stop report shows come before its `command.end`); each event at most 50 lines and
8 KiB: lines beyond that are counted in `dropped` and stay in `output.log` (`ldb output`
shows them).

| Field | Type | |
| --- | --- | --- |
| `run` | integer | |
| `lines` | array of strings | complete lines without the newline, each at most 400 characters; a partial last line is sent once it has waited 1 s |
| `dropped` | integer | lines skipped by the rate limit |

### `note`

`ldb note`: `{"entry":14,"text":"crash: total() walks recent[2] ..."}` (`entry` is the
journal entry number).

### `experiment`

An experiment (`ldb experiment`, PRD F-30 to F-33) finished. Published once, after the
`stop` where it left the program (`event`) and before its command's `command.end`. Its per-hit work stays
in the daemon: only this summary, with each probe's call paths and their hit counts,
reaches the stream.

| Field | Type | |
| --- | --- | --- |
| `id` | string | `"x1"`, `"x2"`, ... per daemon life |
| `text` | string | the experiment as written (the text form; a JSON form is converted to it) |
| `event` | string \| null | the stop it ended at (`null` if none was recorded) |
| `hits` | integer | probe hits, all probes, condition true or not |
| `recorded` | integer | hits recorded (condition true or none); `"x1.N"` names the Nth |
| `seconds` | number | how long it ran |
| `reason` | string | why it ended: `"after"`, `"after_of"`, `"when"` (its stop conditions), `"budget"` (the hit budget), `"limits"` (every probe reached its limit), `"exited"`, `"signal"`, `"deadline"`, `"interrupted"`, `"error"` |
| `ended` | string | the same in words: `"stop after 50 hits of p1"`, `"SIGSEGV"` |
| `probes` | array | per probe, below |

Each probe: `id` (`"p1"`), `name` (`opt`, given with `as`), `at` (the location as written),
`where` (string \| null: its first location, `"walk (prog.c:29)"`), `hits`, `recorded`,
`depth` (frames of its call-path digest, 0 for none) and `paths`: the call paths of its
recorded hits, most frequent first (at most 8), each
`{"count":30,"hit":"x1.4","frames":[...],"partial":true}` with `frames` outermost first, each
`{"fn","file","line","inlined","module"}` (`file`, `line`: string, integer \| null; `module`
`opt`). `hit` is the first hit of that path. The frames below the outermost `main` are left
out, as a backtrace's `below_main` frames are (daemons before 2026-12-05 sent them; the hub
drops them from such recordings). A probe without a digest (`depth` 0) sends one
path made of its own frame only, with `partial: true`; `count` is then its recorded hits.

**Explored paths (F-89).** The hub merges each path into the explored-paths tree from its
outermost frame inwards, by the key backtraces use (function, file name else module name,
inlined), adds `count` to each node's `hits` (`n` keeps counting stop backtraces only), and
marks the path's innermost node with `"x1.p1 ×30"` (node field `probes`). A path of N frames
starts at its outermost captured frame, so when N is less than the stack depth it is merged
from the tree's root level. Each experiment is folded once, by `id`: a copy received again
(a replay or resync overlap) changes nothing.

### `experiment.progress`

While an experiment runs, at most once a second (rate-limited by the daemon, never per hit):
`{"id":"x1","elapsed":2.0,"hits":41230,"recorded":120,"probes":[{"id":"p1","hits":41230,"recorded":120}]}`.
Only the latest one matters; the `experiment` event supersedes it.

### `resync` (seq 0, per connection)

`{"asked":N,"oldest":O,"newest":M}`: the events after `asked` are no longer all held. The
latest `state`, `run`, `breakpoints`, `modules`, `stop` and `snapshot` follow (section 3).

### `capped` (seq 0, `events.jsonl` only)

`{"next_seq":N,"bytes":B}`: the file reached its cap; events from `next_seq` on are not in
it (section 6).

## 5. The snapshot

Built after the answer to a command that left the program stopped at a stop without a
snapshot, only while at least one subscriber is connected, abandoned when the next command
arrives (and tried again after that command's answer), never for a stop where the process
is gone. It only reads registers and memory of the stopped process: it never resumes,
writes or sets breakpoints. A snapshot is complete or not published.

Its parts reuse the code behind `ldb bt`, `regs`, `mem`, `disas`, `frame` and
`locals`/`args`, so the viewer shows what the agent would see with those commands at the
same stop.

### Top level

| Field | Type | |
| --- | --- | --- |
| `event` | string | the stop, `"e1"` |
| `run` | integer | |
| `pid` | integer | |
| `reason` | string | as in `stop` |
| `thread` | string \| null | the thread that stopped |
| `focus` | string | the thread the panes describe: `thread`, else the lowest-numbered thread (what `ldb` commands default to) |
| `selected` | string \| null | the focus thread's selected frame, `"t1.f0"`: frame 0, or the innermost frame with source (`null` if none has) |
| `detail` | array of strings | the detailed threads (at most 8): `focus` first, then the others in id order. `stack`, `code`, `source` and frame-0 `regs` are given for each of them. |
| `threads` | array | every thread (at most 1,024), in id order |
| `threads_total` | integer | the real thread count |
| `frames` | object | thread id to an array of frames: the focus thread up to 64 frames, other threads up to 8, for the focus and at most 63 other threads (in id order) |
| `regs` | object | `"t1.f0"` to a register list: every frame of the focus thread in `frames`, and frame 0 of the other detailed threads |
| `changed` | object \| null | thread id to the names of frame-0 registers that differ from the previous stop of the same run (threads present at both); `null` at a run's first stop |
| `fault` | object \| null | SIGSEGV or SIGBUS of the stopping thread: the faulting operand |
| `stack` | object | thread id to its stack words (detailed threads) |
| `code` | object | thread id to the instructions around its pc (detailed threads) |
| `source` | object | thread id to the source lines of its selected frame (detailed threads) |
| `vars` | object | `"t1.f0"` to that frame's arguments and locals |
| `limits` | object | the bounds used: `{"threads":1024,"frames":64,"other_frames":8,"frame_threads":64,"detail_threads":8,"stack_words":32,"insns":24,"insns_before":8,"source_lines":15,"var_bytes":2048,"vars_per_frame":64,"arg_bytes":160}` |
| `trimmed` | array of strings | parts reduced so that the line stays under 1 MiB (`"vars"`, `"frames"`, `"regs"`, `"threads"`); usually empty |
| `ms` | number | time spent building it |

### `threads[]`

| Field | Type | |
| --- | --- | --- |
| `id` | string | `"t2"` |
| `tid` | integer | kernel thread id |
| `name` | string | `comm` |
| `pc` | string \| null | `null` if its registers could not be read |
| `where` | string | frame 0 named as `ldb threads` names it: `"__lll_lock_wait+0x2e (libc.so.6)"`, `"total (inventory.c:63)"`, `"restock [inlined in main] (inventory.c:49)"` |
| `src_frame` | string \| null | the innermost frame with source when it is not frame 0, `"f2"`; `null` when frame 0 has source or frames were not unwound |
| `src_where` | string \| null | that frame named as `ldb threads` names it: `"transfer (deadlock.c:14)"` |
| `stopped` | boolean | it is the thread that stopped |
| `frame_count` | integer \| null | frames in `frames` for it (`null`: not unwound for this snapshot) |
| `more_frames` | boolean | unwinding stopped at the limit; there are more frames |
| `unwind_end` | string \| null | why unwinding ended: `"outermost frame"`, `"return address is 0 (outermost)"`, `"unreadable stack memory at 0x..."`, ... |
| `syscall` | object \| null | the system call it is in (below) |

### Frames

```json
{"id":"f1","pc":"0x40120c","fn":"report","args":"title=0x4005bf \"recent total\"","file":"inventory.c","line":68,
 "path":"/work/inventory.c","module":"inventory","inlined":true,"phys":1,"unwind":"eh_frame",
 "cfa":"0x7fffffffd9f0","sp":"0x7fffffffd9c0","below_main":false}
```

| Field | Type | |
| --- | --- | --- |
| `id` | string | `"f0"`, numbered as `ldb bt` numbers them (inlined calls count as frames) |
| `pc` | string | the frame's pc (a return address for callers) |
| `fn` | string | function name as `ldb bt` shows it (for code known only from ELF symbols, the symbol name without an offset), `"??"` when unknown |
| `args` | string \| null | the arguments as `ldb bt` shows them (`"n=4, items=0x403080"`, `""` for none), each value at most 160 bytes; `null` when unknown (no debug information) or not computed (frames beyond the 16th, and threads that are not detailed) |
| `file`, `line` | string, integer \| null | source position (file name as in the line table) |
| `path` | string \| null | the source file's full path |
| `module` | string \| null | module file name |
| `inlined` | boolean | an inlined call, not a real frame |
| `phys` | integer | index of the physical frame; display frames with the same `phys` share registers and stack |
| `unwind` | string | how this frame was found: `"context"` (frame 0), `"eh_frame"`, `"debug_frame"`, `"frame_pointer"`, `"entry_point"`, `"ra_at_sp"` (the last three are heuristics) |
| `cfa`, `sp` | string \| null | the frame's canonical frame address and stack pointer |
| `below_main` | boolean | below the outermost `main` (`ldb bt` hides these without `--full`) |

**Naming frame 0.** At a stop, an inlined call whose code starts exactly at the pc is not
entered yet (gdb's rule): frame 0 is its caller, at the call site. The exception is a
function a breakpoint of this stop was set on (`break restock` stops in `restock`, not in a
call `restock` makes at its first instruction). `ldb bt`, the stop report, `ldb regs`,
`ldb threads`, the `stop` event and the snapshot all follow this rule.

### Register lists

An array of `[name, value, annotation]`, always three elements, in this order: `rax rbx rcx
rdx rsi rdi rbp rsp r8 r9 r10 r11 r12 r13 r14 r15 rip eflags fs_base gs_base orig_rax`.
`value` is a hex string, or `null` when unknown in that frame (caller frames: registers the
callee did not save, and `eflags`, `orig_rax`). `fs_base` and `gs_base` are per thread and
the same in every frame. `annotation` is an object, `{}` when there is nothing to say:

- a pointer annotation (below) for the general registers and `rip`;
- `eflags`: `{"flags":"PF ZF IF"}`;
- `orig_rax` when it is not -1: `{"syscall":"futex"}` (the name, or `"syscall 335"`).

```json
["rcx","0x403090",{"region":"data","map":"inventory","perms":"rw-","sym":"recent+0x10","deref":"0x404370"}]
["rax",null,{}]
```

### Pointer annotation

What a 64-bit value points to, as far as the memory map and the symbols tell (one function,
`inspect::annotate`, also meant for the CLI). All fields `opt`:

| Field | Type | |
| --- | --- | --- |
| `region` | string | `"code"` (an executable mapping), `"stack"` (`[stack]`, or a mapping holding a thread's stack pointer), `"heap"` (`[heap]`), `"data"` (a file mapping that is not executable, `[vvar]`), `"anon"` (another anonymous mapping: thread arenas, `mmap`) |
| `map` | string | the mapping: file name (`"libc.so.6"`), `"[heap]"`, `"[stack]"`, `""` for anonymous |
| `perms` | string | `"r-x"`, `"rw-"`, ... |
| `thread` | string | the thread whose stack this is (`"t2"`) |
| `sym` | string | `"symbol+0x10"` (`"symbol"` at offset 0) when a symbol (function or object) covers the address, else `"module+0x1f4ac8"` inside a module, else absent |
| `src` | string | for code: `"inventory.c:63"` |
| `deref` | string | the 8 bytes at the address (little-endian), for readable non-code mappings |
| `str` | string | when the address holds at least 4 printable ASCII characters ending in NUL: the string, at most 64 characters (`...` appended when longer) |
| `note` | string | `"not canonical"` for an address outside both canonical halves |

Values that are not addresses of a mapping and are canonical get `{}`.

### Stack (per detailed thread)

`{"sp":"0x7fffffffd9b8","words":[[addr, value, annotation], ...]}`: 32 consecutive
8-byte words from the stack pointer up. `value` is `null` where unreadable. The annotation
is a pointer annotation of the value plus:

- `phys` (integer) and `frame` (string): the physical frame whose stack area (`[sp, cfa)`)
  holds the word, and the id of its real function's display frame (the outermost display
  frame of that physical frame: inlined calls share their caller's stack area, so at stop
  `e1` of the inventory example the area of `report [inlined]` and `main` is labelled
  `"f2"`); absent above the last unwound frame;
- `ret` (string): the word is the return address of that frame (it sits at `cfa - 8` and
  equals the caller's pc): the same frame id. Its `src` is then the caller's line (the
  call), not the line after it.

```json
["0x7fffffffd9b8","0x40120c",{"region":"code","map":"inventory","perms":"r-x","sym":"main+0x16c","src":"inventory.c:68","phys":0,"frame":"f0","ret":"f0"}]
```

### Code (per detailed thread)

`{"pc":"0x401420","insns":[...],"error":null}`: up to 24 instructions, up to 8 of them
before the pc. Earlier instructions are found by decoding forward from the function's
start (or, without one, from the nearest earlier address that decodes onto the pc), so the
pc is always an instruction boundary. Code is read from the process with breakpoint bytes
hidden.

```json
{"addr":"0x401420","sym":"total+0x30","bytes":"035018","len":3,"flow":"seq","target":null,"target_sym":null,"text":"add edx,DWORD PTR [rax+0x18]","bp":[],"pc":true}
```

| Field | Type | |
| --- | --- | --- |
| `addr` | string | |
| `sym` | string \| null | `"total+0x30"` |
| `bytes` | string | hex, no spaces |
| `len` | integer | |
| `flow` | string | control-flow class from ldb-x86, as `ldb disas` prints it: `seq`, `jmp`, `jcc`, `call`, `loop`, `xbegin`, `xabort`, `jmp-indirect`, `call-indirect`, `jmp-far`, `call-far`, `ret`, `retf`, `iret`, `syscall`, `sysret`, `sysenter`, `sysexit`, `int3`, `int1`, `int`, `ud`, `hlt`, or `bad` (undecodable byte) |
| `target` | string \| null | direct branch target |
| `target_sym` | string \| null | its symbol, `"total+0x3c"` |
| `text` | string \| null | the instruction in Intel syntax (decision V6), from the core disassembler ldb-disasm, exactly as `ldb disas` prints it: objdump's spelling with single spaces, then ` <sym+off>` after a branch target or a RIP-relative address (`"call 0x401216 <add>"`, `"mov edx,DWORD PTR [rip+0x1f40] # 0x403184 <counter>"`). `null` when the instruction is not known: the bytes do not decode, or no table entry names them (objdump's `(bad)`) |
| `bp` | array of strings | breakpoints at this address |
| `pc` | boolean | the thread's pc |

### Source (per detailed thread)

`{"frame":"f0","file":"inventory.c","path":"/work/inventory.c","line":63,"first":56,"lines":[...],"error":null}`:
15 lines around the selected frame's line (7 before, 7 after, fewer at the start or end of
the file), each at most 200 characters; `lines[0]` is line `first`. `frame` is `null` and
the rest absent when no frame of the thread has source; `lines` is `null` with `error` set
when the file cannot be read on this machine.

### Variables

`"t1.f0":{"function":"total","args":[["n","4"],["items","(struct item * const*) 0x403080"]],"locals":[["it","(struct item *) 0xdddddddddddddddd"],["i","2"],["sum","-572661301"]],"error":null}`

For the selected frame of each detailed thread, and the other frames among the first 8 of
the focus thread (not below `main`). Values are rendered by `ldb-fmt` as `ldb args` and `ldb locals` render
them, each under 2,048 bytes; elided parts show as `...+N` or `{...}` without the `#vN`
handle (the viewer cannot ask for more, decision V2). At most 64 arguments and 64 locals
per frame (`more_args`, `more_locals`: `opt`, how many more). A frame without debug
information: `{"function":"free","args":[],"locals":[],"error":"free has no DWARF description (ELF symbol only): its variables are unknown"}`.

### Fault

For a SIGSEGV or SIGBUS of the stopping thread, from the faulting instruction (ldb-disasm
decodes its memory operands: base, index, scale, displacement with EVEX compressed
displacements scaled, segment and size) and frame 0's registers. With several memory
operands (`movs`, `cmps`) it is the first whose address is not canonical or not mapped,
else the first:

```json
{"thread":"t1","insn":"0x401420","access":"read","operand":"DWORD PTR [rax+0x18]","base":"rax","index":null,"scale":1,
 "disp":"0x18","seg":null,"address":"0xddddddddddddddf5","canonical":false,"mapped":false,"region":null,
 "kernel_addr":null,"text":"read DWORD PTR [rax+0x18] = 0xddddddddddddddf5 (not canonical)",
 "insn_text":"add edx,DWORD PTR [rax+0x18]"}
```

| Field | Type | |
| --- | --- | --- |
| `thread` | string | the thread that faulted |
| `insn` | string | the pc |
| `access` | string \| null | `"read"`, `"write"`, `"read-write"`, `"address"` (computed only, as `lea`), `"execute"` (the pc itself is not executable memory: a jump or call to a bad address; `address` is the pc), `"unknown"` (the instruction accesses memory in a way ldb-x86 does not classify); `null` when no operand was found |
| `operand` | string \| null | the operand as ldb-disasm prints it, with its size: `"DWORD PTR [rax+0x18]"`, `"QWORD PTR [rbx+rcx*8-0x8]"`, `"DWORD PTR [rip+0x2f0a]"`, `"QWORD PTR fs:[rax]"`, `"BYTE PTR ds:[rsi]"`; implicit stack accesses (no operand in the instruction text): `"[rsp-0x8]"` (push, call), `"[rsp]"` (pop, ret), `"[rbp]"` (leave) |
| `base`, `index` | string \| null | register names |
| `scale` | integer | 1, 2, 4, 8 |
| `disp` | string | signed hex: `"0x18"`, `"-0x8"` |
| `seg` | string \| null | `"fs"` or `"gs"` |
| `address` | string \| null | the computed effective address |
| `canonical` | boolean \| null | `address` is in one of the canonical halves (48-bit) |
| `mapped` | boolean \| null | `address` lies in a mapping |
| `region` | string \| null | its region, as in a pointer annotation |
| `kernel_addr` | string \| null | the fault address the kernel reported (`si_addr`); `null` for a general-protection fault (code 128), which reports none |
| `text` | string | the line the crash report prints after `fault: ` |
| `insn_text` | string \| null | the faulting instruction as in a code entry's `text` (the crash report prints it after `insn: `); `null` when the pc holds no known instruction |

### System calls (`threads[].syscall`)

For a thread stopped inside a system call (`orig_rax >= 0`). Arguments are decoded for
`futex`, `read`, `write`, `poll`, `ppoll`, `nanosleep`, `clock_nanosleep`, `wait4`,
`epoll_wait`, `epoll_pwait`; other calls get their name (for about 60 common ones) and raw
arguments.

```json
{"nr":202,"name":"futex","args":["0x4030a0 <audit>","FUTEX_WAIT_PRIVATE","2","NULL"],
 "raw":["0x4030a0","0x80","0x2","0x0","0x0","0x0"],"rax":"0xfffffffffffffe00",
 "text":"futex(0x4030a0 <audit>, FUTEX_WAIT_PRIVATE, 2, NULL)"}
```

`name` is `null` for an unknown number (`text`: `"syscall 335(0x1, ...)"`). `rax` is the
current value of rax (`-512`, `-ERESTARTSYS`, while the call is interrupted by the stop).

## 6. `events.jsonl`

- Created by each daemon at start (mode 0600); the previous daemon's file is renamed
  `events.prev.jsonl` (replacing an older one), as the journal is.
- First line: a `hello` (seq 0) with `follows: "file"`. Then every event of the sequence,
  exactly as sent on the socket, in `seq` order, including snapshots. `heartbeat`, `hello`
  and `resync` lines of connections are not written.
- **Cap: 64 MiB.** When appending an event would take the file past 64 MiB minus 4 KiB, the
  daemon writes one `capped` line (seq 0) and stops writing the file for the rest of its
  life. The socket stream is not affected. A reader replaying a capped file shows the
  session up to `capped.next_seq - 1` and says that the rest is missing.
- Written synchronously by the publishing thread (an append to a regular file in the
  private session directory).

## 7. Hub start-up handshake (`ldb viz`)

One hub per user and base directory.

- The hub binary is `ldb-viz`. `ldb viz` looks for it next to the `ldb` executable, then on
  `PATH` (`$LDB_VIZ` overrides both); if it is missing, `ldb viz` fails with exit code 1 and
  says how to build it.
- **Lock.** The hub takes `flock(LOCK_EX | LOCK_NB)` on `<base>/hub.lock` (creating it,
  mode 0600) and holds it for its whole life. If the lock is held, another hub runs: the
  new one exits with code 3 without touching `hub.json`.
- **Announcement.** Once it listens, the hub writes `<base>/hub.json` atomically (to
  `hub.json.tmp`, mode 0600, then `rename`), and removes it when it exits cleanly:

  ```json
  {"v":1,"pid":4242,"port":7319,"token":"9f86d081884c7d659a2feaa0c55ad015","url":"http://127.0.0.1:7319/?token=9f86d081884c7d659a2feaa0c55ad015","started":1764932691.402}
  ```

  `token` is 128 random bits as 32 lowercase hex digits; `url` is what `ldb viz` prints,
  verbatim.
- **Start.** `ldb viz [--port N]`:
  1. If `hub.json` exists, names a live process, `hub.lock` is held, and a TCP connection to
     `127.0.0.1:<port>` succeeds within 1 s: prints its `url` (the hub was already running).
  2. Otherwise it starts `ldb-viz [--port N]` with `LDB_DIR` set to the base directory it
     resolved (so both use the same one), stdin `/dev/null`, stdout and stderr appended to
     `<base>/hub.log` (created mode 0600, and made 0600 if it exists: the hub prints its URL,
     token included, there), in the client's own process group (not a new one). The hub,
     having no terminal, calls `setsid()` before anything else, as `ldbd` does: it then
     leads a new session and process group without a controlling terminal, so the end of the
     terminal, of `ldb viz` or of its process group does not reach it (a process group
     leader could not call `setsid()`, which is why `ldb viz` does not make one). `ldb viz`
     waits up to 10 s for a `hub.json` naming a live process with a listening port (its
     child, or the hub that won a race and made the child exit with code 3), then prints the
     `url`. If the child exits otherwise, `ldb viz` fails and shows the end of `hub.log`.
- The port is the hub's choice when `--port` is not given (the hub documents its default).

## 8. Differences from the design page

- `hello`, `resync` and `heartbeat` carry `seq` 0: they are connection-level messages, not
  part of the event sequence, never in the ring; `heartbeat` is not in `events.jsonl`.
- `stack`, `code` and `source` in a snapshot are keyed by thread (the design example had a
  single object), so that a deadline stop can show every waiting thread; `focus` and
  `detail` name the threads. Register lists are always `[name, value, annotation]` (the
  design example also had two-element entries).
- Thread `where` strings follow `ldb threads` (`func+0x2e (libc.so.6)`), and the inline
  naming rule is now the same in every command (the inconsistency the design page noted
  at stop `e2` is fixed).
- `run` events have `event: "start" | "end"`; `state` has `"busy"` and `"closed"`.
- The subscription line may carry `daemon` (optional).
- `stop` names the command that caused it (`command`); the hub no longer has to infer it
  (it still does for recordings without the field).
- Code entries carry the instruction text (`text`), and the fault its instruction
  (`insn_text`) and an operand with its size: the core disassembler ldb-disasm exists now.
- Experiments (milestone M3) add the `experiment` and `experiment.progress` events and the
  `probe` stop reason; their probe call paths feed the explored-paths tree (F-89).
