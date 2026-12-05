#!/usr/bin/env bash
# The verification gate for core code (PRD sections 7.3 and 8).
#
#   1. cargo test for the whole workspace;
#   2. the tests of scripts/split_generated.py;
#   3. re-translate the core crates listed in core/GATED (one package name per line),
#      merged into one crate `ldb_core`, with the pinned Charon and Aeneas (on at most 8
#      CPUs, holding a lock shared with other checkouts' gates), and cut the translation
#      into one Lean module per crate (scripts/split_generated.py); fail on any
#      Charon/Aeneas/splitter error (exit code or `[Error]` in the log), or `axiom` or
#      `sorry` in the output. Aeneas and the split, the slow part, are skipped when their
#      inputs and the checked-in output are unchanged (translation cache, below);
#   4. fail if the Lean in proofs/Generated differs from the fresh translation;
#   5. proof roots: every .lean file under proofs/Proofs and proofs/AxiomCheck is imported
#      (transitively) by a lake root, and every proof module is swept by an axiom check;
#   6. lake build of the generated modules and the proofs, including the axiom checks in proofs/AxiomCheck/*.lean
#      (each fails its own build if a listed theorem, or any declaration of the proof
#      modules it sweeps, depends on an axiom other than propext, Classical.choice and
#      Quot.sound);
#   7. proof hygiene: no `sorry`/`admit`, no hand-written axioms, no `native_decide`.
#
# Every stage prints its wall time; a failing stage exits non-zero and is named in the
# `check: FAIL` line. A timing summary is printed at the end either way.
#
# Usage: scripts/check.sh [--update] [--no-cache]
#   --update    copy the fresh translation into proofs/Generated instead of failing on a
#               diff, and record its cache key (do this after changing core code, then
#               review and commit the new Lean and proofs/Generated/LdbCore.cache).
#   --no-cache  always run Aeneas, even when the translation cache says it is not needed.
#
# Environment: AENEAS_CPUS (default 8) caps the CPUs Aeneas runs on; AENEAS_LOCK is the lock
# file every Aeneas run of this script holds (default below).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$HOME/.elan/bin:$PATH"
CHARON="$ROOT/tools/aeneas/charon/bin/charon"
AENEAS="$ROOT/tools/aeneas/bin/aeneas"
GEN="$ROOT/proofs/Generated"
SPLIT="$ROOT/scripts/split_generated.py"
SPLIT_TESTS="$ROOT/scripts/test_split_generated.py"

update=0
use_cache=1
for arg in "$@"; do
  case "$arg" in
    --update) update=1 ;;
    --no-cache) use_cache=0 ;;
    *) echo "usage: $0 [--update] [--no-cache]" >&2; exit 2 ;;
  esac
done

# --- stages, timing and failure reporting -------------------------------------------

now() { date +%s.%N; }
CHECK_START="$(now)"
STAGE=""          # name of the running stage ("" between stages)
STAGE_START=""
TIMINGS=()        # "seconds<TAB>stage" for each finished stage
FAILED_MSG=""

elapsed() { awk -v a="$1" -v b="$(now)" 'BEGIN { printf "%.1f", b - a }'; }

end_stage() {
  if [ -n "$STAGE" ]; then
    local t; t="$(elapsed "$STAGE_START")"
    TIMINGS+=("$t	$STAGE")
    printf -- '-- %s: %s s\n' "$STAGE" "$t"
    STAGE=""
  fi
}

stage() {
  end_stage
  STAGE="$*"
  STAGE_START="$(now)"
  printf '\n== %s\n' "$STAGE"
}

summary() {
  echo
  echo "stage times (wall):"
  local line
  for line in ${TIMINGS[@]+"${TIMINGS[@]}"}; do
    printf '  %8s s  %s\n' "${line%%	*}" "${line#*	}"
  done
  printf '  %8s s  total\n' "$(elapsed "$CHECK_START")"
}

# Explicit failure: name the stage and exit 1.
fail() {
  FAILED_MSG="$*"
  exit 1
}

