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
    cargo test --locked --workspace
    cargo fmt --all --check --manifest-path ports/Cargo.toml
    cargo test --locked --manifest-path ports/Cargo.toml --workspace
    cargo check --locked --manifest-path bench/Cargo.toml --workspace

# Compare with syn on the crates in a cargo registry directory, such as ~/.cargo/registry/src/index.crates.io-*
compare registry:
    cargo run --release --locked -p syn-compare -- \
        --derives-only --helper deser --latest "{{ registry }}"
    cargo run --release --locked -p syn-compare -- --helper deser \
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
