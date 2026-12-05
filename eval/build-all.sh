#!/bin/sh
# Builds every program of one corpus into its own build/ directory:
#   build-all.sh          eval/bugs/*/   (first corpus)
#   build-all.sh bugs2    eval/bugs2/*/  (second corpus)
# Exit status is non-zero if any build fails.
set -u
corpus=${1:-bugs}
case $corpus in
    bugs|bugs2) ;;
    *) echo "usage: $0 [bugs|bugs2]" >&2; exit 2;;
esac
cd "$(dirname "$0")/$corpus"
status=0
for b in */; do
    b=${b%/}
    [ -x "$b/build.sh" ] || continue
    if "$b/build.sh"; then
        echo "built $b"
    else
        echo "FAILED $b" >&2
        status=1
    fi
done
exit $status
