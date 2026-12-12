#!/bin/sh
# Runs miette 7.6.0's tests with ports/miette-native, with both feature sets of miette's CI that touch the
# derive, and compares expansions and diagnostics with the released derive, also on the edge cases here.
#
# usage: tools/miette-suite/run.sh WORK_DIR [MIETTE_GIT_DIR]
#
# The crates.io package has no tests, so they come from `git archive v7.6.0` of a miette clone.
set -eu

work=${1:?usage: run.sh WORK_DIR [MIETTE_GIT_DIR]}
repo=${2:-$HOME/Sources/miette}
here=$(cd "$(dirname "$0")" && pwd)
[ ! -e "$work" ] || { echo "$work exists; give a new directory" >&2; exit 1; }

mkdir -p "$work/miette"
git -C "$repo" archive v7.6.0 | tar -x -C "$work/miette"
exec "$here/../../skills/port-syn-derive/scripts/compare.py" "$work/compare" \
    --consumer "$work/miette" --dep miette-derive --port "$here/../../ports/miette-native" \
    --features fancy --features fancy,no-format-args-capture \
    --edge "$here/accepted.rs" --edge "$here/rejected.rs"
