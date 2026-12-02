#!/bin/sh
# Runs thiserror 2.0.21's test suite with bench/cases/thiserror-b, and compares
# what it generates and reports with the released derive.
#
# usage: tools/thiserror-suite/run.sh WORK_DIR [REGISTRY_SRC]
#
# The UI tests only run on nightly, so RUSTC_BOOTSTRAP is set for them.  Their
# checked-in expectations are from an older rustc, so the port is compared
# with what the released derive prints on this rustc instead.
set -eu

work=${1:?usage: run.sh WORK_DIR [REGISTRY_SRC]}
registry=${2:-$(ls -d "$HOME"/.cargo/registry/src/index.crates.io-* | head -n 1)}
here=$(cd "$(dirname "$0")" && pwd)
port=$(cd "$here/../../bench/cases/thiserror-b" && pwd)
source="$registry/thiserror-2.0.21"
[ -d "$source" ] || { echo "no $source; run: cargo fetch in bench/" >&2; exit 1; }
[ ! -e "$work" ] || { echo "$work exists; give a new directory" >&2; exit 1; }

mkdir -p "$work"
cp -r "$source" "$work/released"
cp -r "$source" "$work/port"
for side in released port; do
    printf '\n[workspace]\n' >> "$work/$side/Cargo.toml"
done
python3 - "$work/port/Cargo.toml" "$port" <<'EOF'
import sys
path, port = sys.argv[1:]
text = open(path).read()
old = '[dependencies.thiserror-impl]\nversion = "=2.0.21"\n'
assert old in text, "thiserror-impl dependency not found"
new = f'[dependencies.thiserror-impl]\npath = "{port}"\npackage = "thiserror-b"\n'
open(path, "w").write(text.replace(old, new))
EOF

test_in() {
    (cd "$work/$1" && shift && CARGO_TARGET_DIR="$work/target-$side" "$@")
}

echo "== stable tests"
side=port test_in port cargo test --quiet

echo "== nightly tests, with the released derive's UI output"
side=released RUSTC_BOOTSTRAP=1 TRYBUILD=overwrite \
    test_in released cargo test --quiet --test compiletest -- --include-ignored
cp "$work"/released/tests/ui/*.stderr "$work/port/tests/ui/"
side=port RUSTC_BOOTSTRAP=1 \
    test_in port cargo test --quiet --no-fail-fast -- --include-ignored

echo "== expansions and diagnostics"
tests=$(sed -n 's/^name = "\(test_[a-z_]*\)"$/\1/p' "$source/Cargo.toml")
status=0
for side in released port; do
    mkdir -p "$work/out-$side"
    for test in $tests edge; do
        target=$test
        if [ "$test" = edge ]; then
            # Only the declared test targets build, so the edge cases borrow one.
            target=test_lints
            cp "$here/edge.rs" "$work/$side/tests/test_lints.rs"
        fi
        RUSTC_BOOTSTRAP=1 test_in "$side" cargo rustc --quiet --profile test --test "$target" \
            -- -Zunpretty=expanded >"$work/out-$side/$test.rs" 2>"$work/out-$side/$test.err" || true
        # Only diagnostics about the test file: the port also warns about winnow-syn.
        python3 - "$work/out-$side/$test.err" >"$work/out-$side/$test.diag" <<'EOF'
import sys
blocks = open(sys.argv[1]).read().split("\n\n")
print("\n\n".join(b for b in blocks if "--> tests/" in b))
EOF
    done
    cp "$source/tests/test_lints.rs" "$work/$side/tests/test_lints.rs"
done
for test in $tests edge; do
    for kind in rs diag; do
        if ! cmp -s "$work/out-released/$test.$kind" "$work/out-port/$test.$kind"; then
            echo "differs: $test.$kind"
            status=1
        fi
    done
    [ -s "$work/out-port/$test.rs" ] || { echo "empty expansion: $test"; status=1; }
done
[ $status = 0 ] && echo "same expansions and diagnostics"
exit $status
