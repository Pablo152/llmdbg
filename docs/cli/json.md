# json: --json answers and their item keys

`--json` (a global flag, anywhere before `--`) answers as one JSON object on one line
instead of text, with the same content.

**JSON answers**: `{"ok":true,"cmd":KIND,"head":{...},ITEMS:[...],"more":{...}?,"notes":[...]?,"status":{...}}`.
`KIND` is the document kind: the command name, except that every run command (`run`,
`continue`, `stepi`, `finish`, `until`, `attach`, `wait`) answers with a stop report of
kind `stop`. `ITEMS` is named per kind: `frames` (bt, stop), `threads` (threads; a stop
report at a deadline/interrupt/attach), `registers`, `lines` (mem, frame, output, help),
`instructions` (disas), `breakpoints` (breaks), `locations` (break), `variables` (args,
locals), `matches` (info, find), `facts` (info, print, `more vN`), `lines` (also call),
`modules`, `entries` (journal), else `items`. Addresses are hex
strings (`"0x401275"`); unknown values are `null`. Each JSON item carries the same facts
as its text line; frame ids in JSON are always canonical (`e1.f0`, `e1.t3.f2`).

- **Errors**: `{"ok":false,"error":{"code":...,"message":...,"fix":...},"status":{...}}`
  (`ldb help errors`).
- **Status**: `status.state` and the other fields: `ldb help stops`.
- **Cut output**: the `more` object (`ldb help output-budget`); the budget counts the JSON
  bytes.
- Command-specific heads: a crash's `head.fault` (`ldb help signals`), a watchpoint stop's
  `head.stop` (`ldb help watch`), `print` (`ldb help expressions`), `call`
  (`ldb help call`), experiments (`ldb help experiments`), `batch` (`ldb help batch`),
  `disas` instructions (`ldb help code`).
