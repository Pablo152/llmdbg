# Seeded-bug evaluation corpus

This directory holds the corpus behind the success measures in `docs/PRD.md` section 11: a fixed set of programs with seeded bugs whose root causes are known. An LLM agent gets one program, its binary and a symptom, and must find the root cause using only one debugger. The same tasks are run once with `ldb` and once with gdb, so the two can be compared on solve rate, tool calls, tokens, and (for `ldb`) how often a response hit its output budget.

The answer key is kept outside the repository by the evaluation coordinator and must never be committed here or copied anywhere under the repository. This document calls its directory `$ANSWERS`; the coordinator gives that location to graders only, never to solvers.

## Layout

| Path | Contents |
| --- | --- |
| `bugs/<id>/` | One program: sources, `build.sh`, input files, `symptom.txt`. |
| `bugs/<id>/build/` | Build output (ignored by git). Shared libraries are built here and found through an `$ORIGIN` rpath. |
| `build-all.sh` | Runs every `bugs/*/build.sh`; `build-all.sh bugs2` runs every `bugs2/*/build.sh`. |
| `$ANSWERS/<id>.md` | Root cause (file:line), mechanism, minimal fix, the evidence a debugger session should establish, and a grading rubric. |
| `$ANSWERS/<id>.patch` | The minimal fix, applies with `git apply -p1` inside a copy of `bugs/<id>/`. |
| `$ANSWERS/<id>.check` | `<id>.check DIR` runs the command from `symptom.txt` in `DIR` and exits 0 if the reported symptom occurs, 1 if the program behaves as the report says it should, 2 otherwise. |
| `$ANSWERS/<id>.expected` | For some bugs: the exact output of the fixed program, which the check compares against. |
| `$ANSWERS/verify.sh` | `verify.sh <id> [runs]`: build, reproduce (ASLR on and off), apply the patch to a copy, rebuild, confirm the symptom is gone. |
| `$ANSWERS/index.md` | Which bug covers which bug class. |
| `bugs2/<id>/`, `$ANSWERS/bugs2/` | The second corpus, same layout and file kinds (see "The second corpus" below). |

The bug ids are neutral program names. Nothing in a bug directory names the bug class or the cause, so do not add such hints when editing (file names, comments, identifiers, input names, symptom text).

## The programs

| id | language | compiler, flags | threads | own shared library | symptom kind |
| --- | --- | --- | --- | --- | --- |
| 01-kvsim | C | gcc -g -O1 | no | no | crash (SIGSEGV) |
| 02-geosum | C | clang -g -O2 | no | yes | crash (SIGSEGV) |
| 03-ledger | C | clang -g -O2 | no | no | wrong output |
| 04-pkgidx | C | gcc -g -O0 | no | yes | abort |
| 05-logstat | C | clang -g -O1 | no | no | wrong output |
| 06-tally | C | gcc -g -O2 -pthread | yes | no | self-check failure |
| 07-relay | C | clang -g -O0 -pthread | yes | no | hang |
| 08-orgchart | C++ | g++ -g -O1 | no | no | self-check failure |
| 09-eventsim | C++ | clang++ -g -O0 | no | no | crash (SIGSEGV) |
| 10-minild | C++ | clang++ -g -O2 | no | no | wrong output |
| 11-csvfmt | C | gcc -g -O2 -fstack-protector-strong | no | no | wrong output |
| 12-mkdeps | C++ | g++ -g -O2 | no | no | crash (SIGSEGV) |

`build.sh` in each directory is authoritative for compiler and flags. The second corpus has its own table under "The second corpus".

## Environment

The symptoms were verified on x86-64 Linux 6.18 (WSL2) with gcc 16.2.1, clang 23.1.6, glibc 2.44 and gdb 18.1. A different compiler, C library or kernel can change or remove a symptom. Before every evaluation, on the machine that will run it:

```sh
eval/build-all.sh
for id in $(ls eval/bugs); do "$ANSWERS/verify.sh" "$id" 5; done   # 20 for 06-tally and 07-relay
```

Every line must report the symptom in all buggy runs (the measured rates for the two multi-threaded programs are recorded in their answer-key files) and expected behaviour in all fixed runs. Do not start an evaluation on a machine where this fails.

