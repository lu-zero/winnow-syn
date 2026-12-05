# List the recipes
default:
    @just --list

# Check the formatting and test the library
check:
    cargo fmt --all --check
    cargo test --locked --workspace
