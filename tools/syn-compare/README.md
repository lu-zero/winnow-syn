# syn-compare

Parses real Rust sources with syn and winnow-syn and compares what each one
emits. It exits with status 1 if winnow-syn accepts something and emits it
differently, or panics. Rejections are only counted.

```sh
# There can be several index.crates.io-* directories; use the one with the crates.
REGISTRY=~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f

# Derive input in the latest version of every crate.
cargo run --release --offline -p syn-compare -- \
    --derives-only --helper deser --latest "$REGISTRY"

# Types, patterns, expressions and items in a fixed set of crates. The sync
# step first extracts the pinned versions missing from the registry.
tools/syn-compare/sync-registry.sh "$REGISTRY"
sed "s|^|$REGISTRY/|" tools/syn-compare/crates.txt |
    xargs cargo run --release --offline -p syn-compare -- --helper deser
```

| option | meaning |
|---|---|
| `--derives-only` | compare only items that have a `#[derive]` |
| `--helper NAME` | use `derive_input_with_helpers`; can be repeated |
| `--latest DIR` | add the latest version of each crate in a registry directory |
| `--by-variant` | count every nested node by its syn variant, and show what is rejected |

Any other argument is a file or directory. Only `src` is read when a directory
has one. A crate listed in `crates.txt` but missing from the registry is an
error: `tools/syn-compare/sync-registry.sh` extracts the pinned versions into
the registry first, from the cargo cache when possible and from crates.io
otherwise.

What is compared:

- **derive input**: generics, field names and types, variants and
  discriminants, and the exact tokens of every attribute. How an attribute is
  split into entries is not compared.
- **types, outermost expressions, patterns, items**: the emitted tokens. Only
  `--by-variant` reaches the patterns inside expressions, such as match arms.

A node with an `Opaque` or `Verbatim` part counts as rejected, also in derive
input: its tokens are kept without being parsed, so they always round-trip.

With `--by-variant`, every nested expression, type, pattern, statement and item
is parsed alone, and counted under its syn variant. A rejection is blamed on the
innermost rejected node whose own expressions, patterns and types all parse:
the `culprit` column, with the shortest examples of each. A statement is parsed
alone in a block, and a `let` in an `if` condition.

Optional trailing commas, a trailing `+` in a bound list and the spelling of
string literals are ignored. An item inside a block is compared as written,
because winnow-syn emits it as written.