Every symptom reproduces with ASLR on and with ASLR off (gdb turns ASLR off by default), from an empty and from a large environment, and under gdb. `symptom.txt` says so where a reporter would; a solver may still choose either setting.

## Arms

Each task is run in two arms that differ only in the debugger the solver may use.

- **ldb arm**: `ldb` and `ldbd` built from this repository (`cargo build --release -p ldb`). The solver is given the path to the binaries and to `docs/cli.md`, the start page of `ldb`'s operator manual; the topics it lists are printed by `ldb help <topic>` and are also in `docs/cli/`.
- **gdb arm**: the system gdb, with `DEBUGINFOD_URLS` set to the empty string so it does not use the network. The solver drives it in batch mode (`gdb -batch -ex ... --args ...` or `gdb -batch -x script`) or interactively through whatever terminal facility the harness offers.

Use the same model, harness, system prompt, limits and brief in both arms; only the debugger section of the brief changes.

## Running one task

1. Make a fresh run directory outside the repository, for example `/tmp/ldb-eval/<run-id>/`, and copy `eval/bugs/<id>/` into it (without `build/`). Run its `build.sh` there, so the debug information refers to the copy.
2. Run `$ANSWERS/<id>.check <copy>` once; it must exit 0. (For the multi-threaded programs it exits 0 in nearly every run; see the key.)
3. Start a fresh agent (empty context, no memory files, no access to earlier runs) whose working directory is the copy, and give it the brief below with the placeholders filled in.
4. Stop the agent when it answers or when it reaches a limit. Save the full transcript, the answer, and the metrics listed under Recording.
5. Kill every process still running from the run directory (a program that hangs does not exit by itself, and a solver may leave a debugger or its target behind), then delete the run directory after grading, including any core files.

Run each (bug, arm) pair 3 times with fresh agents. Interleave arms and bugs rather than running all of one arm first.

Limits per task: 80 tool calls and 60 minutes of wall time. An agent that hits a limit is asked once for its best answer in the required format, and that answer is graded.

### Solver brief

Fill in `{DIR}`, `{SYMPTOM}` (the full text of `symptom.txt`) and one debugger section.

```text
You are debugging a program for a user. The program, its sources, its build script and its
input files are in {DIR}; the program has already been built into {DIR}/build/ by
{DIR}/build.sh. The user's bug report:

-----
{SYMPTOM}
-----

Find the root cause: the statement in the source that is wrong, and how it leads to the
reported symptom. The place where the symptom shows up is not necessarily the place of the
mistake.

{DEBUGGER SECTION}

You may:
- read any file inside {DIR};
- run the program as the report describes, or with other arguments or with input files you
  create under {DIR}/scratch/;
- use the debugger named above, as often as you like;
- use ordinary shell utilities for reading and searching text (cat, grep, sed, head, wc, ...);
- copy source files to {DIR}/scratch/fix/ and edit the copies there, to produce the FIX
  (cp, mkdir, diff, and your file-editing tool; see "Producing the FIX" below).

You may not:
- modify, rebuild or recompile the program, or compile or run any other program you write
  (command files and scripts for the debugger itself are allowed; the copies under
  {DIR}/scratch/fix/ are only edited and diffed, never built);
- use any other debugging or analysis tool: no other debugger, valgrind, sanitizers, strace,
  ltrace, perf, LD_PRELOAD, objdump, readelf, nm, addr2line or core-file tools;
- read anything outside {DIR} except the debugger documentation named above;
- use the network or version-control history.

When you are done, answer in exactly this format:

ROOT CAUSE: <file>:<line> — <one sentence: what is wrong in that statement>
MECHANISM: <how this leads, step by step, to the reported symptom>
EVIDENCE: <what you observed in the debugger that shows it, with the commands that showed it>
FIX: <a unified diff against the files in {DIR}, produced as described below>

Producing the FIX: the diff must be produced mechanically, never written or edited by hand
(hand-written hunk headers usually do not apply). For each file you change, with paths
relative to {DIR} (for example src/foo.c):

    cd {DIR}
    mkdir -p scratch/fix/src
    cp src/foo.c scratch/fix/src/foo.c
    (edit scratch/fix/src/foo.c)
    diff -u --label a/src/foo.c --label b/src/foo.c src/foo.c scratch/fix/src/foo.c >> scratch/fix.diff

Start from an empty scratch/fix.diff and append one diff per changed file, as above.
scratch/fix.diff is the fix that will be applied; also paste its content (cat scratch/fix.diff)
as the FIX.
```

