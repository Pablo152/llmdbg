# errors: error: and fix: lines, error codes, exit codes

**Errors** say what failed and the command that fixes it, exit code 1:

```
error: the program is not running
fix: ldb run
[not started | prog-gcc-O0]
```

JSON: `{"ok":false,"error":{"code":"no-process","message":"...","fix":"ldb run"},"status":{...}}`.
Codes: `usage`, `no-program`, `no-process`, `already-running`, `busy`, `not-found`,
`stale`, `target`, `symbols`, `io`, `unavailable`, `timeout`, `no-thread`, `no-daemon`,
`daemon`, `protocol`, `internal`, `viz` (the viewer hub could not be started).

| Exit code | Meaning |
| --- | --- |
| 0 | Success. A crash, an exit or a deadline is a successful run: read the report. |
| 1 | The debugger answered with an error (`error:` / `fix:` lines). |
| 2 | The daemon could not be reached or the protocol failed (see `daemon.log` in the session directory, `ldb help session`). |

`ldb batch` has its own exit codes (`ldb help batch`). Errors of expressions show the
offending part (`ldb help expressions`); `busy` is explained in `ldb help clients`; a stale
frame id in `ldb help identifiers`.