on_exit() {
  local rc=$?
  [ -n "${TMP:-}" ] && rm -rf "$TMP"
  if [ "$rc" -ne 0 ]; then
    local where="${STAGE:-setup}"
    if [ -n "$STAGE" ]; then
      local t; t="$(elapsed "$STAGE_START")"
      TIMINGS+=("$t	$STAGE (FAILED)")
    fi
    summary >&2
    if [ -n "$FAILED_MSG" ]; then
      printf 'check: FAIL in stage "%s": %s\n' "$where" "$FAILED_MSG" >&2
    else
      # A command failed under `set -e` without an explicit `fail`.
      printf 'check: FAIL in stage "%s" (a command exited with status %d)\n' "$where" "$rc" >&2
    fi
    exit "$rc"
  fi
}
trap on_exit EXIT

# --- checks (functions only, no side effects) ------------------------------------------

# Charon and Aeneas colour their logs even when writing to a file (Aeneas always wraps
# the level in `\e[91m...\e[39m`), and Aeneas draws its progress bars with carriage
# returns, so an `[Error]` can follow progress text on the same physical line
# (`Translated transparent functions: [##---] 1/4 ⠙\r[Error] ...`). Logs are cleaned
# before they are searched: every `\r` becomes a line break, ANSI escapes are removed.
clean_log() { tr '\r' '\n' <"$1" | sed -E 's/\x1b\[[0-9;?]*[A-Za-z]//g'; }

# Lines of an Aeneas log (cleaned) that report an error: `[Error] ...` (the level is
# padded to 15 characters when not coloured, so allow trailing blanks in the brackets).
aeneas_errors() { clean_log "$1" | grep -E '^\[Error *\]'; }
# rustc-style error lines in a Charon log: `error: ...`, `error[E0425]: ...`.
charon_errors() { clean_log "$1" | grep -E '^error(\[[A-Za-z0-9]+\])?:'; }

