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

# Types, patterns, expressions and items in a fixed set of crates.
sed "s|^|$REGISTRY/|" tools/syn-compare/crates.txt |
    xargs cargo run --release --offline -p syn-compare -- --helper deser
```

| option | meaning |
|---|---|
| `--derives-only` | compare only items that have a `#[derive]` |
| `--helper NAME` | use `derive_input_with_helpers`; can be repeated |
| `--latest DIR` | add the latest version of each crate in a registry directory |

Any other argument is a file or directory. Only `src` is read when a directory
has one. A crate listed in `crates.txt` but missing from the registry is an
error.

What is compared:

- **derive input**: generics, field names and types, variants and
  discriminants, and the exact tokens of every attribute. How an attribute is
  split into entries is not compared.
- **types, outermost expressions**: the emitted tokens.
- **patterns, items**: only whether they are accepted. Falling back to
  `Opaque` or `Verbatim` counts as a rejection.

Optional trailing commas, macro delimiters and the spelling of string literals
are ignored. So are the two decisions in `docs/CHECKLIST.md` that change the
output: fn-pointer parameter names, and `'b: 'a` moving to the `where` clause.
