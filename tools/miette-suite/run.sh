#!/bin/sh
# Runs miette 7.6.0's tests, doc tests and examples with bench/cases/miette-b,
# and compares what it generates and reports with the released derive, also on
# the edge cases in accepted.rs and rejected.rs.
#
# usage: tools/miette-suite/run.sh WORK_DIR [MIETTE_GIT_DIR]
#
# The crates.io package has no tests, so they come from `git archive v7.6.0`
# of a miette clone.  Both feature sets of miette's CI that touch the derive
# are run: `fancy`, and `fancy` with `no-format-args-capture`.
set -eu

work=${1:?usage: run.sh WORK_DIR [MIETTE_GIT_DIR]}
repo=${2:-$HOME/Sources/miette}
here=$(cd "$(dirname "$0")" && pwd)
port=$(cd "$here/../../bench/cases/miette-b" && pwd)
[ ! -e "$work" ] || { echo "$work exists; give a new directory" >&2; exit 1; }

mkdir -p "$work/released" "$work/port"
for side in released port; do
    git -C "$repo" archive v7.6.0 | tar -x -C "$work/$side"
done
python3 - "$work/port/Cargo.toml" "$port" <<'EOF'
import sys
path, port = sys.argv[1:]
text = open(path).read()
old = 'miette-derive = { path = "miette-derive", version = "=7.6.0", optional = true }'
assert old in text, "miette-derive dependency not found"
new = f'miette-derive = {{ path = "{port}", package = "miette-b", optional = true }}'
open(path, "w").write(text.replace(old, new))
EOF

test_in() {
    (cd "$work/$1" && shift && CARGO_TARGET_DIR="$work/target-$side" "$@")
}

for features in fancy fancy,no-format-args-capture; do
    echo "== tests with $features"
    side=port test_in port cargo test --quiet --features "$features"
done

echo "== expansions and diagnostics, with the edge cases"
for side in released port; do
    cp "$here/accepted.rs" "$here/rejected.rs" "$work/$side/tests/"
done
tests=$(cd "$work/port/tests" && ls *.rs | sed 's/\.rs$//')
status=0
for side in released port; do
    mkdir -p "$work/out-$side"
    for test in $tests; do
        RUSTC_BOOTSTRAP=1 test_in "$side" cargo rustc --quiet --features fancy --profile test \
            --test "$test" -- -Zunpretty=expanded >"$work/out-$side/$test.rs" 2>"$work/out-$side/$test.err" || true
        # Only diagnostics about the test file: the port also warns about winnow-syn.
        python3 - "$work/out-$side/$test.err" >"$work/out-$side/$test.diag" <<'EOF'
import sys
blocks = open(sys.argv[1]).read().split("\n\n")
print("\n\n".join(b for b in blocks if "--> tests/" in b))
EOF
    done
done
for test in $tests; do
    for kind in rs diag; do
        if ! cmp -s "$work/out-released/$test.$kind" "$work/out-port/$test.$kind"; then
            echo "differs: $test.$kind"
            status=1
        fi
    done
    [ "$test" = rejected ] || [ -s "$work/out-port/$test.rs" ] || { echo "empty expansion: $test"; status=1; }
done
[ $status = 0 ] && echo "same expansions and diagnostics"
exit $status