# Checks of translated Lean (the files `$1/*.lean`). Every axiom is an unproven
# assumption about core code (an item Charon or Aeneas left opaque). A `sorry` is a
# function body Aeneas could not translate: it logs an error and writes a partial file
# (for example on a `match` directly on an array element holding a data enum; see the
# `ldb-unwind` section of docs/aeneas-notes.md).
translation_axioms() { grep -n '^axiom\b' "$1"/*.lean; }
translation_sorries() { grep -nw 'sorry' "$1"/*.lean; }

# Translation cache. Aeneas is deterministic (the same LLBC gave byte-identical Lean in
# repeated runs, on any number of CPUs), and so is the splitter, so proofs/Generated is a
# function of the LLBC, the Aeneas binary and command line, and the splitter.
# `--update` records the SHA-256 of each, and of the Lean files they gave, in
# proofs/Generated/LdbCore.cache. Aeneas and the split are skipped only when all of them
# still match: the LLBC is always rebuilt by Charon, so a changed core crate (or GATED
# list, or Charon) reruns them, and the checked-in Lean is hashed too, so an edited, stale
# or extra file in proofs/Generated also reruns them and fails the diff.
AENEAS_OPTS=(-backend lean -no-progress-bar)
CACHE="$GEN/LdbCore.cache"
sha() { sha256sum | cut -d' ' -f1; }
# Hash of the names and contents of the .lean files under directory $1.
lean_hash() {
  (cd "$1" && find . -type f -name '*.lean' | LC_ALL=C sort | while IFS= read -r f; do
     sha256sum -- "$f"; done) | sha
}
# The cache record for LLBC $1 and the Lean in directory $2.
cache_record() {
  echo "# Written by scripts/check.sh --update: SHA-256 of the inputs of the translation"
  echo "# (LLBC, Aeneas, splitter) and of the Lean files they gave. The gate skips Aeneas and"
  echo "# the split while all of them match."
  echo "llbc $(sha <"$1")"
  echo "aeneas $(sha <"$AENEAS")"
  echo "command aeneas ${AENEAS_OPTS[*]} -dest <dir> $(basename "$1")"
  echo "splitter $(sha <"$SPLIT")"
  echo "command python3 scripts/split_generated.py <dir>/LdbCore.lean <out>"
  echo "output $(lean_hash "$2")"
}

# Aeneas runs one OCaml domain per CPU it may use; on the 32-thread development host the
# default is the slowest setting (twelve crates: 116-139 s, 6.2 GB on 32 CPUs; 40-44 s,
# 5.4-5.6 GB on 8; docs/aeneas-notes.md, "Scaling the translation"). The pinned Aeneas has
# no option for the number of domains, but follows the CPU affinity, so it runs under
# `taskset` on the first AENEAS_CPUS CPUs this process may use.
AENEAS_CPUS="${AENEAS_CPUS:-8}"
# The CPUs for Aeneas as a taskset list, or nothing when there are no more than
# AENEAS_CPUS (or no taskset).
aeneas_cpus() {
  command -v taskset >/dev/null 2>&1 || return 0
  local allowed part a b i
  local -a cpus=()
  allowed="$(taskset -cp $$ 2>/dev/null)" || return 0
  allowed="${allowed##*: }"
  for part in ${allowed//,/ }; do
    case "$part" in
      *-*) a="${part%-*}"; b="${part#*-}" ;;
      *) a="$part"; b="$part" ;;
    esac
    [[ "$a$b" =~ ^[0-9]+$ ]] || return 0
    for ((i = a; i <= b; i++)); do cpus+=("$i"); done
  done
  [ "${#cpus[@]}" -gt "$AENEAS_CPUS" ] || return 0
  local IFS=,
  echo "${cpus[*]:0:$AENEAS_CPUS}"
}
# Several agents translate on this machine at once, and two Aeneas runs together can
# exhaust its 19 GB, so every Aeneas run takes an exclusive lock on a file shared by
# every checkout: the agents' shared scratch directory when it exists, otherwise a file
# under this checkout's target/.
AENEAS_LOCK_SHARED_DIR=/tmp/claude-1000/s/289070324223/scratchpad
if [ -z "${AENEAS_LOCK:-}" ]; then
  if [ -d "$AENEAS_LOCK_SHARED_DIR" ] && [ -w "$AENEAS_LOCK_SHARED_DIR" ]; then
    AENEAS_LOCK="$AENEAS_LOCK_SHARED_DIR/aeneas.lock"
  else
    AENEAS_LOCK="$ROOT/target/aeneas.lock"
  fi
fi
# Runs Aeneas with the arguments after $1, holding the lock, on at most AENEAS_CPUS CPUs,
# its output going to the file $1.
run_aeneas() {
  local log="$1" cpus t0 waited lockfd
  shift
  local -a pin=()
  cpus="$(aeneas_cpus)"
  [ -z "$cpus" ] || pin=(taskset -c "$cpus")
  if command -v flock >/dev/null 2>&1; then
    mkdir -p "$(dirname "$AENEAS_LOCK")"
    exec {lockfd}>>"$AENEAS_LOCK"
    t0="$(now)"
    if ! flock -n "$lockfd"; then
      echo "  waiting for $AENEAS_LOCK (another Aeneas run holds it)"
      flock "$lockfd"
    fi
    waited="$(elapsed "$t0")"
  else
    echo "  flock not found: Aeneas runs without the lock"
    lockfd=""; waited=0
  fi
  t0="$(now)"
  local rc=0
  ${pin[@]+"${pin[@]}"} "$AENEAS" "$@" >"$log" 2>&1 || rc=$?
  echo "  Aeneas: $(elapsed "$t0") s on CPUs ${cpus:-all} (waited $waited s for $AENEAS_LOCK)"
  if [ -n "$lockfd" ]; then flock -u "$lockfd"; exec {lockfd}>&-; fi
  return "$rc"
}

# Proof roots. `lake build` builds only the modules the roots import (proofs/lakefile.lean:
# library `Proofs` has root module `Proofs`, library `AxiomCheck` has root `AxiomCheck`).
# Each root imports one root file per crate (proofs/Proofs/LdbX86.lean imports the crate's
# proof files), so a file is built once it is listed there, and a draft is not.
PROOF_ROOTS=(Proofs AxiomCheck)

# "<file> <module>" for every `import` in the header of the Lean files given (block and
# line comments skipped; the header ends at the first other command).
lean_imports() {
  awk '
    FNR == 1 { inc = 0; hdr = 1 }
    !hdr { next }
    {
      line = $0; out = ""
      while (line != "") {
        if (inc) {
          i = index(line, "-/")
          if (i == 0) line = ""; else { line = substr(line, i + 2); inc = 0 }
        } else {
          i = index(line, "/-")
          if (i == 0) { out = out line; line = "" }
          else { out = out substr(line, 1, i - 1); line = substr(line, i + 2); inc = 1 }
        }
      }
      sub(/--.*/, "", out)
      if (out ~ /^[ \t]*$/) next
      if (match(out, /^[ \t]*((public|private|meta)[ \t]+)*import[ \t]+(all[ \t]+)?/)) {
        split(substr(out, RLENGTH + 1), a, /[ \t]+/)
        print FILENAME, a[1]
        next
      }
      if (out ~ /^[ \t]*(prelude|module)[ \t]*$/) next
      hdr = 0
    }' "$@"
}