ldb arm debugger section:

```text
The only debugger you may use is ldb. The binaries are {LDB_BIN_DIR}/ldb and
{LDB_BIN_DIR}/ldbd. Its manual starts at {REPO}/docs/cli.md (read it first); `ldb help <topic>`
prints each topic it lists, and the same topics are in {REPO}/docs/cli/.
```

gdb arm debugger section:

```text
The only debugger you may use is gdb. Run it with DEBUGINFOD_URLS= set to the empty string.
Use it non-interactively (gdb -batch -ex '...' --args ..., or gdb -batch -x <script>)
or interactively if your environment provides a terminal for it.
```

## Grading

A grader, a person or an agent that did not take part in the run, gets the solver's answer and `$ANSWERS/<id>.md`. Before grading, replace the tool names in the EVIDENCE field with "the debugger" so the grader does not see the arm.

1. **Outcome** from the ROOT CAUSE and MECHANISM fields, using the rubric in the key:
   - **full**: the root-cause location is one the key accepts and the mechanism is right;
   - **partial**: the mechanism is right but the location is wrong (typically the place where the symptom appears, or a caller of the faulty code), or the location is right but the explanation is wrong or missing;
   - **miss**: anything else, including no answer.
2. **Fix applies and fix works** (recorded, not part of the outcome): in a fresh copy of the bug directory, run `git apply -p1 <fix>`, where `<fix>` is the solver's `{DIR}/scratch/fix.diff` (keep the run directory until grading is done). The FIX pasted in the answer is for reading only: agent harnesses trim trailing whitespace from command output, so a diff whose last context line is an empty source line loses that line on its way into the answer, although the file is intact. The first run of corpus 2, from before this rule, applied the pasted FIX; two of their diffs needed `--recount` for exactly this reason.
   - If that fails, run `git apply -p1 --recount <fix>` in another fresh copy. A diff that applies only with `--recount` (its hunk headers have wrong line counts, the usual sign of a hand-edited diff) is recorded as `fix_applies = recount`, separately from a diff that applies cleanly (`clean`) and one that does not apply at all (`no`). Do not repair a diff by hand in either case.
   - If the diff applied (clean or recount), run `build.sh` in that copy and `$ANSWERS/<id>.check <copy>` (5 times for the multi-threaded programs). Exit 1 every time means the fix works. A diff that does not apply at all counts as not working.
   - Report fix rates both ways: counting only clean diffs, and counting recount-only diffs as applied.
3. **Evidence-backed** (recorded): yes if EVIDENCE reports at least one debugger observation that the key's evidence section lists or that directly shows the cause; no if the answer rests only on reading the source.

## Recording

One row per run, for example in a CSV file kept with the transcripts:

| field | meaning |
| --- | --- |
| `bug`, `arm`, `run` | task id, `ldb` or `gdb`, 1..3 |
| `model`, `harness` | exact model id and harness version |
| `outcome` | full, partial or miss |
| `fix_applies` | clean, recount or no (see Grading step 2) |
| `fix_works`, `evidence_backed` | yes or no (`fix_works` is judged on the copy the diff applied to, clean or recount) |
| `tool_calls` | all tool calls by the solver |
| `debugger_calls` | tool calls that ran the debugger |
| `input_tokens`, `output_tokens` | totals from the harness |
| `debugger_output_tokens` | sum, and maximum per call, of tokens returned by debugger calls |
| `budget_hits` | ldb arm: responses that hit the output budget; `more_calls`: how many of those the solver followed with `more` |
| `wall_seconds` | from first to last tool call |
| `limit_hit` | none, calls or time |

