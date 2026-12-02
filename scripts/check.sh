#!/usr/bin/env bash
# The verification gate for core code (PRD sections 7.3 and 8).
#
#   1. cargo test for the whole workspace;
#   2. re-translate the core crates listed in core/GATED (one package name per line),
#      merged into one crate `ldb_core`, with the pinned Charon and Aeneas; fail on any
#      Charon/Aeneas error (exit code or `[Error]` in the log) or `axiom` in the output;
#   3. fail if the Lean in proofs/Generated differs from the fresh translation;
#   4. lake build of the proofs, including the axiom checks in proofs/AxiomCheck/*.lean
#      (each fails its own build if a listed theorem, or any declaration of the proof
#      modules it sweeps, depends on an axiom other than propext, Classical.choice and
#      Quot.sound);
#   5. proof hygiene: no `sorry`/`admit`, no hand-written axioms, no `native_decide`.
#
# Every stage prints its wall time; a failing stage exits non-zero and is named in the
# `check: FAIL` line. A timing summary is printed at the end either way.
#
# Usage: scripts/check.sh [--update]
#   --update  copy the fresh translation into proofs/Generated instead of failing on a diff
#             (do this after changing core code, then review and commit the new Lean).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$HOME/.elan/bin:$PATH"
CHARON="$ROOT/tools/aeneas/charon/bin/charon"
AENEAS="$ROOT/tools/aeneas/bin/aeneas"
GEN="$ROOT/proofs/Generated"

update=0
case "${1:-}" in
  --update) update=1 ;;
  "") ;;
  *) echo "usage: $0 [--update]" >&2; exit 2 ;;
esac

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

# Charon and Aeneas colour their logs even when writing to a file (Aeneas always
# wraps the level in `\e[91m...\e[39m`), so logs are stripped of ANSI escape sequences
# before they are searched.
strip_ansi() { sed -E 's/\x1b\[[0-9;?]*[A-Za-z]//g' "$@"; }

# Lines of an Aeneas log (stripped) that report an error: `[Error] ...` (the level is
# padded to 15 characters when not coloured, so allow trailing blanks in the brackets).
aeneas_errors() { strip_ansi "$1" | grep -E '^\[Error *\]'; }
# rustc-style error lines in a Charon log: `error: ...`, `error[E0425]: ...`.
charon_errors() { strip_ansi "$1" | grep -E '^error(\[[A-Za-z0-9]+\])?:'; }

# --- the gate ---------------------------------------------------------------------------

stage "tools"
for tool in "$CHARON" "$AENEAS"; do
  [ -x "$tool" ] || fail "$tool missing; run tools/build-aeneas.sh"
done

stage "cargo test"
(cd "$ROOT" && cargo test --workspace --quiet) || fail "cargo test --workspace failed"

stage "translate core crates (Charon + Aeneas)"
TMP="$(mktemp -d)"
mkdir -p "$TMP/lean"
# All core crates are translated together, as one merged crate `ldb_core`:
# `--merge-crates` translates each selected package as the local crate and merges
# the results, keeping each item's local version. A function of ldb-bytes called
# from ldb-elf therefore exists once in the Lean, as `ldb_core.ldb_bytes.read.*`,
# and the proofs about it apply to the code that calls it. One output file:
# proofs/Generated/LdbCore.lean.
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
  strip_ansi "$charon_log" >&2; fail "charon could not translate the core crates"
fi
if charon_errors "$charon_log" >&2; then
  strip_ansi "$charon_log" >&2; fail "charon reported errors"
fi
if ! "$AENEAS" -backend lean -no-progress-bar -dest "$TMP/lean" "$llbc" >"$aeneas_log" 2>&1; then
  strip_ansi "$aeneas_log" >&2; fail "aeneas could not translate the core crates"
fi
# Do not rely on the exit code alone: any error Aeneas logs fails the gate.
if aeneas_errors "$aeneas_log" >&2; then
  strip_ansi "$aeneas_log" >&2; fail "aeneas reported errors"
fi
# Every axiom in the translation is an unproven assumption about core code.
if grep -n '^axiom\b' "$TMP/lean"/*.lean >&2; then
  fail "the translation declares axioms (an item Charon or Aeneas left opaque)"
fi
echo "  $(wc -l <"$TMP/lean/LdbCore.lean") lines of Lean, no errors, no axioms"

stage "compare proofs/Generated"
if [ "$update" = 1 ]; then
  mkdir -p "$GEN"
  rm -f "$GEN"/*.lean
  cp "$TMP"/lean/*.lean "$GEN"/
  echo "  updated proofs/Generated"
elif ! diff -r "$TMP/lean" "$GEN" >"$TMP/gen.diff"; then
  head -n 100 "$TMP/gen.diff" >&2
  fail "proofs/Generated is stale: rerun with --update, rebuild the proofs and commit the new Lean"
else
  echo "  proofs/Generated is up to date"
fi

stage "lake build (proofs and axiom checks)"
cd "$ROOT/proofs"
if [ ! -d .lake/packages/mathlib/.lake/build ]; then
  # Download the prebuilt Mathlib instead of compiling it (hours).
  lake exe cache get || fail "lake exe cache get failed"
fi
# The axiom checks are the modules of the `AxiomCheck` library (proofs/AxiomCheck/*.lean,
# one per crate), a default target picked up by glob: a new file there is checked
# without touching this script.
axiom_files=(AxiomCheck/*.lean)
[ -e "${axiom_files[0]}" ] || fail "no axiom-check files in proofs/AxiomCheck"
echo "  axiom checks: ${axiom_files[*]}"
if ! lake build 2>&1 | tee "$TMP/lake.log"; then
  fail "lake build failed"
fi
if grep -q "declaration uses 'sorry'\|declaration uses \`sorry\`" "$TMP/lake.log"; then
  fail "a declaration uses sorry"
fi

stage "proof hygiene"
if grep -rnwE 'sorry|admit' --include='*.lean' "$ROOT/proofs/Proofs" "$ROOT/proofs/AxiomCheck" "$GEN"; then
  fail "sorry/admit in proofs"
fi
if grep -rnE '^\s*(private\s+)?axiom\b|native_decide|ofReduceBool' --include='*.lean' "$ROOT/proofs/Proofs" "$ROOT/proofs/AxiomCheck"; then
  fail "hand-written proofs must not add axioms or use native_decide"
fi
end_stage

summary
echo
echo "check: OK"