# Fails (prints the offenders, returns 1) unless every .lean file under $1/Proofs and
# $1/AxiomCheck is reachable from the roots, and every proof module (`Proofs.*`) is in the
# import closure of an AxiomCheck module that sweeps it
# (`#assert_standard_axioms_in_modules P` covers P and every module below it).
check_proof_roots() {
  local dir="$1" f m i p bad=0 nfiles
  local -A mod_imports=() is_file=() reach=() covered=()
  local -a files=() queue=()
  mapfile -t files < <(cd "$dir" && find Proofs AxiomCheck -name '*.lean' | sort)
  for m in "${PROOF_ROOTS[@]}"; do
    [ -f "$dir/$m.lean" ] || { echo "  root module $m: $m.lean is missing"; return 1; }
    files+=("$m.lean")
  done
  nfiles=${#files[@]}
  for f in "${files[@]}"; do m="${f%.lean}"; is_file[${m//\//.}]=1; done
  while read -r f i; do
    m="${f%.lean}"; m="${m//\//.}"
    mod_imports[$m]+="$i "
    case "$i" in
      Proofs|Proofs.*|AxiomCheck|AxiomCheck.*)
        [ -n "${is_file[$i]:-}" ] || { echo "  $f imports $i, which has no file"; bad=1; } ;;
    esac
  done < <(cd "$dir" && lean_imports "${files[@]}")
  # Import closure of the modules given (only modules with a file under Proofs/AxiomCheck).
  closure() {
    local -A seen=(); local -a q=("$@"); local x y
    while [ "${#q[@]}" -gt 0 ]; do
      x="${q[0]}"; q=("${q[@]:1}")
      [ -n "${is_file[$x]:-}" ] && [ -z "${seen[$x]:-}" ] || continue
      seen[$x]=1; echo "$x"
      for y in ${mod_imports[$x]:-}; do q+=("$y"); done
    done
  }
  while read -r m; do reach[$m]=1; done < <(closure "${PROOF_ROOTS[@]}")
  for f in "${files[@]}"; do
    m="${f%.lean}"; m="${m//\//.}"
    [ -n "${reach[$m]:-}" ] || {
      echo "  proofs/$f is not imported by any root (add it to its crate's root file," \
        "e.g. proofs/Proofs/LdbX86.lean, or a new crate to proofs/Proofs.lean and proofs/AxiomCheck.lean)"
      bad=1; }
  done
  for m in "${!reach[@]}"; do
    case "$m" in AxiomCheck.*) ;; *) continue ;; esac
    f="$dir/${m//.//}.lean"
    for p in $(sed -nE 's/^[[:space:]]*#assert_standard_axioms_in_modules[[:space:]]+([^[:space:]]+).*/\1/p' "$f"); do
      while read -r i; do
        case "$i" in "$p"|"$p".*) covered[$i]=1 ;; esac
      done < <(closure "$m")
    done
  done
  for m in "${!reach[@]}"; do
    case "$m" in Proofs.*) ;; *) continue ;; esac
    [ -n "${covered[$m]:-}" ] || {
      echo "  $m is built but not swept by an axiom check (import its crate root in" \
        "proofs/AxiomCheck/<Crate>.lean, which ends with #assert_standard_axioms_in_modules)"
      bad=1; }
  done
  [ "$bad" = 0 ] || return 1
  echo "  $nfiles proof files, all reachable from the roots ${PROOF_ROOTS[*]} and swept by an axiom check"
}

