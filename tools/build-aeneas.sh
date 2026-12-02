#!/usr/bin/env bash
# Builds the pinned Aeneas and Charon under tools/aeneas. Safe to re-run.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$HOME/.elan/bin:$PATH"
cd "$(dirname "$0")/aeneas"
[ -d "$HOME/.opam" ] || opam init --bare --disable-sandboxing -n -y
opam switch list --short | grep -qx 5.3.0 || opam switch create 5.3.0 -y
eval "$(opam env --switch=5.3.0 --set-switch)"
opam install ./src --deps-only --with-test -y
# Charon's OCaml library is built inside the Aeneas tree and has its own dependencies.
opam install -y logs ppx_deriving ppx_deriving_hash unionFind visitors yojson zarith menhir menhirLib re
make setup-charon
make
ls -la bin/aeneas charon/bin/charon
