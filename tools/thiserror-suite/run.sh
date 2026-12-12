#!/bin/sh
# Runs thiserror 2.0.21's tests with ports/thiserror-native, and compares expansions and diagnostics with
# the released derive, also on the edge cases here.  Then runs the nightly tests, the UI tests among them.
#
# usage: tools/thiserror-suite/run.sh WORK_DIR [REGISTRY_SRC]
#
# The UI tests' checked-in expectations are from an older rustc, so the port is compared with what the
# released derive prints on this rustc instead.
set -eu

work=${1:?usage: run.sh WORK_DIR [REGISTRY_SRC]}
registry=${2:-$(ls -d "$HOME"/.cargo/registry/src/index.crates.io-* | head -n 1)}
here=$(cd "$(dirname "$0")" && pwd)
source="$registry/thiserror-2.0.21"
[ -d "$source" ] || { echo "no $source; run: cargo fetch in bench/" >&2; exit 1; }

status=0
"$here/../../skills/port-syn-derive/scripts/compare.py" "$work" --consumer "$source" \
    --dep thiserror-impl --port "$here/../../ports/thiserror-native" --edge "$here/edge.rs" || status=1

echo "== nightly tests, with the released derive's UI output"
# Only thiserror's own targets: compare.py added the edge cases, which need not compile.
targets=$(sed -n 's/^name = "\(.*\)"$/--test \1/p' "$source/Cargo.toml" | grep -v -- '--test thiserror$')
(cd "$work/released" && CARGO_TARGET_DIR="$work/target-released" RUSTC_BOOTSTRAP=1 TRYBUILD=overwrite \
    cargo test --quiet --test compiletest -- --include-ignored)
cp "$work"/released/tests/ui/*.stderr "$work/port/tests/ui/"
# shellcheck disable=SC2086
(cd "$work/port" && CARGO_TARGET_DIR="$work/target-port" RUSTC_BOOTSTRAP=1 \
    cargo test --quiet --no-fail-fast $targets -- --include-ignored) || status=1
exit $status