# --- the gate ---------------------------------------------------------------------------

stage "tools"
for tool in "$CHARON" "$AENEAS"; do
  [ -x "$tool" ] || fail "$tool missing; run tools/build-aeneas.sh"
done
command -v python3 >/dev/null 2>&1 || fail "python3 missing (scripts/split_generated.py needs it)"

stage "cargo test"
(cd "$ROOT" && cargo test --workspace --quiet) || fail "cargo test --workspace failed"

stage "splitter tests"
TMP="$(mktemp -d)"
python3 "$SPLIT_TESTS" >"$TMP/split-tests.log" 2>&1 || {
  cat "$TMP/split-tests.log" >&2; fail "scripts/test_split_generated.py failed"; }
tail -n 1 "$TMP/split-tests.log" | sed 's/^/  /'

stage "translate core crates (Charon + Aeneas + split)"
mkdir -p "$TMP/lean"
# All core crates are translated together, as one merged crate `ldb_core`:
# `--merge-crates` translates each selected package as the local crate and merges
# the results, keeping each item's local version. A function of ldb-bytes called
# from ldb-elf therefore exists once in the Lean, as `ldb_core.ldb_bytes.read.*`,
# and the proofs about it apply to the code that calls it. Aeneas writes one file,
# LdbCore.lean, which scripts/split_generated.py cuts into one module per crate,
# proofs/Generated/<Crate>.lean (`Generated.LdbBytes`, ...), each importing the modules
# of the crates it uses, so a proof imports only the crates it is about.
#
# Charon options go here, not in [package.metadata.charon]: Charon reads that table
# only from ./Cargo.toml, which is the virtual workspace manifest.
#   --exclude Debug impls: they only format values, and the derived ones for
#     larger enums and slice fields call formatting functions Aeneas has no model of.
CHARON_OPTS=(
  --preset=aeneas
  --merge-crates --merged-crate-name ldb_core
  --exclude '{impl core::fmt::Debug for _}'
)
# The gated crates are listed explicitly in core/GATED (one package name per line;
# blank lines and `#` comments ignored), so a crate under construction in core/ does
# not enter the translation until it is added there.
GATED="$ROOT/core/GATED"
[ -f "$GATED" ] || fail "core/GATED missing"
packages=()
while IFS= read -r line || [ -n "$line" ]; do
  name="${line%%#*}"
  name="$(echo "$name" | tr -d '[:space:]')"
  [ -n "$name" ] || continue
  [ -f "$ROOT/core/$name/Cargo.toml" ] || fail "core/GATED lists $name but core/$name/Cargo.toml is missing"
  packages+=(-p "$name")
done <"$GATED"
[ "${#packages[@]}" -gt 0 ] || fail "core/GATED lists no crates"
llbc="$TMP/ldb_core.llbc"
charon_log="$TMP/charon.log"
aeneas_log="$TMP/aeneas.log"
echo "  ${packages[*]}"
if ! (cd "$ROOT" && "$CHARON" cargo "${CHARON_OPTS[@]}" --dest-file "$llbc" -- "${packages[@]}") >"$charon_log" 2>&1; then
  clean_log "$charon_log" >&2; fail "charon could not translate the core crates"
fi
if charon_errors "$charon_log" >&2; then
  clean_log "$charon_log" >&2; fail "charon reported errors"