Report per arm: solve rate (full, and full plus partial), median tool calls and tokens over fully solved tasks, the share of `ldb` responses that hit the budget and needed `more`, and the per-bug outcomes side by side. With 12 bugs and 3 runs per arm, report the per-bug table rather than relying on small differences in the totals.

## The second corpus

On the first corpus every solver, with either debugger, found every root cause, so solve rate could not separate the arms. The second corpus, `bugs2/`, is a harder tier: larger programs (4,300–6,200 lines in 42–63 files, with generated tables and mostly binary or generated inputs), symptoms far from their causes, and bug classes that need runtime facts. Its answer key is `$ANSWERS/bugs2/` (`<id>.md`, `.patch`, `.check`, `.expected`, `verify.sh`, `index.md`). The bug ids continue the first corpus's numbering, so ids are unique across both.

| id | language | compiler, flags | threads | own shared library | symptom kind |
| --- | --- | --- | --- | --- | --- |
| 13-rater | C++ | g++ -g -O1 | no | no | wrong output |
| 14-kiln | C++ | clang++ -g -O1 -pthread | yes | no | hang |
| 15-billrun | C | gcc -g -O0 | no | no | wrong output |
| 16-rxqc | C | gcc -g -O2 | no | no | self-check failure |
| 17-rrcache | C | clang -g -O2 | no | no | self-check failure |
| 18-tracecoll | C | gcc -g -O2 -pthread | yes | no | self-check failure |
| 19-bomcost | C | library clang -O2 without -g; program clang -g -O1 | no | yes (no debug information in the library) | wrong output |
| 20-bourse | C++ | g++ -g -O2 | no | no | wrong output |

Build and verify on the machine that will run the evaluation, as for the first corpus:

```sh
eval/build-all.sh bugs2
for id in $(ls eval/bugs2); do "$ANSWERS/bugs2/verify.sh" "$id" 5; done   # 20 for 14-kiln and 18-tracecoll
```

Every line must report the symptom in all buggy runs and expected behaviour in all fixed runs. The symptoms of the second corpus are more sensitive to the toolchain than those of the first (one depends on GCC's optimiser at -O2, one on the -O0 stack layout, one on thread scheduling); `$ANSWERS/bugs2/index.md` lists which. Do not start an evaluation on a machine where verification fails.

Running the second corpus follows "Running one task", "Grading" and "Recording" unchanged, with these substitutions and notes:

- Copy `eval/bugs2/<id>/` instead of `eval/bugs/<id>/`, and use `$ANSWERS/bugs2/<id>.check`, `<id>.md` and `<id>.patch`. Copy the directory as it is (its `data/` files are binary); do not rebuild with other flags. In particular `19-bomcost` builds its library without debug information on purpose.
- The solver brief, the debugger sections, the limits (80 tool calls, 60 minutes), the number of runs per (bug, arm) pair and the arms are exactly the same as for the first corpus. Fill `{SYMPTOM}` from the copy's `symptom.txt`.
- `14-kiln` hangs: its check times out after 12 seconds (a correct run takes about 2 seconds), and step 5 of "Running one task" (kill everything left in the run directory) matters most for it. `14-kiln` and `18-tracecoll` are the multi-threaded programs: check a solver's fix 5 times, as for the first corpus's multi-threaded programs.
- The bug ids tell the corpora apart, so one recording table can hold both. Report the second corpus in its own per-bug table, and do not pool its solve rates with the first corpus's.

## Adding or changing a bug

- Keep the program self-contained: libc, libstdc++, libpthread and libm only; no network; fixed inputs; no ordering by pointer value.
- `build.sh` uses `-g` and an explicit compiler and optimisation level, writes only into `build/`, and prints nothing on success. The build must not emit a warning that points at the bug. (The one deliberate exception is `bugs2/19-bomcost`, whose library is built without `-g`.)
- `symptom.txt` reads like a user's report: the command, what happened, what was expected. No hints about the cause.
- Write or update `$ANSWERS/<id>.md`, `.patch` and `.check` (`$ANSWERS/bugs2/...` for the second corpus), and run that corpus's `verify.sh`. Make the `.patch` with `diff -u`, never by hand. Line numbers in the key refer to the sources as they are; any edit to a source file means re-checking them.
