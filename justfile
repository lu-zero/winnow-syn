# List the recipes
default:
    @just --list

# Check the formatting and test the library
check:
    cargo fmt --all --check
    cargo test --locked --workspace

# Compare with syn on the crates in a cargo registry directory, such as ~/.cargo/registry/src/index.crates.io-*
compare registry:
    cargo run --release --locked -p syn-compare -- \
        --derives-only --helper deser --latest "{{ registry }}"
    cargo run --release --locked -p syn-compare -- --helper deser \
        $(sed "s|^|{{ registry }}/|" tools/syn-compare/crates.txt)