fi
# The translation to check: a fresh Aeneas run, or on a cache hit the checked-in Lean.
cache_hit=0
if [ "$use_cache" = 1 ] && [ -f "$CACHE" ] && ls "$GEN"/*.lean >/dev/null 2>&1 &&
   [ "$(cache_record "$llbc" "$GEN" | grep -v '^#')" = "$(grep -v '^#' "$CACHE")" ]; then
  cache_hit=1
  out="$GEN"
  echo "  Aeneas and split skipped: LLBC, Aeneas binary and command line, splitter and" \
    "proofs/Generated match $(basename "$CACHE")"
else
  if ! run_aeneas "$aeneas_log" "${AENEAS_OPTS[@]}" -dest "$TMP/lean" "$llbc"; then
    clean_log "$aeneas_log" >&2; fail "aeneas could not translate the core crates"
  fi
  # Do not rely on the exit code alone: any error Aeneas logs fails the gate.
  if aeneas_errors "$aeneas_log" >&2; then
    clean_log "$aeneas_log" >&2; fail "aeneas reported errors"
  fi
  [ "$(ls "$TMP/lean")" = "LdbCore.lean" ] ||
    fail "expected Aeneas to write LdbCore.lean only, got: $(ls "$TMP/lean" | tr '\n' ' ')"
  # Checked before the split too, so that an axiom or sorry is reported as such even if
  # the splitter would refuse the file.
  if translation_axioms "$TMP/lean" >&2; then
    fail "the translation declares axioms (an item Charon or Aeneas left opaque)"
  fi
  if translation_sorries "$TMP/lean" >&2; then
    fail "the translation contains sorry (a function body Aeneas could not translate)"
  fi
  out="$TMP/split"
  if ! python3 "$SPLIT" "$TMP/lean/LdbCore.lean" "$out" >"$TMP/split.log" 2>&1; then
    cat "$TMP/split.log" >&2; fail "scripts/split_generated.py could not cut the translation"
  fi
  cat "$TMP/split.log"
fi
ls "$out"/*.lean >/dev/null 2>&1 || fail "the translation wrote no Lean file"
if translation_axioms "$out" >&2; then
  fail "the translation declares axioms (an item Charon or Aeneas left opaque)"
fi
if translation_sorries "$out" >&2; then
  fail "the translation contains sorry (a function body Aeneas could not translate)"
fi
echo "  $(cat "$out"/*.lean | wc -l) lines of Lean, no errors, no axioms, no sorry"

stage "compare proofs/Generated"
if [ "$cache_hit" = 1 ]; then
  echo "  proofs/Generated is the recorded translation of this LLBC (cache hit)"
elif [ "$update" = 1 ]; then
  mkdir -p "$GEN"
  find "$GEN" -type f -name '*.lean' -delete
  cp "$out"/*.lean "$GEN"/
  cache_record "$llbc" "$GEN" >"$CACHE"
  echo "  updated proofs/Generated and $(basename "$CACHE")"
elif ! diff -r -x "$(basename "$CACHE")" "$out" "$GEN" >"$TMP/gen.diff"; then
  head -n 100 "$TMP/gen.diff" >&2
  fail "proofs/Generated is stale: rerun with --update, rebuild the proofs and commit the new Lean"
else
  echo "  proofs/Generated is up to date"
  if [ "$use_cache" = 1 ]; then
    echo "  (the cache record is missing or out of date, so Aeneas ran; --update refreshes it)"
  fi
fi

stage "proof roots"
check_proof_roots "$ROOT/proofs" || fail "a proof file is not built or not axiom-checked"

stage "lake build (generated modules, proofs and axiom checks)"
cd "$ROOT/proofs"
if [ ! -d .lake/packages/mathlib/.lake/build ]; then
  # Download the prebuilt Mathlib instead of compiling it (hours).
  lake exe cache get || fail "lake exe cache get failed"
fi
if ! lake build 2>&1 | tee "$TMP/lake.log"; then
  fail "lake build failed"
fi
if grep -q "declaration uses 'sorry'\|declaration uses \`sorry\`" "$TMP/lake.log"; then
  fail "a declaration uses sorry"
fi

stage "proof hygiene"
hand=("$ROOT/proofs/Proofs" "$ROOT/proofs/AxiomCheck")
for m in "${PROOF_ROOTS[@]}"; do hand+=("$ROOT/proofs/$m.lean"); done
if grep -rnwE 'sorry|admit' --include='*.lean' "${hand[@]}" "$GEN"; then
  fail "sorry/admit in proofs"
fi
if grep -rnE '^\s*(private\s+)?axiom\b|native_decide|ofReduceBool' --include='*.lean' "${hand[@]}"; then
  fail "hand-written proofs must not add axioms or use native_decide"
fi
end_stage

summary
echo
echo "check: OK"
