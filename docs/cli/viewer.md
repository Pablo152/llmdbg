# viewer: ldb viz: the live viewer for a person

**`viz [--port N]`** — print the URL of the live viewer, a read-only browser view of every
session on this machine (docs/PRD.md section 5.8): registers, code, source, stack,
backtrace and variables at each stop, and every command an agent ran with the exact text
it received. Starts the viewer's hub, `ldb-viz`, if it is not running (found next to
`ldb`, else on `PATH`, or `$LDB_VIZ`), on 127.0.0.1 only; the URL carries a random access
token, so keep it private. The viewer cannot send commands or change the target, and
costs a session nothing when nobody watches; while someone does, each daemon builds a
snapshot of every stop after answering, and gives it up as soon as your next command
arrives. Runs in the client: no session or daemon is involved. It cannot be inside a
`batch`.

```
viewer: http://127.0.0.1:7319/?token=9f86d081884c7d659a2feaa0c55ad015
hub pid 4242 started now (log /run/user/1000/llmdbg/hub.log); it shows every session under /run/user/1000/llmdbg
read-only: the viewer shows what each session publishes and cannot send commands; the URL holds the access token, keep it private
[viz | hub pid 4242 | 127.0.0.1:7319]
```

| Environment | Meaning |
| --- | --- |
| `LDB_VIZ` | Path of the viewer hub `ldb-viz` for `ldb viz` (default: next to `ldb`, else `PATH`). |

Without `ldb-viz` installed: `error: the viewer hub ldb-viz is not installed (looked in
DIR and PATH)` with `fix: cargo build --release -p ldb-viz ...`. The protocol between the
daemons and the hub is in `docs/viz-protocol.md`. Experiments add their call paths' hit
counts to the viewer's explored-paths tree.
