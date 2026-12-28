# CPUs for `just bench`.  Use ones that nothing else is using.
cpus := "0-7"
rounds := "7"

export PYTHONDONTWRITEBYTECODE := "1"

# List the recipes
default:
    @just --list

# Check the formatting, test the library and the ports, and check the benchmark cases
check:
    cargo fmt --all --check
    cargo test --workspace
    cargo test -p winnow-syn --features meta-derive
    cargo test -p winnow-syn --features "pretty,expr,types,pat,generics,derive,item,visit" --lib pretty::
    cargo fmt --all --check --manifest-path ports/Cargo.toml
    cargo test --locked --manifest-path ports/Cargo.toml --workspace
    # Once with the fragment emitter compiled in, so args-native's spec.rs is checked too.
    WINNOW_ARGS_SPEC=target/spec-check cargo test --locked --manifest-path ports/Cargo.toml -p args-native
    cargo check --locked --manifest-path bench/Cargo.toml --workspace

# Compare with syn on the crates in a cargo registry directory, such as ~/.cargo/registry/src/index.crates.io-*
compare registry:
    cargo run --release -p syn-compare -- \
        --derives-only --helper deser --latest "{{ registry }}"
    tools/syn-compare/sync-registry.sh "{{ registry }}"
    cargo run --release -p syn-compare -- --helper deser \
        $(sed "s|^|{{ registry }}/|" tools/syn-compare/crates.txt)

# Test the checks, run the full benchmark and write bench/RESULTS.md, for every family or the ones named. Needs committed sources
bench *families:
    bench/run.py full --cpus {{ cpus }} --rounds {{ rounds }} {{ prepend("--family=", families) }}

# Run one round, of every family or the ones named, and print the results without saving them. Allows uncommitted changes
bench-quick *families:
    bench/run.py quick --cpus {{ cpus }} {{ prepend("--family=", families) }}

# Test that the benchmark refuses builds that are not comparable
bench-self-test:
    bench/run.py self-test --cpus {{ cpus }}

# After a deliberate toolchain change, record its compiler flags for review
bench-accept-flags:
    bench/run.py accept-flags --cpus {{ cpus }}

# Redraw the figures in docs/ from the saved benchmark results
figures:
    python3 tools/docs_svgs.py

# The 1600 x 900 release image: docs/release-template.svg with {{VERSION}}
# filled in, written to release.png. Rewrite the feature rows and the terminal
# snippet first. The version defaults to the crate's.
#
#   just release-card          # the version in Cargo.toml
#   just release-card 0.1.1
[doc("Render docs/release-template.svg to release.png")]
release-card *version:
    #!/usr/bin/env bash
    set -euo pipefail
    version='{{version}}'
    version=${version:-$(cargo metadata --no-deps --format-version 1 |
      python3 -c 'import json, sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "winnow-syn"))')}
    tmp=$(mktemp --suffix=.svg)
    trap 'rm -f "$tmp"' EXIT
    sed "s/{{ '{{' }}VERSION{{ '}}' }}/$version/" docs/release-template.svg > "$tmp"
    if command -v rsvg-convert >/dev/null; then
        rsvg-convert -w 1600 -o release.png "$tmp"
    else
        resvg -w 1600 "$tmp" release.png
    fi
    echo "release.png: winnow-syn $version"
